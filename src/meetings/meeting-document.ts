import "./meeting-document.css";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { desktop, type MeetingChange, type MeetingDocument, type MeetingEngine, type MeetingFolder, type MeetingPicture, type MeetingsSettings } from "../bridge/desktop";
import { collapse, fill, h, icon, labels, mountDisclosure, setAttribute, setText, tipped } from "../ui/dom";
import { actionButton, iconButton, segments as segmentsGroup, suggestionBar } from "../ui/ui";
import {
  assemble, disassemble, fromSummary, sectionEditor, SECTIONS, sourcesOf, type Section, type SectionEditor,
} from "./meeting-editor";
import { createBridge } from "./meeting-bridge";
import { clock, LiveModel, markedIds, meetingTitle, originalToggle, progressOf, speakerColor, speakerName, stageWords, transcriptDrawer, turnsOf, type LiveRecording, type LiveSegment, type SummaryEvent, type SummaryStage } from "./meeting-live";
import { mountVoicePopover, pictureCaption, pictureViewer, quotesOf } from "./meeting-voices";
import { mountTasks } from "./meeting-tasks";
import { moreMenu, mountPopover, type MenuChoice } from "../ui/menus";
import type { Language, Message } from "../i18n/messages";
import { formatMeetingDate, formatMeetingLength } from "../ui/time";
import { setHidden, swap } from "../ui/motion";

/**
 * A past meeting as a document (storytelling section 7, mockup 02): an editable title and properties, the summary as rich
 * text with its source markers, the pending items, the person's own notes, and the transcript in a side panel.
 *
 * Nothing the person writes is lost. Every change is queued and saved to the vault through `updateMeeting` a moment after
 * the person stops (and at once when they leave the document, close a menu, or change the view). A save that fails keeps
 * its change and tries again with the next one. The text of a meeting is only ever set as text.
 */
type Host = {
  translate(key: Message): string;
  language(): Language;
  refreshIcons(): void;
  fail(error: unknown): void;
  /** True in a window that controls another device: the document is read only and has no menu. */
  remote: boolean;
  folders(): MeetingFolder[];
  /** The settings of Meetings: "Regenerar resumen" starts from the engine that they name. */
  settings(): MeetingsSettings;
  /** "‹ Reuniones": back to the list the person came from. */
  back(): void;
  /** The properties changed, or the meeting is gone: the library reads its list again. */
  changed(): void;
  /** A meeting that no longer exists (deleted here) closes its document. */
  gone(): void;
  /** The recording that runs now, from the state that the view reads: a document of that meeting shows its live text. */
  recording(): LiveRecording | null;
};

const SAVE_DELAY = 1200;
const SECTION_TITLES: Record<Section, Message> = { decisions: "docDecisions", questions: "docQuestions", keyPoints: "docKeyPoints" };
/** How many cited lines a marker shows, and how long the summary is polled while it is written again. */
const QUOTE_LINES = 3;
/** A picture counts for a line that began up to this long before the picture was kept (a slide changes as it is spoken of). */
const PICTURE_LAG_MS = 5000;
const QUOTE_PICTURES = 2;
/** How many thumbnails show under one item of the summary. */
const ITEM_PICTURES = 3;
/** The transcript panel: its width is the person's own choice at this viewer, kept in the browser's storage. */
const PANEL_STORE = "lazy-worker-meetings-transcript-width";
const PANEL_DEFAULT = 400;
const PANEL_MIN = 280;
const PANEL_MAX = 900;
/** The document keeps at least this much of the width beside the transcript, and the divider takes its own. */
const DOC_MIN = 360;
const DIVIDER = 10;
const PANEL_STEP = 24;

type Effort = "low" | "medium" | "high";
const EFFORTS: [Effort, Message][] = [["low", "docEffortLow"], ["medium", "docEffortMedium"], ["high", "docEffortHigh"]];
/** An engine to choose in "Regenerar resumen". A provider server needs its model. */
type EngineOption = { key: string; label: string; engine: MeetingEngine };
const POLL_MS = 3000;
const POLL_LIMIT = 40;

