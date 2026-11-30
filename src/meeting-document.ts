import "./meeting-document.css";
import { desktop, type MeetingChange, type MeetingDocument, type MeetingFolder, type MeetingTask } from "./desktop";
import { collapse, fill, h, icon, labels, setAttribute, setText, tipped } from "./dom";
import {
  assemble, disassemble, fromSummary, sectionEditor, SECTIONS, sourcesOf, type Section, type SectionEditor,
} from "./meeting-editor";
import { clock, markedIds, speakerColor, speakerName, transcriptDrawer, turnsOf, type LiveSegment } from "./meeting-live";
import { mountVoicePopover, pictureCaption, pictureViewer, quotesOf } from "./meeting-voices";
import { mountTasks } from "./meeting-tasks";
import { askRow, mountPopover } from "./menus";
import type { Language, Message } from "./messages";
import { formatMeetingDate, formatMeetingLength } from "./time";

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
  /** "‹ Reuniones": back to the list the person came from. */
  back(): void;
  /** The properties changed, or the meeting is gone: the library reads its list again. */
  changed(): void;
  /** A meeting that no longer exists (deleted here) closes its document. */
  gone(): void;
};

const SAVE_DELAY = 1200;
const SECTION_TITLES: Record<Section, Message> = { decisions: "docDecisions", questions: "docQuestions", keyPoints: "docKeyPoints" };
/** How many cited lines a marker shows, and how long the summary is polled while it is written again. */
const QUOTE_LINES = 3;
/** A picture counts for a line that began up to this long before the picture was kept (a slide changes as it is spoken of). */
const PICTURE_LAG_MS = 5000;
const QUOTE_PICTURES = 2;
const POLL_MS = 3000;
const POLL_LIMIT = 40;

