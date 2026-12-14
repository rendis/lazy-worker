import "./meeting-document.css";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { desktop, type MeetingChange, type MeetingDocument, type MeetingEngine, type MeetingFolder, type MeetingPicture, type MeetingsSettings } from "../bridge/desktop";
import { collapse, fill, h, icon, labels, mountDisclosure, setAttribute, setText, tipped } from "../ui/dom";
import { actionButton, confirmInline, iconButton, notice, segments as segmentsGroup, suggestionBar, tip } from "../ui/ui";
import {
  assemble, disassemble, fromSummary, sectionEditor, SECTIONS, type Section, type SectionEditor,
} from "./meeting-editor";
import { createBridge } from "./meeting-bridge";
import { clock, LiveModel, markedIds, meetingTitle, originalToggle, progressOf, speakerName, stageWords, transcriptDrawer, turnsOf, type LiveRecording, type LiveSegment, type SummaryEvent, type SummaryStage } from "./meeting-live";
import { meetingParticipants } from "./meeting-participants";
import { mountVoicePopover, pictureCaption, pictureViewer, quotesOf } from "./meeting-voices";
import { mountTasks } from "./meeting-tasks";
import { moreMenu, mountPopover, type MenuChoice } from "../ui/menus";
import type { Language, Message } from "../i18n/messages";
import { formatMeetingDate, formatMeetingLength } from "../ui/time";
import { setHidden, swap } from "../ui/motion";
import { tabset } from "../ui/tabs";
import { afterReveal, conceal } from "./meeting-navigation";
import { isMeetingFavorite, onMeetingFavoritesChanged, toggleMeetingFavorite } from "../bridge/meeting-favorites";
import coverImage from "../assets/mountains.jpg";

export type MeetingDocumentTab = "summary" | "notes" | "transcript";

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
  backLabel(): Message;
  /** The properties changed, or the meeting is gone: the library reads its list again. */
  changed(): void;
  /** A meeting that no longer exists (deleted here) closes its document. */
  gone(): void;
  /** The recording that runs now, from the state that the view reads: a document of that meeting shows its live text. */
  recording(): LiveRecording | null;
  /** Who writes the summaries: whether the person chose it, and the place where they do. */
  summaries?: { chosen(): boolean; choose(from: HTMLElement): void };
};