export function mountMeetingDocument(host: Host) {
  const t = host.translate;
  const { bind, track, retranslate: retitle } = labels(t);
  const editable = !host.remote;

  let meeting: MeetingDocument | null = null;
  let segments = new Map<number, LiveSegment>();
  /** While the opened meeting is the one that records: its live text, the toggle "Ver original", and what listens to it. */
  let live: { model: LiveModel; original: ReturnType<typeof originalToggle>; stop: () => void } | null = null;
  let liveToken = 0;
  const bridge = createBridge({ recording: async () => host.recording() });
  let editors = new Map<Section, SectionEditor>();
  let pending: MeetingChange = {};
  let docDirty = false;
  let timer = 0;
  let chain: Promise<void> = Promise.resolve();
  let poll = 0;
  let polls = 0;

  // --- Saving ------------------------------------------------------------------------------------------------------

  /** The summary as the one document of the vault, from the editors as they are now. */
  function currentDoc(): string {
    const blocks = Object.fromEntries(SECTIONS.map(section => [section, editors.get(section)?.blocks() ?? []])) as Record<Section, ReturnType<SectionEditor["blocks"]>>;
    const titles = Object.fromEntries(SECTIONS.map(section => [section, t(SECTION_TITLES[section])])) as Record<Section, string>;
    return assemble(blocks, titles);
  }

  function queue(change: MeetingChange): void {
    Object.assign(pending, change);
    window.clearTimeout(timer);
    timer = window.setTimeout(() => void flush(), SAVE_DELAY);
  }

  /** Saves what is queued. A failure puts the change back, so the next save sends it again. Resolves when it is done. */
  function flush(): Promise<void> {
    window.clearTimeout(timer);
    if (!meeting || !editable) return chain;
    const id = meeting.id;
    if (docDirty) {
      pending.summaryDoc = currentDoc();
      docDirty = false;
    }
    const change = pending;
    pending = {};
    if (Object.keys(change).length === 0) return chain;
    chain = chain.then(async () => {
      try {
        await desktop.updateMeeting(id, change);
        if (meeting?.id === id) {
          if (change.summaryDoc !== undefined) meeting.edited = true;
          if (change.tasks) meeting.edited = true;
        }
        host.changed();
      } catch (error) {
        // Nothing is lost: the change goes back in front of what came after it.
        pending = { ...change, ...pending };
        if (change.summaryDoc !== undefined) docDirty = true;
        host.fail(error);
      }
    });
    return chain;
  }

  // --- The top line ------------------------------------------------------------------------------------------------

  const back = h("button", { type: "button", class: "doc-back" }, icon("chevron-left"), bind(h("span"), "docBack"));
  back.addEventListener("click", () => {
    flush().then(() => host.back());
  });
  const transcriptToggle = actionButton({ icon: "file-text", label: bind(h("span"), "docTranscript"), class: "doc-transcript-button", attributes: { "aria-pressed": "false" } });
  // The document's own actions sit in the one More menu of the app; `choices` is read each time it opens.
  const failed = (error: unknown) => host.fail(error);
  const more = moreMenu({ label: t("docMenu"), fail: failed, choices: () => menuChoices(), refreshIcons: () => host.refreshIcons() });
  track(() => more.setLabel(t("docMenu")));
  const menuBox = more.root;
  const top = h("div", { class: "doc-top" }, back, h("span", { class: "doc-top-end" }, transcriptToggle, editable && menuBox));

  // --- Title and properties ----------------------------------------------------------------------------------------

  const title = h("textarea", { class: "doc-title", rows: "1", maxlength: "300", spellcheck: "true", "aria-label": t("docTitle") });
  const grow = (area: HTMLTextAreaElement) => {
    area.style.height = "auto";
    area.style.height = `${area.scrollHeight}px`;
  };
  title.addEventListener("input", () => {
    grow(title);
    queue({ title: title.value.replace(/\s+/g, " ").trim() });
  });
  title.addEventListener("keydown", event => {
    if (event.key === "Enter") {
      event.preventDefault();
      title.blur();
    }
  });
  title.addEventListener("blur", () => void flush());
  track(() => {
    title.placeholder = t("docTitlePlaceholder");
    title.setAttribute("aria-label", t("docTitle"));
  });

  // The title that the summary proposed, while the title is still the automatic one: the person accepts it or edits it.
  // It never replaces a title by itself, and one that the person typed is never offered a replacement.
  const bar = suggestionBar({ accept: bind(h("span"), "liveTitleAccept"), edit: bind(h("span"), "liveTitleEdit"), class: "doc-suggest" });
  const { text: suggestText, accept: suggestAccept, edit: suggestEdit } = bar;
  const suggestBox = collapse(bar.root);
  setHidden(suggestBox.root, !editable);
  suggestAccept.addEventListener("click", () => {
    const suggestion = meeting?.suggestedTitle;
    if (!suggestion) return;
    title.value = suggestion;
    grow(title);
    queue({ title: suggestion });
    void flush();
  });
  suggestEdit.addEventListener("click", () => {
    // The title field opens with the proposal in it. Nothing is saved until the person changes it.
    if (meeting?.suggestedTitle) title.value = meeting.suggestedTitle;
    grow(title);
    title.focus({ preventScroll: true });
    title.select();
  });
  function showSuggestion(): void {
    const suggestion = editable ? meeting?.suggestedTitle ?? null : null;
    if (suggestion) setText(suggestText, fill(t("liveTitleSuggested"), { title: suggestion }));
    suggestBox.set(suggestion !== null);
  }

  const dateValue = h("span", { class: "doc-prop-value" });

  /** A list of words that the person edits in place: each one with an x to take it away and a plus to add one. */
  function tokens(prefix: string, addKey: Message, changed: (items: string[]) => void) {
    let items: string[] = [];
    const list = h("span", { class: "doc-tokens" });
    const add = h("button", { type: "button", class: "doc-token-add", "aria-label": t(addKey) }, icon("plus"));
    const addTip = tipped(add, t(addKey));
    const input = h("input", { class: "doc-token-input", type: "text", maxlength: "50", hidden: true, "aria-label": t(addKey) });
    const clean = (value: string) => {
      const word = value.trim().replace(/^#/, "");
      return prefix === "#" ? word.replace(/\s+/g, "-") : word.replace(/\s+/g, " ");
    };
    const commit = () => {
      const word = clean(input.value);
      input.value = "";
      swap(editable ? [add, addTip] : [], editable ? [input] : [input, add, addTip]);
      if (word && !items.includes(word)) {
        items = [...items, word];
        draw();
        changed(items);
      }
    };
    add.addEventListener("click", () => {
      swap([input], [addTip]);
      input.focus();
    });
    input.addEventListener("keydown", event => {
      if (event.key === "Enter" || event.key === ",") {
        event.preventDefault();
        commit();
      } else if (event.key === "Escape") {
        event.stopPropagation();
        input.value = "";
        commit();
      }
    });
    input.addEventListener("blur", commit);
    function draw(): void {
      list.replaceChildren(...items.map(word => {
        const remove = h("button", { type: "button", class: "doc-token-x", "aria-label": `${t("docRemoveToken")}: ${word}` }, icon("x"));
        remove.addEventListener("click", () => {
          items = items.filter(other => other !== word);
          draw();
          changed(items);
        });
        setHidden(remove, !editable);
        return h("span", { class: "doc-token" }, h("span", { class: "doc-token-text" }, `${prefix}${word}`), tipped(remove, `${t("docRemoveToken")}: ${word}`));
      }));
      host.refreshIcons();
    }
    const root = h("span", { class: "doc-tokens-box" }, list, addTip, input);
    for (const node of [add, addTip]) setHidden(node, !editable);
    return { root, set(next: string[]) { items = [...next]; draw(); }, retranslate() { add.setAttribute("aria-label", t(addKey)); addTip.dataset.tip = t(addKey); input.setAttribute("aria-label", t(addKey)); } };
  }

  const people = tokens("", "docAddPerson", items => {
    if (meeting) meeting.people = items;
    drawMeta();
    queue({ people: items });
  });
  const tags = tokens("#", "docAddTag", items => {
    if (meeting) meeting.tags = items;
    drawMeta();
    queue({ tags: items });
  });
  const folderButton = h("button", { type: "button", class: "doc-folder-button" }, h("span", { class: "doc-folder-name" }), icon("chevron-down"));
  const folderPanel = h("div", { class: "doc-folder-panel", role: "menu" });
  const folderBox = h("span", { class: "doc-folder-box" }, folderButton, folderPanel);
  const folderPopover = mountPopover(folderButton, folderPanel);
  folderButton.disabled = !editable;

  /** The folders as a list in a menu, with "Sin carpeta" first. */
  function folderList(current: string | null, pick: (folder: string | null) => void): HTMLElement[] {
    const known = host.folders();
    const rows: HTMLElement[] = [];
    const add = (id: string | null, name: string, depth: number) => {
      const row = h("button", { type: "button", class: "menu-item", role: "menuitemradio", "aria-checked": String(id === current), style: `--depth: ${depth}` },
        icon(id === null ? "inbox" : "folder"), h("span", { class: "menu-name" }, name), id === current ? icon("check") : false);
      row.addEventListener("click", () => pick(id));
      rows.push(row);
    };
    add(null, t("docNoFolder"), 0);
    const walk = (parent: string | null, depth: number) => {
      for (const folder of known.filter(other => other.parent === parent)) {
        add(folder.id, folder.name, depth);
        walk(folder.id, depth + 1);
      }
    };
    walk(null, 0);
    return rows;
  }

  function moveTo(folder: string | null): void {
    if (!meeting) return;
    meeting.folder = folder;
    showFolder();
    queue({ folder: folder ?? "" });
    void flush();
  }

  /** The properties on one line under the title: when, who, where, and the tags. The words are text, whoever wrote them. */
  function drawMeta(): void {
    if (!meeting) return;
    const folder = meeting.folder ? host.folders().find(known => known.id === meeting!.folder)?.name : undefined;
    const parts = [dateValue.textContent ?? "", meeting.people.join(", "), folder ?? "", meeting.tags.map(tag => `#${tag}`).join(" ")].filter(Boolean);
    setText(metaText, parts.join(" · "));
  }

  function showFolder(): void {
    const name = meeting?.folder ? host.folders().find(folder => folder.id === meeting!.folder)?.name : undefined;
    setText(folderButton.querySelector<HTMLElement>(".doc-folder-name")!, name ?? t("docNoFolder"));
    folderPanel.replaceChildren(...folderList(meeting?.folder ?? null, folder => {
      folderPopover.close();
      moveTo(folder);
    }));
    drawMeta();
    host.refreshIcons();
  }

  const property = (glyph: string, key: Message, value: HTMLElement) =>
    h("div", { class: "doc-prop" }, h("span", { class: "doc-prop-label" }, icon(glyph), bind(h("span"), key)), value);
  const properties = h("div", { class: "doc-props" },
    property("calendar", "docDate", dateValue), property("users", "docPeople", people.root),
    property("folder", "docFolder", folderBox), property("tag", "docTags", tags.root));
  // One inline line under the title says it all; pressing it opens the shared popover with the four rows to edit.
  const metaText = h("span", { class: "doc-meta-text" });
  const metaButton = h("button", { type: "button", class: "doc-meta-line" }, icon("calendar"), metaText, icon("pencil"));
  const metaPanel = h("div", { class: "doc-meta-pop", role: "group", "aria-label": t("docProperties") }, properties);
  const metaTip = tipped(metaButton, t("docProperties"));
  metaTip.classList.add("doc-meta-tip");
  track(() => {
    metaButton.setAttribute("aria-label", t("docProperties"));
    metaPanel.setAttribute("aria-label", t("docProperties"));
    metaTip.dataset.tip = t("docProperties");
  });
  const metaBox = h("div", { class: "doc-meta" }, metaTip, metaPanel);
  mountPopover(metaButton, metaPanel);

  // --- The summary -------------------------------------------------------------------------------------------------

  // The summary header: its title and "Regenerar resumen", which opens a small form under it (engine, model, effort).
  const regenButton = actionButton({ icon: "refresh-cw", label: bind(h("span"), "docRegenerate"), class: "doc-regen-button" });
  const summaryHead = h("div", { class: "doc-summary-head" }, bind(h("h2"), "docSummary"), regenButton);
  const engineSelect = h("select", { "aria-label": t("docRegenEngine") });
  const modelInput = h("input", { class: "doc-regen-model", type: "text", maxlength: "100", autocomplete: "off", spellcheck: "false", "aria-label": t("docRegenModel") });
  const effortGroup = segmentsGroup({
    name: "effort", label: t("docRegenEffort"), fit: true, class: "doc-regen-effort",
    choices: EFFORTS.map(([value, key]) => ({ value, label: bind(h("span"), key) })),
  });
  const effortButtons = EFFORTS.map(([value]) => {
    const button = effortGroup.querySelector<HTMLButtonElement>(`[data-effort="${value}"]`)!;
    button.addEventListener("click", () => {
      effort = value;
      drawEffort();
    });
    return [value, button] as const;
  });
  const regenRun = actionButton({ icon: "sparkles", label: bind(h("span"), "docRegenRun"), class: "doc-regen-run" });
  const askQuestion = h("span", { class: "doc-regen-question", role: "alert" }, bind(h("span"), "docRegenAsk"));
  const askYes = actionButton({ icon: "check", label: bind(h("span"), "docYes"), tone: "primary", class: "doc-regen-yes" });
  const askNo = actionButton({ icon: "x", label: bind(h("span"), "docNo") });
  const askBox = collapse(h("div", { class: "doc-regen-ask" }, askQuestion, askYes, askNo));
  const field = (key: Message, control: HTMLElement) => h("label", { class: "doc-regen-field" }, bind(h("span", { class: "doc-regen-label" }), key), control);
  const modelField = field("docRegenModel", modelInput);
  const regenFields = h("div", { class: "doc-regen-fields" },
    field("docRegenEngine", h("span", { class: "group-by-control" }, engineSelect, icon("chevron-down"))), modelField,
    h("div", { class: "doc-regen-field" }, bind(h("span", { class: "doc-regen-label" }), "docRegenEffort"), effortGroup));
  const regenForm = collapse(h("div", { class: "doc-regen" }, regenFields, h("div", { class: "doc-regen-actions" }, regenRun), askBox.root));
  const regenDisclosure = mountDisclosure(regenButton, regenForm.root);
  let engineOptions: EngineOption[] = [];
  let effort: Effort = "low";

  // The progress of the pass, from the stages that the work says (`meeting-summary` events), in the bar of the live view.
  const progressWords = h("span", { class: "live-progress-words", role: "status" });
  const progressFill = h("span", { class: "live-progress-fill" });
  const progressBar = h("span", { class: "live-progress-bar", role: "progressbar", "aria-valuemin": "0", "aria-valuemax": "100" }, progressFill);
  const progress = collapse(h("div", { class: "live-progress doc-progress" }, progressWords, progressBar));
  function drawProgress(stage?: SummaryStage): void {
    const value = stage ? Math.round(progressOf(stage) * 100) : 5;
    const words = stage ? stageWords(stage, t) : t("liveStageSending");
    setText(progressWords, words);
    progressBar.setAttribute("aria-valuenow", String(value));
    progressBar.setAttribute("aria-label", words);
    progressFill.style.setProperty("--progress", `${value}%`);
  }
  let failedPass = false;

  const status = h("p", { class: "doc-status", role: "status", hidden: true });
  const statusText = h("span");
  const makeSummary = actionButton({ icon: "sparkles", label: bind(h("span"), "docMakeSummary"), class: "doc-make-summary" });
  status.append(icon("info"), statusText, makeSummary);
  makeSummary.addEventListener("click", () => {
    summarize().catch((error: unknown) => host.fail(error));
  });

  const sectionBoxes = new Map<Section, HTMLElement>();
  const sections = SECTIONS.map(section => {
    const host_ = h("div", { class: "doc-editor" });
    sectionBoxes.set(section, host_);
    return h("section", { class: "doc-section", "data-section": section }, bind(h("h2"), SECTION_TITLES[section]), host_);
  });
  const tasksList = mountTasks({
    translate: t, refreshIcons: host.refreshIcons, editable,
    strip: ids => strip(ids, ITEM_PICTURES),
    changed: next => {
      if (meeting) meeting.tasks = next;
      queue({ tasks: next });
    },
  });
  const tasksSection = h("section", { class: "doc-section doc-section-tasks" }, bind(h("h2"), "docTasks"), tasksList.root);
  // Decisiones, Pendientes, Preguntas abiertas, Puntos clave, as in the mockup.
  const ordered = [summaryHead, regenForm.root, progress.root, status, sections[0], tasksSection, sections[1], sections[2]];

  const notes = h("textarea", { class: "doc-notes", rows: "3", spellcheck: "true", "aria-labelledby": "doc-notes-title" });
  notes.addEventListener("input", () => {
    grow(notes);
    queue({ notes: notes.value });
  });
  notes.addEventListener("blur", () => void flush());
  notes.readOnly = !editable;
  track(() => { notes.placeholder = t("docNotesPlaceholder"); });
  const notesSection = h("section", { class: "doc-section doc-section-notes" }, bind(h("h2", { id: "doc-notes-title" }), "docNotes"), notes);

  // The top line (the way back, the transcript, the menu) is the first line of the document's own pane.
  const article = h("article", { class: "doc" }, top, title, suggestBox.root, metaBox, ...ordered, notesSection);
  // The title and the notes grow with their text, and again when the width of the document changes (the transcript opens beside it).
  // It grows on the next frame: a change of height inside the callback would loop the observer.
  new ResizeObserver(() => requestAnimationFrame(() => {
    if (article.offsetParent !== null) {
      grow(title);
      grow(notes);
    }
  })).observe(article);

  // --- The transcript panel ----------------------------------------------------------------------------------------

  const transcriptList = h("div", { class: "doc-transcript-list", role: "log", "aria-live": "off" });
  const transcriptEmpty = h("p", { class: "doc-transcript-empty setting-note", hidden: true });
  const closeControl = iconButton({ icon: "x", label: t("close") });
  const panelClose = closeControl.button;
  const closeTip = closeControl.root;
  track(() => closeControl.setLabel(t("close")));
  const expandControl = iconButton({ icon: "maximize-2", label: t("docExpand"), class: "doc-expand", attributes: { "aria-pressed": "false" } });
  const expand = expandControl.button;
  expand.append(icon("minimize-2"));
  const expandTip = expandControl.root;
  const panel = h("aside", { class: "doc-transcript", "aria-labelledby": "doc-transcript-title", inert: true },
    h("div", { class: "doc-transcript-head" }, bind(h("h2", { id: "doc-transcript-title" }), "docTranscript"), h("span", { class: "doc-transcript-tools" }, expandTip, closeTip)),
    h("div", { class: "doc-transcript-scroll" }, transcriptList, transcriptEmpty));
  const drawTranscript = transcriptDrawer(transcriptList);
  const viewer = pictureViewer({ translate: t });

  function setPanel(open: boolean): void {
    panel.toggleAttribute("data-open", open);
    panel.inert = !open;
    divider.inert = !open;
    setAttribute(transcriptToggle, "aria-pressed", String(open));
    layout.toggleAttribute("data-panel", open);
    if (!open) {
      autoWide = false;
      setWide(false);
    } else fitPanel();
  }
  /**
   * Too narrow for the document and the transcript side by side (the least window): the transcript takes the area and the
   * document steps aside until it closes, so neither is cut. "Ampliar" has nothing to offer there.
   */
  let autoWide = false;
  const tooNarrow = () => layout.clientWidth > 0 && layout.clientWidth < DOC_MIN + PANEL_MIN + DIVIDER;
  function fitPanel(): void {
    const narrow = tooNarrow();
    setHidden(expandTip, narrow);
    if (!panel.hasAttribute("data-open")) return;
    if (narrow && !layout.hasAttribute("data-wide")) {
      autoWide = true;
      setWide(true);
    } else if (!narrow && autoWide) {
      autoWide = false;
      setWide(false);
    }
  }
  /** "Ampliar": the transcript takes the whole area and the document steps aside; the same button restores it. */
  function setWide(on: boolean): void {
    if (on === layout.hasAttribute("data-wide")) return;
    layout.toggleAttribute("data-wide", on);
    article.inert = on;
    if (on) closeQuote();
    setAttribute(expand, "aria-pressed", String(on));
    drawExpandWords();
  }
  function drawExpandWords(): void {
    const words = t(expand.getAttribute("aria-pressed") === "true" ? "docRestore" : "docExpand");
    expand.setAttribute("aria-label", words);
    expandTip.dataset.tip = words;
  }
  track(drawExpandWords);
  transcriptToggle.addEventListener("click", () => setPanel(!panel.hasAttribute("data-open")));
  panelClose.addEventListener("click", () => setPanel(false));
  expand.addEventListener("click", () => {
    autoWide = false;
    setWide(!layout.hasAttribute("data-wide"));
  });

  // The divider between the document and the transcript: drag it, or use the arrow keys. The width is kept for this viewer.
  const divider = h("div", { class: "doc-divider", role: "separator", "aria-orientation": "vertical", tabindex: "0", inert: true, "aria-label": t("docDivider") });
  track(() => divider.setAttribute("aria-label", t("docDivider")));
  const widthLimit = () => Math.max(PANEL_MIN, Math.min(PANEL_MAX, layout.clientWidth - DOC_MIN - DIVIDER));
  let panelWidth = (() => {
    try {
      const saved = Number(localStorage.getItem(PANEL_STORE));
      return Number.isFinite(saved) && saved >= PANEL_MIN ? saved : PANEL_DEFAULT;
    } catch {
      return PANEL_DEFAULT;
    }
  })();
  function setWidth(width: number, keep = false): void {
    panelWidth = Math.round(Math.max(PANEL_MIN, Math.min(widthLimit(), width)));
    layout.style.setProperty("--transcript-width", `${panelWidth}px`);
    divider.setAttribute("aria-valuenow", String(panelWidth));
    divider.setAttribute("aria-valuemin", String(PANEL_MIN));
    divider.setAttribute("aria-valuemax", String(widthLimit()));
    if (!keep) return;
    try {
      localStorage.setItem(PANEL_STORE, String(panelWidth));
    } catch {
      // The width is only forgotten.
    }
  }
  divider.addEventListener("pointerdown", event => {
    if (event.button !== 0 || layout.hasAttribute("data-wide")) return;
    event.preventDefault();
    divider.setPointerCapture(event.pointerId);
    layout.setAttribute("data-dragging", "");
  });
  divider.addEventListener("pointermove", event => {
    if (!divider.hasPointerCapture(event.pointerId)) return;
    setWidth(layout.getBoundingClientRect().right - event.clientX - DIVIDER / 2);
  });
  const endDrag = (event: PointerEvent) => {
    if (!divider.hasPointerCapture(event.pointerId)) return;
    divider.releasePointerCapture(event.pointerId);
    layout.removeAttribute("data-dragging");
    setWidth(panelWidth, true);
  };
  divider.addEventListener("pointerup", endDrag);
  divider.addEventListener("pointercancel", endDrag);
  divider.addEventListener("dblclick", () => setWidth(PANEL_DEFAULT, true));
  divider.addEventListener("keydown", event => {
    const by = event.key === "ArrowLeft" ? PANEL_STEP : event.key === "ArrowRight" ? -PANEL_STEP : 0;
    if (by === 0 || layout.hasAttribute("data-wide")) return;
    event.preventDefault();
    setWidth(panelWidth + by, true);
  });

  /** Marks a line as important, or no longer; the vault keeps it, and it goes back when the vault refuses. */
  function markLine(segment: number, marked: boolean): void {
    if (!meeting) return;
    const shown = meeting;
    const keep = (on: boolean) => {
      shown.marked = shown.marked.filter(known => known !== segment);
      if (on) shown.marked.push(segment);
      live?.model.markLine(segment, on);
    };
    keep(marked);
    desktop.updateMeeting(shown.id, { mark: { segment, marked } }).catch((error: unknown) => {
      keep(!marked);
      drawSegments();
      host.fail(error);
    });
  }

  function drawSegments(): void {
    if (!meeting) return;
    const now = live?.model;
    const lines = now?.segments ?? segments;
    const empty = lines.size === 0;
    setHidden(transcriptEmpty, !empty);
    setText(transcriptEmpty, t(meeting.summaryOnly ? "docSourceGone" : "docTranscriptEmpty"));
    live?.original.draw();
    const names = now ? now.names : new Map(Object.entries(meeting.voices.names));
    const proposals = now ? now.proposals : new Map(Object.entries(meeting.voices.proposals));
    const pictures = now ? now.pictures : meeting.pictures;
    drawTranscript(now ? now.turns : turnsOf(lines.values()), {
      translate: t, names, proposals,
      marked: markedIds(lines.values(), now ? now.marks : meeting.marks, now ? now.marked : new Set(meeting.marked)),
      onMark: editable && !meeting.summaryOnly ? markLine : undefined,
      // A voice is named here, in the transcript, by a person at this device. A window that controls another device only reads.
      onVoice: editable ? (turn, head) => {
        const voice = turn.speaker;
        if (!voice || !meeting) return;
        voices.open(head, {
          meeting: meeting.id, voice, label: speakerName(voice, t, names), name: names.get(voice) ?? null,
          proposal: proposals.get(voice) ?? null, quotes: quotesOf(now ? now.settledTurns : turnsOf(lines.values()), voice),
          applied: next => now ? now.voicesEvent({ kind: "voices", meeting: meeting!.id, voices: next }) : void refreshVoices().catch(failed),
        });
      } : undefined,
      pictures: pictures.length === 0 ? undefined : {
        list: pictures, url: picture => desktop.meetingPictureUrl(meeting!.id, picture.id), caption: picture => pictureCaption(t, picture),
        open: picture => openPicture(picture),
      },
    });
  }

  /** Stops following the live text of a recording. */
  function stopLive(): void {
    liveToken += 1;
    live?.stop();
    live = null;
  }

  /**
   * When the opened meeting is the one that records, the transcript follows the live model like the live view: the provisional,
   * the final and the formatted text, and "Ver original". It stops when the document closes or the recording ends, and then
   * the meeting is read again from the vault.
   */
  async function follow(id: string): Promise<void> {
    stopLive();
    if (host.remote || host.recording()?.id !== id) return;
    const mine = liveToken;
    const model = new LiveModel();
    model.load(await bridge.live());
    if (mine !== liveToken || model.meeting !== id) return;
    const original = originalToggle(model, t);
    const off = model.onChange(() => drawSegments());
    const unlisten = await bridge.subscribe({
      transcript: event => model.transcript(event),
      summary: () => {},
      window: () => {},
      voices: event => model.voicesEvent(event),
      picture: event => model.pictureEvent(event),
    });
    const watch = window.setInterval(() => {
      if (host.recording()?.id === id) return;
      stopLive();
      reload().catch(failed);
    }, POLL_MS);
    const stop = (): void => {
      window.clearInterval(watch);
      unlisten();
      off();
      original.root.remove();
    };
    if (mine !== liveToken) return stop();
    live = { model, original, stop };
    panel.querySelector(".doc-transcript-tools")!.prepend(original.root);
    drawSegments();
  }

  /** The names changed (a voice was named, or two became one): the lines, the people and the proposals are read again. */
  async function refreshVoices(): Promise<void> {
    if (!meeting) return;
    await flush();
    const next = await desktop.getMeeting(meeting.id);
    meeting.voices = next.voices;
    meeting.segments = next.segments;
    meeting.people = next.people;
    meeting.unnamed = next.unnamed;
    meeting.waiting = next.waiting;
    segments = new Map(next.segments.map(line => [line.id, line]));
    people.set(meeting.people);
    drawSegments();
    host.changed();
  }

  /** Opens the panel on the cited lines, marks them, and brings the first one into view. */
  function showLines(ids: number[]): void {
    setPanel(true);
    transcriptList.querySelectorAll("[data-cited]").forEach(line => line.removeAttribute("data-cited"));
    let first: Element | undefined;
    for (const id of ids) {
      const line = transcriptList.querySelector(`[data-segment="${id}"]`);
      if (!line) continue;
      line.setAttribute("data-cited", "");
      first ??= line;
    }
    window.setTimeout(() => first?.scrollIntoView({ block: "center", behavior: window.matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" }), 60);
  }

  // --- The quote that a source marker shows -------------------------------------------------------------------------

  const quote = h("div", { class: "doc-quote popover", role: "dialog", inert: true, "aria-label": t("docSourceLines") });
  let quoteFor: Element | null = null;
  let quoteTimer = 0;

  function closeQuote(): void {
    quote.removeAttribute("data-open");
    quote.inert = true;
    quoteFor = null;
  }

  function openQuote(marker: Element): void {
    window.clearTimeout(quoteTimer);
    if (quoteFor === marker) return;
    quoteFor = marker;
    const ids = marker.hasAttribute("data-unsourced") || sourcesOf(marker).length === 0 ? [] : sourcesOf(marker);
    const found = ids.map(id => segments.get(id)).filter((line): line is LiveSegment => !!line).sort((a, b) => a.startMs - b.startMs);
    const lines = found.slice(0, QUOTE_LINES).map(line => h("p", { class: "doc-quote-line" },
      h("span", { class: "doc-quote-who", style: `--speaker: ${speakerColor(line.speaker)}` }, speakerName(line.speaker, t, new Map(Object.entries(meeting?.voices.names ?? {})))),
      h("span", { class: "doc-quote-time" }, ` · ${clock(line.startMs / 1000)}`), " — ", line.text));
    if (found.length === 0) lines.push(h("p", { class: "doc-quote-line doc-quote-none" }, t(meeting?.summaryOnly ? "docSourceGone" : "docUnsourced")));
    const see = h("button", { type: "button", class: "doc-quote-link" }, t("docSeeInTranscript"));
    see.addEventListener("click", () => {
      closeQuote();
      showLines(found.map(line => line.id));
    });
    const slot = thumbnails(picturesOf(found, QUOTE_PICTURES), "doc-quote-pictures", true);
    quote.replaceChildren(...lines, found.length > 0 ? see : "", ...(slot ? [slot] : []));
    const box = marker.getBoundingClientRect();
    const frame = layout.getBoundingClientRect();
    quote.style.top = `${box.bottom - frame.top + 6}px`;
    quote.style.left = `${Math.max(8, Math.min(box.left - frame.left - 12, frame.width - 380))}px`;
    quote.setAttribute("data-open", "");
    quote.inert = false;
  }

  /**
   * The pictures of the shared screens that were on show when the cited lines were said: for each line the latest picture
   * kept up to a few seconds after it started, oldest first, at most `limit`.
   */
  function picturesOf(lines: LiveSegment[], limit: number): MeetingPicture[] {
    if (!meeting || meeting.summaryOnly) return [];
    const shown = new Map<number, MeetingPicture>();
    for (const line of lines) {
      const latest = meeting.pictures.filter(picture => picture.atMs <= line.startMs + PICTURE_LAG_MS).sort((a, b) => b.atMs - a.atMs)[0];
      if (latest) shown.set(latest.id, latest);
    }
    return [...shown.values()].sort((a, b) => a.atMs - b.atMs).slice(0, limit);
  }

  /** The large picture of the viewer, with the other pictures of the meeting one step away (buttons and arrow keys). */
  function openPicture(picture: MeetingPicture, from?: HTMLElement): void {
    if (!meeting) return;
    const id = meeting.id;
    const all = [...meeting.pictures].sort((a, b) => a.atMs - b.atMs);
    viewer.openAt(all.map(known => ({ url: desktop.meetingPictureUrl(id, known.id), words: pictureCaption(t, known) })), Math.max(0, all.findIndex(known => known.id === picture.id)), from);
  }

  /** A row of thumbnails, each a button that opens the viewer at it. */
  function thumbnails(chosen: MeetingPicture[], className: string, captioned: boolean): HTMLElement | undefined {
    if (!meeting || chosen.length === 0) return undefined;
    const id = meeting.id;
    return h("div", { class: className, contenteditable: "false" }, ...chosen.map(picture => {
      const image = h("img", { src: desktop.meetingPictureUrl(id, picture.id), alt: "", decoding: "async", loading: "lazy" });
      const words = pictureCaption(t, picture);
      const button = h("button", { type: "button", class: "doc-thumb", "aria-label": `${t("pictureOpen")}: ${words}` }, image, captioned ? h("span", {}, words) : false);
      button.addEventListener("click", () => openPicture(picture, button));
      return button;
    }));
  }

  /** Under an item of the summary: the screens shared at the moments that it cites. */
  function strip(ids: number[], limit: number): HTMLElement | undefined {
    const lines = ids.map(id => segments.get(id)).filter((line): line is LiveSegment => !!line);
    return thumbnails(picturesOf(lines, limit), "doc-item-pictures", false);
  }

  const holdQuote = () => window.clearTimeout(quoteTimer);
  const leaveQuote = () => {
    window.clearTimeout(quoteTimer);
    quoteTimer = window.setTimeout(closeQuote, 220);
  };
  quote.addEventListener("pointerenter", holdQuote);
  quote.addEventListener("pointerleave", leaveQuote);
  article.addEventListener("pointerover", event => {
    const marker = (event.target as Element).closest(".source-marker");
    if (marker) openQuote(marker);
  });
  article.addEventListener("pointerout", event => {
    if ((event.target as Element).closest(".source-marker")) leaveQuote();
  });
  article.addEventListener("click", event => {
    const marker = (event.target as Element).closest(".source-marker");
    if (marker) openQuote(marker);
  });
  document.addEventListener("pointerdown", event => {
    if (quoteFor && !quote.contains(event.target as Node) && !(event.target as Element).closest?.(".source-marker")) closeQuote();
  });

  const layout = h("div", { class: "doc-layout" }, article, divider, panel, quote);
  // The transcript may take the whole width (`--layout-width`), so the panel and the document grow and shrink in pixels.
  new ResizeObserver(() => {
    layout.style.setProperty("--layout-width", `${layout.clientWidth}px`);
    setWidth(panelWidth);
    fitPanel();
  }).observe(layout);
  const voices = mountVoicePopover({ translate: t, refreshIcons: host.refreshIcons, fail: host.fail }, layout);
  const root = h("div", { class: "doc-view", hidden: true }, layout);

  // --- The menu ----------------------------------------------------------------------------------------------------

  /**
   * What the menu holds: only what the page does not show. The folder is a property under the title and "Regenerar
   * resumen" is a button of the summary, so neither is here.
   */
  function menuChoices(): MenuChoice[] {
    if (!meeting) return [];
    const id = meeting.id;
    return [
      {
        glyph: "copy", label: t("docCopy"), done: { glyph: "check", label: t("docCopied") },
        run: async () => {
          await flush();
          await desktop.copyMeeting(id, host.language());
        },
      },
      {
        glyph: "upload", label: t("docExport"), question: t("docExportAsk"),
        run: async () => {
          await flush();
          await desktop.exportMeeting(id, host.language());
        },
      },
      ...(meeting.summaryOnly ? [] : [{
        glyph: "scissors", label: t("docKeepSummary"), question: t("docKeepAsk"), danger: true, rule: true,
        run: async () => {
          await flush();
          await desktop.keepOnlyMeetingSummary(id);
          await reload();
          host.changed();
        },
      }]),
      {
        glyph: "trash-2", label: t("docDelete"), question: t("docDeleteAsk"), danger: true, rule: meeting.summaryOnly,
        run: async () => {
          pending = {};
          docDirty = false;
          await desktop.deleteMeeting(id);
          host.gone();
        },
      },
    ];
  }

  // --- Opening a meeting -------------------------------------------------------------------------------------------

  function showProperties(): void {
    if (!meeting) return;
    const locale = host.language();
    setText(dateValue, `${formatMeetingDate(meeting.startedAt, locale)} · ${formatMeetingLength(meeting.seconds)}`);
    people.set(meeting.people);
    tags.set(meeting.tags);
    showFolder();
  }

  function mountEditors(): void {
    if (!meeting) return;
    for (const editor of editors.values()) editor.destroy();
    editors = new Map();
    // The edited summary when the person edited it, the model's summary otherwise.
    const saved = meeting.summaryDoc ? disassemble(meeting.summaryDoc) : undefined;
    for (const section of SECTIONS) {
      const box = sectionBoxes.get(section)!;
      box.replaceChildren();
      editors.set(section, sectionEditor(box, saved?.[section] ?? fromSummary(meeting.summary, section), editable, t(SECTION_TITLES[section]), () => {
        docDirty = true;
        queue({});
      }, ids => strip(ids, ITEM_PICTURES)));
    }
    host.refreshIcons();
  }

  function showStatus(): void {
    if (!meeting) return;
    const writing = poll !== 0;
    const none = !meeting.summary && !meeting.summaryDoc && !meeting.summaryOnly;
    // While a pass works the bar says where it is. Without a summary, or after a pass that failed, the line says so.
    const line = failedPass && !writing ? "liveSummaryFailed" : none && !writing ? "docNoSummary" : undefined;
    setHidden(status, line === undefined);
    if (line) setText(statusText, t(line));
    progress.set(writing);
    setHidden(makeSummary, writing || !editable || meeting.segments.length === 0 || line === undefined);
    const noRegen = !editable || meeting.summaryOnly || meeting.segments.length === 0;
    setHidden(regenButton, noRegen);
    regenButton.disabled = writing;
    if (writing || noRegen) regenDisclosure.set(false);
  }

  /** The engines to choose from: this device, the plans that are signed in, and the provider servers. */
  async function loadEngines(): Promise<void> {
    const [state, servers] = await Promise.all([desktop.getMeetingsState(), desktop.getProviderServers()]);
    const options: EngineOption[] = [{ key: "local", label: t("meetingsEngineLocal"), engine: { kind: "local" } }];
    if (state.plans.chatgpt.signedIn) options.push({ key: "plan:chatgpt", label: t("meetingsEngineChatgpt"), engine: { kind: "plan", plan: "chatgpt" } });
    if (state.plans.copilot.signedIn) options.push({ key: "plan:copilot", label: t("meetingsEngineCopilot"), engine: { kind: "plan", plan: "copilot" } });
    for (const server of servers) options.push({ key: `server:${server.id}`, label: server.name, engine: { kind: "provider", server: server.id, model: "" } });
    engineOptions = options;
    engineSelect.replaceChildren(...options.map(option => h("option", { value: option.key }, option.label)));
    // It starts from what Settings use for the summary: the engine, its model, and how much it thinks.
    const profile = host.settings().summary;
    const current = profile.engine;
    const key = current.kind === "local" ? "local" : current.kind === "plan" ? `plan:${current.plan}` : `server:${current.server}`;
    engineSelect.value = options.some(option => option.key === key) ? key : options[0].key;
    modelInput.value = (current.kind === "provider" || current.kind === "plan") && engineSelect.value === key ? (current as { model?: string | null }).model ?? "" : "";
    effort = profile.effort ?? "low";
    drawEffort();
    drawEngine();
  }
  function drawEngine(): void {
    const local = engineSelect.value === "local";
    setHidden(modelField, local);
    modelInput.placeholder = t("docRegenModelAuto");
  }
  function drawEffort(): void {
    for (const [value, button] of effortButtons) setAttribute(button, "aria-pressed", String(value === effort));
  }
  engineSelect.addEventListener("change", () => {
    modelInput.value = "";
    drawEngine();
  });
  regenButton.addEventListener("click", () => {
    askBox.set(false);
    regenRun.disabled = false;
    if (regenDisclosure.open) void loadEngines().catch(failed);
  });
  regenRun.addEventListener("click", () => {
    // A summary that exists is replaced with its edits: the person confirms in place.
    askBox.set(true);
    regenRun.disabled = true;
    askYes.focus({ preventScroll: true });
  });
  askNo.addEventListener("click", () => {
    askBox.set(false);
    regenRun.disabled = false;
    regenRun.focus({ preventScroll: true });
  });
  askYes.addEventListener("click", () => {
    askBox.set(false);
    regenRun.disabled = false;
    regenerate().catch((error: unknown) => failed(error));
  });
  askBox.root.addEventListener("keydown", event => {
    if (event.key !== "Escape") return;
    event.stopPropagation();
    askNo.click();
  });

  /** Writes the summary again with the engine of the form, and watches it as `summarize` does. The edits go. */
  async function regenerate(): Promise<void> {
    if (!meeting) return;
    const id = meeting.id;
    const option = engineOptions.find(known => known.key === engineSelect.value) ?? engineOptions[0];
    const model = modelInput.value.trim();
    await flush();
    regenDisclosure.set(false);
    if (meeting.summaryDoc || meeting.edited) await desktop.updateMeeting(id, { resetSummary: true });
    await summarize({ engine: option.engine, ...(option.engine.kind !== "local" && model ? { model } : {}), effort }, true);
  }

  /** The words of the work of this pass reach the bar. A pass that failed stops the wait. */
  function onSummaryEvent(event: SummaryEvent): void {
    if (!meeting || event.meeting !== meeting.id || poll === 0) return;
    if (event.kind === "stage") drawProgress({ stage: event.stage, part: event.part, of: event.of });
    else if (event.kind === "state" && event.state === "failed") {
      failedPass = true;
      window.clearInterval(poll);
      poll = 0;
      showStatus();
    }
  }
  if (isTauri()) void listen<SummaryEvent>("meeting-summary", event => onSummaryEvent(event.payload));

  /** Shows what the vault holds of a meeting, with new editors for the summary. */
  function show(next: MeetingDocument): void {
    meeting = next;
    segments = new Map(next.segments.map(line => [line.id, line]));
    if (title !== document.activeElement) {
      // A title that is still the recorder's shows as "Reunión de Zoom"; nothing is saved until the person types.
      title.value = meetingTitle(next, t);
      grow(title);
    }
    if (notes !== document.activeElement) {
      notes.value = next.notes;
      grow(notes);
    }
    showProperties();
    showSuggestion();
    mountEditors();
    tasksList.set(next.tasks);
    drawSegments();
    showStatus();
    setHidden(transcriptToggle, false);
    host.refreshIcons();
  }

  async function reload(): Promise<void> {
    if (!meeting) return;
    show(await desktop.getMeeting(meeting.id));
  }

  /**
   * Asks for the summary and watches for it: the meeting is read again every few seconds until the summary changes. With
   * `again` the engine, model and effort are the ones the person chose in the form, and the model's summary shows at once.
   */
  async function summarize(again?: { engine: MeetingEngine; model?: string; effort: Effort }, afterReset = false): Promise<void> {
    if (!meeting) return;
    const id = meeting.id;
    const before = meeting.summary?.updatedAt ?? 0;
    failedPass = false;
    drawProgress();
    if (again) await desktop.regenerateMeetingSummary(id, again);
    else await desktop.updateMeetingSummary(id);
    window.clearInterval(poll);
    polls = 0;
    poll = window.setInterval(async () => {
      polls += 1;
      try {
        const next = await desktop.getMeeting(id);
        if (meeting?.id !== id) return stop();
        const done = !!next.summary && next.summary.updatedAt !== before && !next.summary.live;
        if (done || polls >= POLL_LIMIT) {
          stop();
          if (!docDirty && Object.keys(pending).length === 0) show(next);
          else showStatus();
        }
      } catch {
        stop();
      }
    }, POLL_MS);
    // After a reset the model's summary shows at once, with the edits gone.
    if (afterReset) await reload();
    showStatus();
    function stop(): void {
      window.clearInterval(poll);
      poll = 0;
      showStatus();
    }
  }

  const api = {
    root,
    /** Opens a meeting. The one that was open saves first. */
    async open(id: string): Promise<void> {
      await flush();
      window.clearInterval(poll);
      poll = 0;
      closeQuote();
      setPanel(false);
      failedPass = false;
      regenDisclosure.set(false);
      const next = await desktop.getMeeting(id);
      setHidden(root, false);
      pending = {};
      docDirty = false;
      show(next);
      void follow(id).catch(() => {});
    },
    /** Saves what is queued and drops the meeting from memory: the editors, the lines, and the summary. */
    async close(): Promise<void> {
      await flush();
      window.clearInterval(poll);
      poll = 0;
      closeQuote();
      stopLive();
      more.close();
      folderPopover.close();
      for (const editor of editors.values()) editor.destroy();
      editors = new Map();
      for (const box of sectionBoxes.values()) box.replaceChildren();
      transcriptList.replaceChildren();
      segments = new Map();
      meeting = null;
      setHidden(root, true);
    },
    /** The id of the meeting that is open. */
    id: () => meeting?.id ?? null,
    /** Saves now. */
    flush,
    /** Shows the cited line in the transcript panel. */
    reveal: (line: number) => showLines([line]),
    retranslate(): void {
      retitle();
      people.retranslate();
      tags.retranslate();
      tasksList.retranslate();
      if (meeting) {
        showProperties();
        showStatus();
        drawSegments();
      }
      setText(transcriptEmpty, t(meeting?.summaryOnly ? "docSourceGone" : "docTranscriptEmpty"));
    },
  };
  return api;
}