export function mountMeetingDocument(host: Host) {
  const t = host.translate;
  const { bind, track, retranslate: retitle } = labels(t);
  const editable = !host.remote;

  let meeting: MeetingDocument | null = null;
  let segments = new Map<number, LiveSegment>();
  let editors = new Map<Section, SectionEditor>();
  let tasks: MeetingTask[] = [];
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

  const back = h("button", { type: "button", class: "doc-back" }, icon("chevron-left"), bind(h("span"), "meetings"));
  back.addEventListener("click", () => {
    flush().then(() => host.back());
  });
  const transcriptToggle = h("button", { type: "button", class: "access-action outline doc-transcript-button", "aria-pressed": "false" }, icon("file-text"), bind(h("span"), "docTranscript"));
  const menuButton = h("button", { type: "button", class: "icon-button doc-menu-button", "aria-label": t("docMenu") }, icon("ellipsis"));
  const menuTip = tipped(menuButton, t("docMenu"));
  track(() => {
    menuButton.setAttribute("aria-label", t("docMenu"));
    menuTip.dataset.tip = t("docMenu");
  });
  const menu = h("div", { class: "doc-menu", role: "menu" });
  const menuBox = h("span", { class: "doc-menu-box" }, menuTip, menu);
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
  const suggestText = h("span", { class: "doc-suggest-text" });
  const suggestAccept = h("button", { type: "button", class: "access-action doc-suggest-button" }, icon("check"), bind(h("span"), "liveTitleAccept"));
  const suggestEdit = h("button", { type: "button", class: "access-action outline doc-suggest-button" }, icon("pencil"), bind(h("span"), "liveTitleEdit"));
  const suggestBox = collapse(h("div", { class: "doc-suggest", role: "status" }, icon("sparkles"), suggestText, suggestAccept, suggestEdit));
  suggestBox.root.hidden = !editable;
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
      input.hidden = true;
      add.hidden = addTip.hidden = !editable;
      if (word && !items.includes(word)) {
        items = [...items, word];
        draw();
        changed(items);
      }
    };
    add.addEventListener("click", () => {
      addTip.hidden = true;
      input.hidden = false;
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
        remove.hidden = !editable;
        return h("span", { class: "doc-token" }, h("span", { class: "doc-token-text" }, `${prefix}${word}`), remove);
      }));
      host.refreshIcons();
    }
    const root = h("span", { class: "doc-tokens-box" }, list, addTip, input);
    add.hidden = addTip.hidden = !editable;
    return { root, set(next: string[]) { items = [...next]; draw(); }, retranslate() { add.setAttribute("aria-label", t(addKey)); addTip.dataset.tip = t(addKey); input.setAttribute("aria-label", t(addKey)); } };
  }

  const people = tokens("", "docAddPerson", items => {
    if (meeting) meeting.people = items;
    queue({ people: items });
  });
  const tags = tokens("#", "docAddTag", items => {
    if (meeting) meeting.tags = items;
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

  function showFolder(): void {
    const name = meeting?.folder ? host.folders().find(folder => folder.id === meeting!.folder)?.name : undefined;
    setText(folderButton.querySelector<HTMLElement>(".doc-folder-name")!, name ?? t("docNoFolder"));
    folderPanel.replaceChildren(...folderList(meeting?.folder ?? null, folder => {
      folderPopover.close();
      moveTo(folder);
    }));
    host.refreshIcons();
  }

  const property = (glyph: string, key: Message, value: HTMLElement) =>
    h("div", { class: "doc-prop" }, h("span", { class: "doc-prop-label" }, icon(glyph), bind(h("span"), key)), value);
  const properties = h("div", { class: "doc-props" },
    property("calendar", "docDate", dateValue), property("users", "docPeople", people.root),
    property("folder", "docFolder", folderBox), property("tag", "docTags", tags.root));

  // --- The summary -------------------------------------------------------------------------------------------------

  const status = h("p", { class: "doc-status", role: "status", hidden: true });
  const statusText = h("span");
  const makeSummary = h("button", { type: "button", class: "access-action outline doc-make-summary" }, icon("sparkles"), bind(h("span"), "docMakeSummary"));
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
    changed: next => {
      tasks = next;
      if (meeting) meeting.tasks = next;
      queue({ tasks: next });
    },
  });
  const tasksSection = h("section", { class: "doc-section doc-section-tasks" }, bind(h("h2"), "docTasks"), tasksList.root);
  // Decisiones, Pendientes, Preguntas abiertas, Puntos clave, as in the mockup.
  const ordered = [sections[0], tasksSection, sections[1], sections[2]];

  const notes = h("textarea", { class: "doc-notes", rows: "3", spellcheck: "true", "aria-labelledby": "doc-notes-title" });
  notes.addEventListener("input", () => {
    grow(notes);
    queue({ notes: notes.value });
  });
  notes.addEventListener("blur", () => void flush());
  notes.readOnly = !editable;
  track(() => { notes.placeholder = t("docNotesPlaceholder"); });
  const notesSection = h("section", { class: "doc-section doc-section-notes" }, bind(h("h2", { id: "doc-notes-title" }), "docNotes"), notes);

  const article = h("article", { class: "doc" }, title, suggestBox.root, properties, status, ...ordered, notesSection);
  // The title and the notes grow with their text, and again when the width of the document changes (the transcript opens beside it).
  new ResizeObserver(() => {
    if (article.offsetParent !== null) {
      grow(title);
      grow(notes);
    }
  }).observe(article);

  // --- The transcript panel ----------------------------------------------------------------------------------------

  const transcriptList = h("div", { class: "doc-transcript-list", role: "log", "aria-live": "off" });
  const transcriptEmpty = h("p", { class: "doc-transcript-empty setting-note", hidden: true });
  const panelClose = h("button", { type: "button", class: "icon-button", "aria-label": t("close") }, icon("x"));
  track(() => panelClose.setAttribute("aria-label", t("close")));
  const panel = h("aside", { class: "doc-transcript", "aria-labelledby": "doc-transcript-title", inert: true },
    h("div", { class: "doc-transcript-head" }, bind(h("h2", { id: "doc-transcript-title" }), "docTranscript"), panelClose),
    h("div", { class: "doc-transcript-scroll" }, transcriptList, transcriptEmpty));
  const drawTranscript = transcriptDrawer(transcriptList);
  const viewer = pictureViewer({ translate: t });

  function setPanel(open: boolean): void {
    panel.toggleAttribute("data-open", open);
    panel.inert = !open;
    setAttribute(transcriptToggle, "aria-pressed", String(open));
    layout.toggleAttribute("data-panel", open);
  }
  transcriptToggle.addEventListener("click", () => setPanel(!panel.hasAttribute("data-open")));
  panelClose.addEventListener("click", () => setPanel(false));

  function drawSegments(): void {
    if (!meeting) return;
    const empty = segments.size === 0;
    transcriptEmpty.hidden = !empty;
    setText(transcriptEmpty, t(meeting.summaryOnly ? "docSourceGone" : "docTranscriptEmpty"));
    const names = new Map(Object.entries(meeting.voices.names));
    drawTranscript(turnsOf(segments.values()), {
      translate: t, names, marked: markedIds(segments.values(), meeting.marks), proposals: new Map(Object.entries(meeting.voices.proposals)),
      // A voice is named here, in the transcript, by a person at this device. A window that controls another device only reads.
      onVoice: editable ? (turn, head) => {
        const voice = turn.speaker;
        if (!voice || !meeting) return;
        voices.open(head, {
          meeting: meeting.id, voice, label: speakerName(voice, t, names), name: names.get(voice) ?? null,
          proposal: meeting.voices.proposals[voice] ?? null, quotes: quotesOf(turnsOf(segments.values()), voice),
          applied: () => void refreshVoices().catch(failed),
        });
      } : undefined,
      pictures: meeting.pictures.length === 0 ? undefined : {
        list: meeting.pictures, url: picture => desktop.meetingPictureUrl(meeting!.id, picture.id), caption: picture => pictureCaption(t, picture),
        open: picture => viewer.open(desktop.meetingPictureUrl(meeting!.id, picture.id), pictureCaption(t, picture)),
      },
    });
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
    const slot = picturesOf(found);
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
   * kept up to a few seconds after it started. At most two, each one a button that opens it large.
   */
  function picturesOf(lines: LiveSegment[]): HTMLElement | undefined {
    if (!meeting || meeting.summaryOnly) return undefined;
    const shown = new Map<number, (typeof meeting.pictures)[number]>();
    for (const line of lines) {
      const latest = meeting.pictures.filter(picture => picture.atMs <= line.startMs + PICTURE_LAG_MS).sort((a, b) => b.atMs - a.atMs)[0];
      if (latest) shown.set(latest.id, latest);
    }
    const chosen = [...shown.values()].sort((a, b) => a.atMs - b.atMs).slice(0, QUOTE_PICTURES);
    if (chosen.length === 0) return undefined;
    return h("div", { class: "doc-quote-pictures" }, ...chosen.map(picture => {
      const url = desktop.meetingPictureUrl(meeting!.id, picture.id);
      const image = h("img", { src: url, alt: t("pictureAlt"), decoding: "async", loading: "lazy" });
      const button = h("button", { type: "button", class: "doc-quote-picture", "aria-label": t("pictureOpen") }, image, h("span", {}, pictureCaption(t, picture)));
      button.addEventListener("click", () => viewer.open(url, pictureCaption(t, picture), button));
      return button;
    }));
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

  const layout = h("div", { class: "doc-layout" }, article, panel, quote);
  const voices = mountVoicePopover({ translate: t, refreshIcons: host.refreshIcons, fail: host.fail }, layout);
  const root = h("div", { class: "doc-view", hidden: true }, top, layout);

  // --- The menu ----------------------------------------------------------------------------------------------------

  const menuPopover = mountPopover(menuButton, menu, { onClose: () => { rows.forEach(row => row.reset()); showMenu(); } });
  const failed = (error: unknown) => host.fail(error);
  const rows: { reset(): void }[] = [];

  /** Shows the menu: the actions, or the folders for "Mover a carpeta". */
  function showMenu(view: "actions" | "move" = "actions"): void {
    rows.length = 0;
    if (!meeting) return;
    const id = meeting.id;
    if (view === "move") {
      const backRow = h("button", { type: "button", class: "menu-item menu-back" }, icon("chevron-left"), h("span", {}, t("docMove")));
      backRow.addEventListener("click", () => showMenu());
      menu.replaceChildren(backRow, h("hr", { class: "menu-rule" }), ...folderList(meeting.folder, folder => {
        menuPopover.close();
        moveTo(folder);
      }));
      host.refreshIcons();
      return;
    }
    const copy = h("button", { type: "button", class: "menu-item" }, icon("copy"), h("span", {}, t("docCopy")));
    copy.addEventListener("click", async () => {
      try {
        await flush();
        await desktop.copyMeeting(id, host.language());
        setText(copy.querySelector("span")!, t("docCopied"));
        copy.querySelector("svg, i")?.setAttribute("data-lucide", "check");
        host.refreshIcons();
        window.setTimeout(menuPopover.close, 700);
      } catch (error) {
        failed(error);
      }
    });
    const move = h("button", { type: "button", class: "menu-item" }, icon("folder-input"), h("span", {}, t("docMove")), icon("chevron-right"));
    move.addEventListener("click", () => showMenu("move"));
    const ask = (glyph: string, label: Message, question: Message, run: () => Promise<void>, danger = false, needsAsk?: () => boolean) => {
      const row = askRow({ glyph, label: t(label), question: t(question), yes: t("docYes"), no: t("docNo"), danger, needsAsk, run, fail: failed });
      rows.push(row);
      return row.root;
    };
    const exporting = ask("upload", "docExport", "docExportAsk", async () => {
      await flush();
      await desktop.exportMeeting(id, host.language());
      menuPopover.close();
    });
    const redo = ask("refresh-cw", "docRedo", "docRedoAsk", async () => {
      menuPopover.close();
      await flush();
      await desktop.updateMeeting(id, { resetSummary: true });
      await summarize(true);
    }, false, () => !!meeting?.edited);
    const keep = ask("scissors", "docKeepSummary", "docKeepAsk", async () => {
      menuPopover.close();
      await flush();
      await desktop.keepOnlyMeetingSummary(id);
      await reload();
      host.changed();
    }, true);
    const remove = ask("trash-2", "docDelete", "docDeleteAsk", async () => {
      menuPopover.close();
      pending = {};
      docDirty = false;
      await desktop.deleteMeeting(id);
      host.gone();
    }, true);
    menu.replaceChildren(copy, exporting, move, ...(meeting.summaryOnly ? [] : [redo]), h("hr", { class: "menu-rule" }), ...(meeting.summaryOnly ? [] : [keep]), remove);
    host.refreshIcons();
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
      }));
    }
    host.refreshIcons();
  }

  function showStatus(): void {
    if (!meeting) return;
    const writing = poll !== 0;
    const none = !meeting.summary && !meeting.summaryDoc && !meeting.summaryOnly;
    status.hidden = !(writing || none);
    setText(statusText, t(writing ? "docSummaryWorking" : "docNoSummary"));
    makeSummary.hidden = writing || !editable || meeting.segments.length === 0;
  }

  /** Shows what the vault holds of a meeting, with new editors for the summary. */
  function show(next: MeetingDocument): void {
    meeting = next;
    segments = new Map(next.segments.map(line => [line.id, line]));
    tasks = next.tasks;
    if (title !== document.activeElement) {
      title.value = next.title;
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
    showMenu();
    transcriptToggle.hidden = false;
    host.refreshIcons();
  }

  async function reload(): Promise<void> {
    if (!meeting) return;
    show(await desktop.getMeeting(meeting.id));
  }

  /** Asks for the summary and watches for it: the meeting is read again every few seconds until the summary changes. */
  async function summarize(afterReset = false): Promise<void> {
    if (!meeting) return;
    const id = meeting.id;
    const before = meeting.summary?.updatedAt ?? 0;
    await desktop.updateMeetingSummary(id);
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
    // "Rehacer" shows the model's summary again at once, with the edits gone.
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
      const next = await desktop.getMeeting(id);
      root.hidden = false;
      pending = {};
      docDirty = false;
      show(next);
    },
    /** Saves what is queued and drops the meeting from memory: the editors, the lines, and the summary. */
    async close(): Promise<void> {
      await flush();
      window.clearInterval(poll);
      poll = 0;
      closeQuote();
      menuPopover.close();
      folderPopover.close();
      for (const editor of editors.values()) editor.destroy();
      editors = new Map();
      for (const box of sectionBoxes.values()) box.replaceChildren();
      transcriptList.replaceChildren();
      segments = new Map();
      meeting = null;
      root.hidden = true;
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
        showMenu();
        showStatus();
        drawSegments();
      }
      setText(transcriptEmpty, t(meeting?.summaryOnly ? "docSourceGone" : "docTranscriptEmpty"));
    },
  };
  return api;
}