const SAVE_DELAY = 1200;
const SECTION_TITLES: Record<Section, Message> = { decisions: "docAgreements", questions: "docOpenItems", keyPoints: "docKeyPoints" };
/** How many cited lines a marker shows, and how long the summary is polled while it is written again. */
const QUOTE_LINES = 3;
/** A picture counts for a line that began up to this long before the picture was kept (a slide changes as it is spoken of). */
const PICTURE_LAG_MS = 5000;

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
  let saveEpoch = 0;
  let poll = 0;
  let activeSource: { button: HTMLElement; scrollTop: number } | undefined;
  let polls = 0;

  // --- Saving ------------------------------------------------------------------------------------------------------

  /** The summary as the one document of the vault, from the editors as they are now. */
  function currentDoc(): string {
    const blocks = Object.fromEntries(SECTIONS.map(section => [section, editors.get(section)?.blocks() ?? []])) as Record<Section, ReturnType<SectionEditor["blocks"]>>;
    const titles = Object.fromEntries(SECTIONS.map(section => [section, t(SECTION_TITLES[section])])) as Record<Section, string>;
    return assemble(blocks, titles);
  }

  function queue(change: MeetingChange): void {
    if (!meeting) return;
    Object.assign(pending, change);
    window.clearTimeout(timer);
    timer = window.setTimeout(() => void flush(), SAVE_DELAY);
  }

  /** Saves what is queued. A failure puts the change back, so the next save sends it again. Resolves when it is done. */
  function flush(): Promise<void> {
    window.clearTimeout(timer);
    const id = meeting?.id;
    if (id === undefined || !editable) return chain;
    const epoch = saveEpoch;
    chain = chain.then(async () => {
      if (epoch !== saveEpoch || meeting?.id !== id) return;
      if (docDirty) {
        pending.summaryDoc = currentDoc();
        docDirty = false;
      }
      const change = pending;
      if (Object.keys(change).length === 0) return;
      pending = {};
      try {
        await desktop.updateMeeting(id, change);
        if (epoch !== saveEpoch || meeting?.id !== id) return;
        if (change.summaryDoc !== undefined || change.tasks) meeting.edited = true;
        host.changed();
      } catch (error) {
        if (epoch !== saveEpoch || meeting?.id !== id) return;
        // The next write takes this patch and the newer edits together, in the order they were written.
        pending = { ...change, ...pending };
        if (change.summaryDoc !== undefined) docDirty = true;
        host.fail(error);
      }
    });
    return chain;
  }

  async function canLeave(): Promise<boolean> {
    await flush();
    return !docDirty && Object.keys(pending).length === 0;
  }

  // --- The top line ------------------------------------------------------------------------------------------------

  const backText = h("span");
  const crumb = h("span", { class: "doc-crumb-title" });
  const back = h("button", { type: "button", class: "doc-back" }, icon("chevron-left"), backText);
  back.addEventListener("click", host.back);
  // The transcript beside the summary or the notes: it sits with the tabs it changes, in words, and goes while the
  // Transcript tab shows, where it has nothing to add.
  const transcriptToggle = actionButton({
    icon: "panel-right", label: [bind(h("span", { class: "doc-split-label" }), "docSplitShort")], class: "doc-split",
    attributes: { "aria-pressed": "false" },
  });
  const splitTip = tip({ textKey: "docSplitTranscript" }, transcriptToggle);
  // The meeting's own actions sit beside its title: the star, and one More menu with the rest.
  const favoriteControl = iconButton({ icon: "star", label: t("docAddFavorite"), class: "doc-favorite", attributes: { "aria-pressed": "false" } });
  const copyStatus = h("span", { class: "visually-hidden", role: "status" });
  async function copyDocument(): Promise<void> {
    if (!meeting) return;
    const id = meeting.id;
    if (!await canLeave()) return;
    await desktop.copyMeeting(id, host.language());
    setText(copyStatus, t("docCopied"));
  }
  favoriteControl.button.addEventListener("click", () => {
    if (meeting) void toggleMeetingFavorite(meeting.id).catch(host.fail);
  });
  onMeetingFavoritesChanged(() => drawToolbar());
  // The document's own actions sit in the one More menu of the app; `choices` is read each time it opens.
  const failed = (error: unknown) => host.fail(error);
  const more = moreMenu({ label: t("docMenu"), fail: failed, choices: () => menuChoices(), refreshIcons: () => host.refreshIcons() });
  track(() => more.setLabel(t("docMenu")));
  const menuBox = more.root;
  const top = h("div", { class: "doc-top" },
    h("div", { class: "doc-crumb" }, back, h("span", { class: "doc-crumb-divider", "aria-hidden": "true" }, "/"), crumb));
  const cover = h("div", { class: "doc-cover" }, h("img", { src: coverImage, alt: "" }));
  const coverBox = collapse(cover);
  function toggleCover(): void {
    if (!meeting) return;
    const visible = coverIsVisible();
    meeting.cover = !visible;
    queue({ cover: !visible });
    drawToolbar();
    void flush();
  }

  // --- Title and properties ----------------------------------------------------------------------------------------

  const title = h("textarea", { class: "doc-title", rows: "1", maxlength: "300", spellcheck: "true", "aria-label": t("docTitle") });
  const grow = (area: HTMLTextAreaElement) => {
    area.style.height = "auto";
    area.style.height = `${area.scrollHeight}px`;
  };
  title.readOnly = !editable;
  title.addEventListener("input", () => {
    grow(title);
    const name = title.value.replace(/\s+/g, " ").trim();
    setText(crumb, name);
    queue({ title: name });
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
    setText(suggestText, suggestion ? fill(t("liveTitleSuggested"), { title: suggestion }) : "");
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
      list.replaceChildren(...items.map((word, index) => {
        const remove = h("button", { type: "button", class: "doc-token-x", "aria-label": `${t("docRemoveToken")}: ${word}` }, icon("x"));
        remove.addEventListener("click", () => {
          items = items.filter(other => other !== word);
          draw();
          changed(items);
        });
        setHidden(remove, !editable);
        const initial = prefix ? undefined : h("span", {
          class: "doc-person-initial", "aria-hidden": "true", "data-tone": String(index % 4),
        }, Array.from(word.trim())[0]?.toLocaleUpperCase(host.language()) ?? "");
        return h("span", { class: "doc-token", title: word }, initial, h("span", { class: "doc-token-text" }, `${prefix}${word}`), tipped(remove, `${t("docRemoveToken")}: ${word}`));
      }));
      host.refreshIcons();
    }
    const root = h("span", { class: "doc-tokens-box" }, list, addTip, input);
    for (const node of [add, addTip]) setHidden(node, !editable);
    return { root, set(next: string[]) { input.value = ""; items = [...next]; draw(); }, retranslate() { add.setAttribute("aria-label", t(addKey)); addTip.dataset.tip = t(addKey); input.setAttribute("aria-label", t(addKey)); } };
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

  function drawMeta(): void {
    if (meeting) properties.toggleAttribute("data-tags", meeting.tags.length > 0);
  }

  function showFolder(): void {
    const name = meeting?.folder ? host.folders().find(folder => folder.id === meeting!.folder)?.name : undefined;
    setText(folderButton.querySelector<HTMLElement>(".doc-folder-name")!, name ?? (meeting?.folder ? "…" : t("docNoFolder")));
    folderPanel.replaceChildren(...folderList(meeting?.folder ?? null, folder => {
      folderPopover.close();
      moveTo(folder);
    }));
    drawMeta();
    host.refreshIcons();
  }

  const property = (glyph: string, key: Message, value: HTMLElement) =>
    h("div", { class: "doc-prop", "data-property": key }, h("span", { class: "doc-prop-label" }, icon(glyph), bind(h("span"), key)), value);
  const properties = h("div", { class: "doc-props", role: "group", "aria-label": t("docProperties") },
    property("calendar-days", "docDate", dateValue), property("users-round", "docParticipants", people.root),
    property("folder", "docFolder", folderBox), property("tag", "docTags", tags.root),
    property("lock-keyhole", "docPrivacy", h("span", { class: "doc-prop-value" }, bind(h("span"), "docPrivateValue"))));
  track(() => properties.setAttribute("aria-label", t("docProperties")));

  // --- The summary -------------------------------------------------------------------------------------------------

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
  const regenAsk = confirmInline({ question: bind(h("span"), "docRegenAsk"), yes: bind(h("span"), "docRegenRun"), yesIcon: "sparkles", class: "doc-regen-ask" });
  const { yes: askYes, no: askNo } = regenAsk;
  const askBox = collapse(regenAsk.root);
  const field = (key: Message, control: HTMLElement) => h("label", { class: "doc-regen-field" }, bind(h("span", { class: "doc-regen-label" }), key), control);
  const modelField = field("docRegenModel", modelInput);
  const regenFields = h("div", { class: "doc-regen-fields" },
    field("docRegenEngine", h("span", { class: "group-by-control" }, engineSelect, icon("chevron-down"))), modelField,
    h("div", { class: "doc-regen-field" }, bind(h("span", { class: "doc-regen-label" }), "docRegenEffort"), effortGroup));
  const regenCancel = actionButton({ icon: "x", label: bind(h("span"), "cancel") });
  const regenForm = collapse(h("div", { class: "doc-regen" }, bind(h("h2"), "docRegenerate"), regenFields,
    h("div", { class: "doc-regen-actions" }, regenCancel, regenRun), askBox.root));
  regenCancel.addEventListener("click", () => {
    regenForm.set(false);
    more.button.focus({ preventScroll: true });
  });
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
  const makeWords = h("span");
  const makeSummary = actionButton({ icon: "sparkles", label: makeWords, class: "doc-make-summary" });
  status.append(icon("info"), statusText, makeSummary);
  /** Nobody writes the summaries yet: the line says so, and its button leads to the place where that is chosen. */
  const unchosen = () => host.summaries !== undefined && !host.summaries.chosen();
  makeSummary.addEventListener("click", () => {
    if (unchosen()) host.summaries!.choose(makeSummary);
    else summarize().catch((error: unknown) => host.fail(error));
  });

  const sectionBoxes = new Map<Section, HTMLElement>();
  const sections = SECTIONS.map(section => {
    const host_ = h("div", { class: "doc-editor" });
    sectionBoxes.set(section, host_);
    return h("section", { class: "doc-section", "data-section": section }, bind(h("h2"), SECTION_TITLES[section]), host_);
  });
  const tasksList = mountTasks({
    translate: t, refreshIcons: host.refreshIcons, editable,
    source: (ids, unsourced) => source(ids, unsourced, ITEM_PICTURES),
    changed: next => {
      if (meeting) meeting.tasks = next;
      queue({ tasks: next });
    },
  });
  const tasksSection = h("section", { class: "doc-section doc-section-tasks" },
    h("div", { class: "doc-section-heading" }, bind(h("h2"), "docNextSteps"), tasksList.add), tasksList.root);
  // Decisiones, Pendientes, Preguntas abiertas, Puntos clave, as in the mockup.
  const ordered = [regenForm.root, progress.root, status, sections[0], tasksSection, sections[1], sections[2]];

  const notes = h("textarea", { class: "doc-notes", rows: "3", spellcheck: "true", "aria-labelledby": "doc-notes-title" });
  notes.addEventListener("input", () => {
    grow(notes);
    queue({ notes: notes.value });
  });
  notes.addEventListener("blur", () => void flush());
  notes.readOnly = !editable;
  track(() => { notes.placeholder = t("docNotesPlaceholder"); });
  const notesSection = h("section", { class: "doc-section doc-section-notes" }, bind(h("h2", { id: "doc-notes-title", class: "visually-hidden" }), "docNotes"), notes);
  const summaryPanel = h("div", { class: "doc-tab-summary" }, ...ordered);
  const notesPanel = h("div", { class: "doc-tab-notes" }, notesSection);
  const transcriptPanel = h("div", { class: "doc-tab-transcript" });
  const lossPanel = h("div", { class: "doc-loss", hidden: true });
  const tabs = tabset({
    id: host.remote ? "remote-acta" : "acta", className: "doc-tabs", label: t("docSections"), labelKey: "docSections", translate: t,
    natural: true,
    tabs: [
      { id: "summary", title: "docSummary", icon: "align-left", panel: summaryPanel },
      { id: "notes", title: "docMyNotes", icon: "square-pen", panel: notesPanel },
      { id: "transcript", title: "docTranscript", icon: "audio-lines", panel: transcriptPanel },
    ],
    onSelect: id => {
      summaryPanel.inert = id !== "summary";
      notesPanel.inert = id !== "notes";
      transcriptPanel.inert = id !== "transcript";
      setHidden(splitTip, id === "transcript");
      if (id === "transcript") dockTranscript();
      else if (!layout.hasAttribute("data-panel")) panel.inert = true;
    },
  });
  const tabEnd = h("div", { class: "doc-tab-end" }, splitTip);
  const tabBar = h("div", { class: "doc-tab-bar" }, tabs.bar, tabEnd);
  const titleLine = h("div", { class: "doc-title-line" }, title,
    editable && h("div", { class: "doc-title-tools" }, favoriteControl.root, menuBox, copyStatus));
  const page = h("div", { class: "doc-page" }, titleLine, suggestBox.root, properties, lossPanel, tabBar, tabs.panels);
  const article = h("article", { class: "doc" }, coverBox.root, page);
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
  const returnSource = h("button", { type: "button", class: "doc-source-return", hidden: true }, icon("arrow-left"), bind(h("span"), "docReturnSource"));
  returnSource.addEventListener("click", () => {
    const origin = activeSource;
    activeSource = undefined;
    setHidden(returnSource, true);
    tabs.select("summary");
    afterReveal(summaryPanel, () => {
      article.scrollTop = origin?.scrollTop ?? 0;
      origin?.button.focus({ preventScroll: true });
    });
  });
  const closeControl = iconButton({ icon: "x", label: t("close"), class: "doc-close-transcript" });
  const panelClose = closeControl.button;
  const closeTip = closeControl.root;
  track(() => closeControl.setLabel(t("close")));
  const expandControl = iconButton({ icon: "maximize-2", label: t("docExpand"), class: "doc-expand", attributes: { "aria-pressed": "false" } });
  const expand = expandControl.button;
  expand.append(icon("minimize-2"));
  const expandTip = expandControl.root;
  const panel = h("aside", { class: "doc-transcript", "aria-labelledby": "doc-transcript-title", inert: true },
    h("div", { class: "doc-transcript-head" }, bind(h("h2", { id: "doc-transcript-title" }), "docTranscript"), h("span", { class: "doc-transcript-tools" }, expandTip, closeTip)),
    h("div", { class: "doc-transcript-scroll" }, returnSource, transcriptList, transcriptEmpty));
  const drawTranscript = transcriptDrawer(transcriptList);
  const viewer = pictureViewer({ translate: t });

  function dockTranscript(): void {
    setPanel(false);
    transcriptPanel.append(panel);
    panel.inert = false;
  }

  function setPanel(open: boolean): void {
    if (open && panel.parentElement !== layout) layout.append(panel);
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
    setAttribute(expand, "aria-pressed", String(on));
    drawExpandWords();
  }
  function drawExpandWords(): void {
    const words = t(expand.getAttribute("aria-pressed") === "true" ? "docRestore" : "docExpand");
    expand.setAttribute("aria-label", words);
    expandTip.dataset.tip = words;
  }
  track(drawExpandWords);
  transcriptToggle.addEventListener("click", () => {
    if (tabs.selected() === "transcript") tabs.select("summary");
    setPanel(!panel.hasAttribute("data-open"));
    if (panel.hasAttribute("data-open")) panelClose.focus({ preventScroll: true });
  });
  panelClose.addEventListener("click", () => {
    setPanel(false);
    transcriptToggle.focus({ preventScroll: true });
  });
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
    const turns = now ? now.turns : turnsOf(lines.values());
    const id = meeting.id;
    const applied = (next: MeetingDocument["voices"]) => {
      if (meeting?.id !== id) return;
      now?.voicesEvent({ kind: "voices", meeting: id, voices: next });
      void refreshVoices().catch(failed);
    };
    participants?.draw(meeting.summaryOnly ? null : {
      meeting: id, turns: now ? now.settledTurns : turns, voices: now ? now.voiceState : meeting.voices, applied,
    });
    drawTranscript(turns, {
      translate: t, names, proposals,
      marked: markedIds(lines.values(), now ? now.marks : meeting.marks, now ? now.marked : new Set(meeting.marked)),
      onMark: editable && !meeting.summaryOnly ? markLine : undefined,
      // A voice is named here, in the transcript, by a person at this device. A window that controls another device only reads.
      onVoice: editable ? (turn, head) => {
        const voice = turn.speaker;
        if (!voice || !meeting) return;
        voices.open(head, {
          meeting: meeting.id, voice, voiceState: now?.voiceState ?? meeting.voices, label: speakerName(voice, t, names), name: names.get(voice) ?? null,
          proposal: proposals.get(voice) ?? null, quotes: quotesOf(now ? now.settledTurns : turns, voice),
          applied,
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
    const current = meeting;
    if (!await canLeave() || meeting !== current) return;
    const next = await desktop.getMeeting(current.id);
    if (meeting !== current) return;
    meeting.voices = next.voices;
    meeting.segments = next.segments;
    meeting.people = next.people;
    meeting.unnamed = next.unnamed;
    meeting.waiting = next.waiting;
    segments = new Map(next.segments.map(line => [line.id, line]));
    people.set(meeting.people);
    drawSourceNames();
    drawSegments();
    host.changed();
  }

  /** Reveals a source in the transcript and keeps the place to return to from that tab. */
  function showLines(ids: number[], from?: HTMLElement): void {
    activeSource = from ? { button: from, scrollTop: article.scrollTop } : undefined;
    setHidden(returnSource, !activeSource);
    if (tabs.selected() !== "transcript") tabs.select("transcript");
    else dockTranscript();
    transcriptList.querySelectorAll("[data-cited]").forEach(line => line.removeAttribute("data-cited"));
    const cited = ids.map(id => transcriptList.querySelector<HTMLElement>(`[data-segment="${id}"]`)).filter(line => line !== null);
    for (const line of cited) line.setAttribute("data-cited", "");
    afterReveal(transcriptPanel, () => {
      const first = cited[0];
      if (!first?.isConnected) {
        transcriptPanel.tabIndex = -1;
        transcriptPanel.focus({ preventScroll: true });
        return;
      }
      first.tabIndex = -1;
      first.focus({ preventScroll: true });
      first.scrollIntoView({ block: "center" });
    });
  }

  /** The evidence shown inline under the statement it supports. */
  function source(ids: number[], unsourced: boolean, pictureLimit: number): HTMLElement | undefined {
    if (ids.length === 0 && !unsourced) return;
    const lines = [...new Set(ids)].flatMap(id => segments.get(id) ?? []).sort((a, b) => a.startMs - b.startMs);
    const time = lines[0] ? clock(lines[0].startMs / 1000) : "";
    const label = h("span", { "data-source-time": time });
    setText(label, time ? `${t("docViewSource")} · ${time}` : t("docViewSource"));
    const button = h("button", { type: "button", class: "doc-source-toggle" }, icon("quote"), label, icon("chevron-down"));
    const names = new Map(Object.entries(meeting?.voices.names ?? {}));
    const quotes = lines.slice(0, QUOTE_LINES).map(line => {
      const name = speakerName(line.speaker, t, names);
      return h("div", { class: "doc-source-line" },
        h("div", { class: "doc-source-by" }, h("strong", { "data-source-line": String(line.id) }, name), h("span", {}, clock(line.startMs / 1000))),
        h("p", {}, line.text));
    });
    if (quotes.length === 0) quotes.push(h("p", { class: "doc-source-line doc-quote-none" }, t(meeting?.summaryOnly ? "docSourceGone" : "docUnsourced")));
    const jump = h("button", { type: "button", class: "doc-quote-link" }, bind(h("span"), "docSeeInTranscript"), icon("arrow-right"));
    jump.addEventListener("click", () => showLines(lines.map(line => line.id), button));
    const shots = thumbnails(picturesOf(lines, pictureLimit), "doc-quote-pictures", true);
    const body = collapse(h("blockquote", { class: "doc-source-text" }, ...quotes, lines.length > 0 && jump, shots));
    mountDisclosure(button, body.root);
    return h("div", { class: "doc-source", contenteditable: "false" }, button, body.root);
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

  const layout = h("div", { class: "doc-layout" }, article, divider, panel);
  const participants = editable ? meetingParticipants({ translate: t, refreshIcons: host.refreshIcons, fail: host.fail, buttonLabelKey: "voiceParticipants" }, layout) : null;
  if (participants) tabEnd.prepend(participants.root);
  const voices = mountVoicePopover({ translate: t, refreshIcons: host.refreshIcons, fail: host.fail }, layout);
  const root = h("div", { class: "doc-view", "data-cover": "auto", hidden: true }, layout);

  function coverIsVisible(): boolean {
    return meeting?.cover ?? layout.clientWidth >= 900;
  }

  function drawToolbar(): void {
    if (!meeting) return;
    setText(backText, t(host.backLabel()));
    setText(crumb, title.value || meetingTitle(meeting, t));
    const favorite = isMeetingFavorite(meeting.id);
    setAttribute(favoriteControl.button, "aria-pressed", String(favorite));
    favoriteControl.setLabel(t(favorite ? "docRemoveFavorite" : "docAddFavorite"));
    const showing = coverIsVisible();
    root.dataset.cover = meeting.cover === undefined ? "auto" : String(meeting.cover);
    coverBox.set(showing);
  }

  new ResizeObserver(() => {
    layout.style.setProperty("--layout-width", `${layout.clientWidth}px`);
    setWidth(panelWidth);
    fitPanel();
    if (meeting && !root.hidden) drawToolbar();
  }).observe(layout);

  function drawSourceNames(): void {
    if (!meeting) return;
    const names = new Map(Object.entries(meeting.voices.names));
    for (const label of root.querySelectorAll<HTMLElement>("[data-source-line]")) {
      const line = segments.get(Number(label.dataset.sourceLine));
      if (line) setText(label, speakerName(line.speaker, t, names));
    }
  }

  function drawLoss(): void {
    const losses = meeting?.losses ?? [];
    lossPanel.replaceChildren(...(losses.length > 0 ? [
      notice({ icon: "triangle-alert", text: t("docLossWarning") }),
      h("ul", {}, ...losses.map(loss => {
        const reason = loss.reason as string;
        const reasons: Record<string, Message> = {
          capture: "docLossCapture", queue: "docLossQueue", model: "docLossModel", storage: "docLossStorage", interrupted: "docLossInterrupted",
        };
        return h("li", {}, `${clock(loss.startMs / 1000)}–${clock(loss.endMs / 1000)} · ${t(reasons[reason] ?? "docLossInterrupted")}`);
      })),
    ] : []));
    setHidden(lossPanel, losses.length === 0);
  }

  // --- The menu ----------------------------------------------------------------------------------------------------

  /**
   * What the menu holds: only what the page does not show. The folder is a property under the title and "Regenerar
   * resumen" is a button of the summary, so neither is here.
   */
  function menuChoices(): MenuChoice[] {
    if (!meeting) return [];
    const id = meeting.id;
    return [
      { glyph: "copy", label: t("docCopy"), run: copyDocument, done: { glyph: "check", label: t("docCopied") } },
      {
        glyph: "upload", label: t("docExport"), question: t("docExportAsk"),
        run: async () => {
          if (await canLeave()) await desktop.exportMeeting(id, host.language());
        },
      },
      { glyph: "image", label: t(coverIsVisible() ? "docRemoveCover" : "docAddCover"), run: toggleCover },
      ...(!meeting.summaryOnly && meeting.segments.length > 0 && poll === 0 ? [{
        glyph: "refresh-cw", label: t("docRegenerate"), run: showRegen,
      }] : []),
      {
        glyph: "tag", label: t("docTags"),
        run: () => {
          properties.setAttribute("data-edit-tags", "");
          tags.root.querySelector<HTMLButtonElement>(".doc-token-add")?.focus({ preventScroll: true });
        },
      },
      ...(meeting.summaryOnly ? [] : [{
        glyph: "scissors", label: t("docKeepSummary"), question: t("docKeepAsk"), danger: true, rule: true,
        run: async () => {
          const epoch = saveEpoch;
          if (!await canLeave() || epoch !== saveEpoch) return;
          await desktop.keepOnlyMeetingSummary(id);
          if (epoch === saveEpoch) await reload();
          host.changed();
        },
      }]),
      {
        glyph: "trash-2", label: t("docDelete"), question: t("docDeleteAsk"), danger: true, rule: meeting.summaryOnly,
        run: async () => {
          const epoch = saveEpoch;
          if (!await canLeave() || epoch !== saveEpoch) return;
          await desktop.deleteMeeting(id);
          if (epoch === saveEpoch) host.gone();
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
      }, (ids, unsourced) => source(ids, unsourced, ITEM_PICTURES)));
    }
    host.refreshIcons();
  }

  function showStatus(): void {
    if (!meeting) return;
    const writing = poll !== 0;
    const none = !meeting.summary && !meeting.summaryDoc && !meeting.summaryOnly;
    // While a pass works the bar says where it is. Without a summary, or after a pass that failed, the line says so.
    const line = failedPass && !writing ? "liveSummaryFailed" : none && !writing ? (unchosen() ? "docNoSummaryUnchosen" : "docNoSummary") : undefined;
    setHidden(status, line === undefined);
    if (line) setText(statusText, t(line));
    setText(makeWords, t(unchosen() ? "docChooseSummaries" : "docMakeSummary"));
    progress.set(writing);
    setHidden(makeSummary, writing || !editable || meeting.segments.length === 0 || line === undefined);
    const noRegen = !editable || meeting.summaryOnly || meeting.segments.length === 0;
    if (writing || noRegen) regenForm.set(false);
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
  async function showRegen(): Promise<void> {
    tabs.select("summary");
    askBox.set(false);
    regenRun.disabled = true;
    regenForm.set(true);
    await loadEngines();
    regenRun.disabled = false;
    afterReveal(summaryPanel, () => {
      engineSelect.focus({ preventScroll: true });
      engineSelect.scrollIntoView({ block: "nearest" });
    });
  }
  regenRun.addEventListener("click", () => {
    // A summary that exists is replaced with its edits: the person confirms in place.
    askBox.set(true);
    regenRun.disabled = true;
    askNo.focus({ preventScroll: true });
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

  /** Writes the summary again with the engine of the form, and watches it as `summarize` does. The edits go. */
  async function regenerate(): Promise<void> {
    if (!meeting) return;
    const id = meeting.id;
    const option = engineOptions.find(known => known.key === engineSelect.value) ?? engineOptions[0];
    const model = modelInput.value.trim();
    const epoch = saveEpoch;
    if (!await canLeave() || epoch !== saveEpoch) return;
    regenForm.set(false);
    if (meeting.summaryDoc || meeting.edited) await desktop.updateMeeting(id, { resetSummary: true });
    if (epoch !== saveEpoch) return;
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
    const changedDocument = meeting?.id !== next.id;
    meeting = next;
    segments = new Map(next.segments.map(line => [line.id, line]));
    if (changedDocument || title !== document.activeElement) {
      // A title that is still the recorder's shows as "Reunión de Zoom"; nothing is saved until the person types.
      title.value = meetingTitle(next, t);
      grow(title);
    }
    if (changedDocument || notes !== document.activeElement) {
      notes.value = next.notes;
      grow(notes);
    }
    showProperties();
    showSuggestion();
    drawLoss();
    drawToolbar();
    mountEditors();
    tasksList.set(next.tasks);
    drawSegments();
    showStatus();
    setHidden(splitTip, tabs.selected() === "transcript");
    host.refreshIcons();
  }

  async function reload(): Promise<void> {
    if (!meeting) return;
    // A new document, a lock, or even a completed save during this read invalidates the snapshot.
    const current = meeting;
    if (!await canLeave() || meeting !== current) return;
    const saved = chain;
    const next = await desktop.getMeeting(current.id);
    if (meeting === current && chain === saved && !docDirty && Object.keys(pending).length === 0) show(next);
  }

  /**
   * Asks for the summary and watches for it: the meeting is read again every few seconds until the summary changes. With
   * `again` the engine, model and effort are the ones the person chose in the form, and the model's summary shows at once.
   */
  async function summarize(again?: { engine: MeetingEngine; model?: string; effort: Effort }, afterReset = false): Promise<void> {
    if (!meeting) return;
    const id = meeting.id;
    const epoch = saveEpoch;
    const before = meeting.summary?.updatedAt ?? 0;
    failedPass = false;
    drawProgress();
    if (again) await desktop.regenerateMeetingSummary(id, again);
    else await desktop.updateMeetingSummary(id);
    if (epoch !== saveEpoch) return;
    window.clearInterval(poll);
    polls = 0;
    const interval = window.setInterval(async () => {
      polls += 1;
      try {
        const next = await desktop.getMeeting(id);
        if (poll !== interval || epoch !== saveEpoch) return;
        const done = !!next.summary && next.summary.updatedAt !== before && !next.summary.live;
        if (done || polls >= POLL_LIMIT) {
          stop();
          await reload();
        }
      } catch (error) {
        if (epoch !== saveEpoch) return;
        stop();
        if (error === "meetingsLocked" || error === "vaultKeyMissing") host.fail(error);
      }
    }, POLL_MS);
    poll = interval;
    // After a reset the model's summary shows at once, with the edits gone.
    if (afterReset) await reload();
    showStatus();
    function stop(): void {
      if (poll !== interval) return;
      window.clearInterval(poll);
      poll = 0;
      showStatus();
    }
  }

  const api = {
    /** Who writes the summaries changed: the line of a meeting without one says what its button does now. */
    summariesChanged: showStatus,
    root,
    top,
    /** Opens a meeting after the library has saved the previous one. */
    async open(id: string, tab: MeetingDocumentTab = "summary", current = () => true): Promise<void> {
      root.inert = top.inert = true;
      window.clearInterval(poll);
      poll = 0;
      setPanel(false);
      failedPass = false;
      regenForm.set(false);
      const next = await desktop.getMeeting(id);
      if (!current()) return;
      setHidden(root, false);
      root.inert = top.inert = false;
      participants?.draw(null);
      voices.close();
      viewer.close();
      saveEpoch += 1;
      pending = {};
      docDirty = false;
      activeSource = undefined;
      properties.removeAttribute("data-edit-tags");
      setHidden(returnSource, true);
      tabs.select(tab);
      if (tab === "transcript") dockTranscript();
      article.scrollTop = 0;
      show(next);
      void follow(id).catch(() => {});
    },
    /** Saves what is queued and drops the meeting from memory: the editors, the lines, and the summary. */
    async close(locked = false): Promise<boolean> {
      const closing = saveEpoch;
      if (locked) {
        window.clearTimeout(timer);
        pending = {};
        docDirty = false;
      } else if (!(await canLeave())) return false;
      if (closing !== saveEpoch) return true;
      root.inert = top.inert = true;
      if (!locked) await conceal(root);
      if (closing !== saveEpoch) return true;
      saveEpoch += 1;
      window.clearInterval(poll);
      poll = 0;
      stopLive();
      more.close();
      more.root.querySelector(".more-menu-panel")?.replaceChildren();
      folderPopover.close();
      participants?.draw(null);
      voices.close();
      voices.root.replaceChildren();
      viewer.close();
      for (const editor of editors.values()) editor.destroy();
      editors = new Map();
      for (const box of sectionBoxes.values()) box.replaceChildren();
      transcriptList.replaceChildren();
      segments = new Map();
      meeting = null;
      activeSource = undefined;
      title.value = "";
      notes.value = "";
      people.set([]);
      tags.set([]);
      tasksList.set([]);
      folderPanel.replaceChildren();
      setText(crumb, "");
      setText(dateValue, "");
      setText(folderButton.querySelector<HTMLElement>(".doc-folder-name")!, "");
      setText(copyStatus, "");
      showSuggestion();
      drawLoss();
      setHidden(root, true);
      return true;
    },
    canLeave,
    /** The id of the meeting that is open. */
    id: () => meeting?.id ?? null,
    /** Redraw only the folder. A library refresh must leave an unfinished edit alone. */
    foldersChanged: showFolder,
    /** Saves now. */
    flush,
    /** Shows the cited line in the transcript panel. */
    reveal: (line: number) => showLines([line]),
    focus: () => afterReveal(root, () => back.focus({ preventScroll: true })),
    retranslate(): void {
      retitle();
      tabs.retranslate();
      people.retranslate();
      tags.retranslate();
      tasksList.retranslate();
      if (meeting) {
        showProperties();
        showStatus();
        drawSegments();
        drawToolbar();
        drawLoss();
        drawSourceNames();
        for (const label of root.querySelectorAll<HTMLElement>("[data-source-time]")) {
          const time = label.dataset.sourceTime;
          setText(label, time ? `${t("docViewSource")} · ${time}` : t("docViewSource"));
        }
      }
      setText(transcriptEmpty, t(meeting?.summaryOnly ? "docSourceGone" : "docTranscriptEmpty"));
    },
  };
  return api;
}
