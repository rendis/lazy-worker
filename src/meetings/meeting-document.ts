import "./meeting-document.css";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { desktop, type MeetingChange, type MeetingCopy, type MeetingDocument, type MeetingItem, type MeetingFolder, type MeetingPicture, type MeetingProfile, type MeetingsSettings, type MeetingTrial } from "../bridge/desktop";
import type { ContributionKind } from "../bridge/meeting-types";
import { collapse, disclosure, fill, h, icon, labels, setAttribute, setText, tipped } from "../ui/dom";
import { actionButton, copyButton, hoverCard, iconButton, notice, suggestionBar, tip } from "../ui/ui";
import type { EditorHooks } from "./meeting-editor";
import { fromSummary, saysTheSame, showsAsks } from "./summary-blocks";
import { assemble, disassemble, SECTIONS, type Layout, type RowKind, type Titles } from "./summary-doc";
import { mountSummaryPage, type SummaryPage } from "./summary-page";
import { createPeople } from "./speaker-chips";
import { voiceOfToken } from "./speaker-tokens";
import { mountDocumentOrganize } from "./meeting-organize";
import { failureKey } from "./summary-words";
import { openRunFor, type RunRedo } from "./meetings-engine";
import { createBridge } from "./meeting-bridge";
import { clock, LiveModel, markedIds, meetingTitle, formatSwitch, picturesWords, speakerName, transcriptDrawer, turnsOf, type LiveRecording, type LiveSegment, type SummaryEvent, type SummaryStage, type Turn } from "./meeting-live";
import { gapsOf } from "./meeting-losses";
import { meetingParticipants, participantsOf } from "./meeting-participants";
import { meetingParts } from "./meeting-parts";
import { mountVoicePopover, pictureCaption, pictureViewer, quotesOf } from "./meeting-voices";
import { moreMenu, mountPopover, type MenuChoice } from "../ui/menus";
import { modelName } from "../ui/model-picker";
import { engineLabel } from "./meeting-plans";
import { later, stepOfStage } from "./summary-steps";
import { mountSteps } from "./summary-steps-view";
import type { Language, Message } from "../i18n/messages";
import { formatMeetingDate, formatMeetingLength } from "../ui/time";
import { fadeThrough, hideNow, setHidden, swap } from "../ui/motion";
import { tabset } from "../ui/tabs";
import { afterReveal, conceal } from "./meeting-navigation";
import { isMeetingFavorite, onMeetingFavoritesChanged, toggleMeetingFavorite } from "../bridge/meeting-favorites";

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
  /** The settings of Meetings. */
  settings(): MeetingsSettings;
  /** The names that other meetings already use as owners of tasks (the directory of people, with the saved voices). */
  owners(): string[];
  /** "‹ Reuniones": back to the list the person came from. */
  back(): void;
  backLabel(): Message;
  /** The properties changed, or the meeting is gone: the library reads its list again. */
  changed(): void;
  /** A meeting that no longer exists (deleted here) closes its document. */
  gone(): void;
  /** Opens the window of types and tags. */
  manage(from: HTMLElement): void;
  /** The recording that runs now, from the state that the view reads: a document of that meeting shows its live text. */
  recording(): LiveRecording | null;
  /** Opens another meeting: the one that a cut made. */
  openOther(id: string): void;
  /** The meetings that this one can be joined with. */
  library(): MeetingItem[];
  /** Who writes the summaries: whether the person chose it, and the place where they do. */
  summaries?: { chosen(): boolean; choose(from: HTMLElement): void };
};

const SAVE_DELAY = 1200;
const KIND_GLYPH = { decision: "circle-check", question: "circle-help", blocker: "triangle-alert" } as const;
const KIND_WORDS = { decision: "kindDecision", question: "kindQuestion", blocker: "kindBlocker" } as const satisfies Record<string, Message>;
const SECTION_TITLES: Record<(typeof SECTIONS)[number], Message> = { decisions: "docAgreements", questions: "docOpenItems", keyPoints: "docKeyPoints" };
/** The rows of the summary: the box of the meeting and what it says of a person. */
const ROW_WORDS: Record<RowKind, Message> = {
  team: "docRowTeam", decisions: "docAgreements", blockers: "docRowBlockers", questions: "docOpenItems",
  done: "docReportDone", next: "docReportNext", blocker: "kindBlocker", waiting: "docReportWaiting", asks: "docReportAsks",
};
/** How a person replied to a point, after their name ("recomienda:"). */
const CONTRIB_WORDS: Record<ContributionKind, Message> = {
  recommends: "docContribRecommends", helps: "docContribHelps", proposes: "docContribProposes", objects: "docContribObjects", informs: "docContribInforms",
};
/** What an item of the box is, as its mark says it. */
const BOX_KIND: Partial<Record<RowKind, keyof typeof KIND_GLYPH>> = { decisions: "decision", blockers: "blocker", questions: "question" };
/** How many cited lines a source circle shows, and how long the summary is polled while it is written again. */
const QUOTE_LINES = 3;
/** The transcript panel: its width is the person's own choice at this viewer, kept in the browser's storage. */
const PANEL_STORE = "lazy-worker-meetings-transcript-width";
const PANEL_DEFAULT = 400;
const PANEL_MIN = 280;
const PANEL_MAX = 900;
/** The document keeps at least this much of the width beside the transcript, and the divider takes its own. */
const DOC_MIN = 360;
const DIVIDER = 10;
const PANEL_STEP = 24;

const POLL_MS = 3000;
const POLL_LIMIT = 40;

export function mountMeetingDocument(host: Host) {
  const t = host.translate;
  const { bind, track, retranslate: retitle } = labels(t);
  const editable = !host.remote;

  let meeting: MeetingDocument | null = null;
  let segments = new Map<number, LiveSegment>();
  /** While the opened meeting is the one that records: its live text, the toggle "Ver original", and what listens to it. */
  let live: { model: LiveModel; original: ReturnType<typeof formatSwitch>; stop: () => void } | null = null;
  let liveToken = 0;
  const bridge = createBridge({ recording: async () => host.recording() });
  /** The layout of the summary document that is open: 2 after the redesign, 1 for the three sections of before. */
  let summaryLayout: Layout = 2;
  /** The summary on screen was made with what people ask for (`showsAsks`): a change of type may show it again. */
  let summaryAsks = false;
  let pending: MeetingChange = {};
  let docDirty = false;
  let timer = 0;
  let chain: Promise<void> = Promise.resolve();
  let saveEpoch = 0;
  let poll = 0;
  /** A pass is being asked for (the reset and the request before `poll` starts): the summary is locked as while it writes. */
  let starting = false;
  let activeSource: { button: HTMLElement; scrollTop: number } | undefined;
  let polls = 0;

  // --- Saving ------------------------------------------------------------------------------------------------------

  /** The summary as the one document of the vault, from the editors as they are now. */
  function currentDoc(): string {
    return assemble(summaryLayout, sheet.blocks(), titles(), voice => chips.name(voice));
  }

  /** The headings of the summary, in the language of the moment. */
  function titles(): Titles {
    return {
      overview: t("docOverview"), topic: t("docTopic"), absent: t("docAbsent"), byPerson: t("docByPerson"),
      rows: Object.fromEntries(Object.entries(ROW_WORDS).map(([row, key]) => [row, t(key)])),
      sections: { decisions: t(SECTION_TITLES.decisions), questions: t(SECTION_TITLES.questions), keyPoints: t(SECTION_TITLES.keyPoints) },
    };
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

  // --- The way back and the tools ------------------------------------------------------------------------------------------------

  const backText = h("span");
  // The way back is a button over the title, in the page: a window's bar is for moving the window.
  const back = actionButton({ icon: "arrow-left", label: [backText], class: "doc-back", onClick: () => host.back() });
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
  async function copyDocument(part: MeetingCopy = "summary"): Promise<void> {
    if (!meeting) return;
    const id = meeting.id;
    if (!await canLeave()) return;
    await desktop.copyMeeting(id, host.language(), part);
    setText(copyStatus, t("docCopied"));
  }
  // What the open tab shows, copied whole: the summary or the transcript. Beside the document, the transcript has its own.
  const copyPart = (): MeetingCopy => (tabs.selected() === "transcript" ? "transcript" : "summary");
  const copyWords = (part: MeetingCopy) => t(part === "transcript" ? "docCopyTranscript" : "docCopy");
  const copyTab = copyButton({ label: t("docCopy"), copy: () => copyDocument(copyPart()), copied: () => t("docCopied"), class: "doc-copy", onError: host.fail });
  const copyBeside = copyButton({ label: t("docCopyTranscript"), copy: () => copyDocument("transcript"), copied: () => t("docCopied"), class: "doc-copy-transcript", onError: host.fail });
  favoriteControl.button.addEventListener("click", () => {
    if (meeting) void toggleMeetingFavorite(meeting.id).catch(host.fail);
  });
  onMeetingFavoritesChanged(() => drawToolbar());
  // The document's own actions sit in the one More menu of the app; `choices` is read each time it opens.
  const failed = (error: unknown) => host.fail(error);
  // "Separar en dos" and "Unir con otra": a recording that took two calls as one, or one call as two.
  const parts = meetingParts({
    translate: t, language: host.language, refreshIcons: host.refreshIcons, fail: host.fail, library: host.library,
    leave: canLeave,
    changed: async () => {
      await reload();
      host.changed();
    },
    open: host.openOther,
  });
  const more = moreMenu({ label: t("docMenu"), fail: failed, choices: () => menuChoices(), refreshIcons: () => host.refreshIcons() });
  track(() => more.setLabel(t("docMenu")));
  const menuBox = more.root;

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
  /** `fixed` is a first token that cannot be removed (the owner among the people), left out when the list names it already. */
  function tokens(prefix: string, addKey: Message, changed: (items: string[]) => void, fixed?: () => string | undefined, pending?: (word: string) => boolean) {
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
      const first = fixed?.();
      const lead = first && !items.some(word => word.toLocaleLowerCase() === first.toLocaleLowerCase()) ? [first] : [];
      // The owner among the people has the avatar the summary draws for "you" ("Tú"), not an initial of their own.
      list.replaceChildren(...lead.map(word => h("span", { class: "doc-token", title: word },
        chips.avatar("you"),
        h("span", { class: "doc-token-text" }, word))), ...items.map((word, at) => {
        const index = at + lead.length;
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
        // A name that still waits for a yes shows as the chips do: dashed, with a "?", and says so in its title.
        const waiting = pending?.(word) === true;
        const token = h("span", { class: "doc-token", title: waiting ? `${word} · ${t("voicePending")}` : word, "data-state": waiting ? "suggested" : undefined },
          initial, h("span", { class: "doc-token-text" }, `${prefix}${word}`), waiting && h("span", { class: "doc-token-mark", "aria-hidden": "true" }, "?"), tipped(remove, `${t("docRemoveToken")}: ${word}`));
        return token;
      }));
      host.refreshIcons();
    }
    const root = h("span", { class: "doc-tokens-box" }, list, addTip, input);
    for (const node of [add, addTip]) setHidden(node, !editable);
    return { root, redraw: draw, set(next: string[]) { input.value = ""; items = [...next]; draw(); }, retranslate() { add.setAttribute("aria-label", t(addKey)); addTip.dataset.tip = t(addKey); input.setAttribute("aria-label", t(addKey)); } };
  }

  // The person who recorded is among the people when their voice is in the transcript, as the counter counts them.
  const people = tokens("", "docAddPerson", items => {
    if (meeting) meeting.people = items;
    showMeta();
    queue({ people: items });
  }, () => meeting?.segments.some(line => line.speaker === "you") ? host.settings().ownerName?.trim() || t("docOwnerSelf") : undefined, word => pendingName(word));
  const tags = tokens("#", "docAddTag", items => {
    if (meeting) meeting.tags = items;
    queue({ tags: items });
  });
  const folderButton = h("button", { type: "button", class: "doc-folder-button" }, h("span", { class: "doc-folder-name" }), icon("chevron-down"));
  const folderPanel = h("div", { class: "doc-folder-panel", role: "menu" });
  const folderBox = h("span", { class: "doc-folder-box" }, folderButton, folderPanel);
  const folderPopover = mountPopover(folderButton, folderPanel);
  folderButton.disabled = !editable;

  /** The folders as a list in a menu, with the inbox first. */
  function folderList(current: string | null, pick: (folder: string | null) => void): HTMLElement[] {
    const known = host.folders();
    const rows: HTMLElement[] = [];
    const add = (id: string | null, name: string, depth: number) => {
      const row = h("button", { type: "button", class: "menu-item", role: "menuitemradio", "aria-checked": String(id === current), style: `--depth: ${depth}` },
        icon(id === null ? "inbox" : "folder"), h("span", { class: "menu-name" }, name), id === current ? icon("check") : false);
      row.addEventListener("click", () => pick(id));
      rows.push(row);
    };
    add(null, t("libInbox"), 0);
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

  /** Everybody of the meeting, as every place of the document counts them: who was heard, and who the person added by hand. */
  function present(): string[] {
    if (!meeting) return [];
    const now = live?.model;
    const turns = now ? now.settledTurns : turnsOf(segments.values(), meeting.pauses);
    return participantsOf(turns, now ? now.voiceState : meeting.voices, meeting.people, host.settings().ownerName);
  }

  /** The short line that stands for the folded details: where the meeting is filed and how many people it has. */
  function showMeta(): void {
    const folder = meeting?.folder ? host.folders().find(item => item.id === meeting!.folder)?.name : undefined;
    const count = meeting ? present().length : 0;
    setText(metaNote, [folder ?? (meeting ? t("libInbox") : undefined), count > 0 ? fill(t(count === 1 ? "docMetaPeopleOne" : "docMetaPeople"), { count: String(count) }) : ""].filter(Boolean).join(" · "));
  }

  function showFolder(): void {
    showMeta();
    const name = meeting?.folder ? host.folders().find(folder => folder.id === meeting!.folder)?.name : undefined;
    setText(folderButton.querySelector<HTMLElement>(".doc-folder-name")!, name ?? (meeting?.folder ? "…" : t("libInbox")));
    folderPanel.replaceChildren(...folderList(meeting?.folder ?? null, folder => {
      folderPopover.close();
      moveTo(folder);
    }));
    host.refreshIcons();
  }

  // The type, the tags that wait for a yes, and the card of what the app did with the meeting once it ended.
  const organize = mountDocumentOrganize({
    translate: t, language: host.language, refreshIcons: host.refreshIcons, fail: host.fail, editable, folders: host.folders, meeting: () => meeting,
    setKind: key => {
      if (!meeting) return;
      meeting.kind = key;
      if (meeting.suggested?.kind) meeting.suggested = { ...meeting.suggested, kind: null };
      organize.show();
      relayout();
      queue({ kind: key });
      void flush();
    },
    addTag: tag => {
      if (!meeting || meeting.tags.includes(tag)) return;
      meeting.tags = [...meeting.tags, tag];
      tags.set(meeting.tags);
      if (meeting.suggested) meeting.suggested = { ...meeting.suggested, tags: meeting.suggested.tags.filter(other => other !== tag) };
      organize.show();
      queue({ tags: meeting.tags });
      void flush();
    },
    reload: async () => {
      await reload();
      host.changed();
    },
    manage: host.manage,
  });

  const property = (glyph: string, key: Message, value: HTMLElement, compact = false) =>
    h("div", { class: "doc-prop", "data-property": key, "data-compact": compact ? "" : undefined },
      h("span", { class: "doc-prop-label" }, icon(glyph), bind(h("span", { class: compact ? "visually-hidden" : undefined }), key)), value);
  // The people of the meeting open the same panel as the button beside the tabs.
  const openPeople = iconButton({ icon: "users", label: t("docParticipants"), class: "doc-people-open", onClick: () => participants?.root.click() });
  track(() => openPeople.setLabel(t("docParticipants")));
  hideNow(openPeople.root, true);
  // Privacy is one lock beside the date, and the tasks one press away: the summary starts right under three short lines.
  const privacy = tip({ textKey: "docPrivateValue", class: "doc-privacy", attributes: { tabindex: "0", role: "img" } }, icon("lock-keyhole"), bind(h("span", { class: "visually-hidden" }), "docPrivateValue"));
  // The page opens on one short line (date, length, where it is filed, how many people), with "Details" in place of the rest:
  // the people, the folder, the type, the tags and the usage. The tasks are a card of their own at the top of the summary.
  const metaNote = h("span", { class: "doc-meta-note" });
  const usageSlot = h("div", { class: "doc-usage-slot" });
  const details = disclosure({ label: [bind(h("span"), "docDetails")], look: "link", class: "doc-details-trigger" },
    h("div", { class: "doc-details" },
      property("users-round", "docParticipants", h("span", { class: "doc-prop-value doc-people" }, people.root, openPeople.root), true),
      h("div", { class: "doc-prop-line doc-prop-organize" },
        property("folder", "docFolder", folderBox, true), property("shapes", "docKind", organize.kindRow, true),
        property("tag", "docTags", h("span", { class: "doc-prop-value doc-tags-row" }, tags.root, organize.pendingTags), true)),
      usageSlot));
  const properties = h("div", { class: "doc-props", role: "group", "aria-label": t("docProperties") },
    h("div", { class: "doc-prop-line doc-meta-line" },
      property("calendar-days", "docDate", h("span", { class: "doc-prop-value" }, dateValue, privacy), true), metaNote, details.trigger),
    details.root);
  track(() => properties.setAttribute("aria-label", t("docProperties")));

  // What the calls of this meeting used: one closed line among the properties, and a row for each job, engine and model.
  const usageList = h("div", { class: "doc-usage-list" });
  const usage = disclosure({ label: [bind(h("span"), "docUsage")], look: "link", class: "doc-usage-trigger" }, usageList);
  const usageBox = collapse(h("div", { class: "doc-usage" }, usage.trigger, usage.root));
  usageSlot.append(usageBox.root);
  // Every figure groups its thousands, so 6.900 and 21.400 read alike.
  const count = (value: number) => value.toLocaleString(host.language(), { useGrouping: true });
  function showUsage(): void {
    const lines = meeting?.usage ?? [];
    usageBox.set(lines.length > 0);
    if (lines.length === 0) return;
    const jobs = { format: "docUsageFormat", summary: "docUsageSummary", classify: "docUsageClassify", slides: "docUsageSlides" } as const;
    usageList.replaceChildren(...lines.map(line => {
      const engine = engineLabel(line.engine, t);
      const bound = line.measured < line.calls;
      const parts = [
        (line.calls === 1 ? t("docUsageCallsOne") : fill(t("docUsageCalls"), { calls: String(line.calls) }))
          + (line.failed > 0 ? ` (${line.failed === 1 ? t("docUsageFailedOne") : fill(t("docUsageFailed"), { failed: String(line.failed) })})` : ""),
        (bound ? "≥ " : "") + fill(t("docUsageTokens"), { input: count(line.input), output: count(line.output) }) + (line.cached > 0 ? ` · ${fill(t("docUsageCached"), { cached: count(line.cached) })}` : ""),
        ...(line.credits === undefined ? [] : [fill(t("docUsageCredits"), { credits: (bound ? "≥ " : "") + line.credits.toLocaleString(host.language(), { maximumFractionDigits: 2 }) })]),
      ];
      const row = h("div", { class: "doc-usage-row" },
        h("span", { class: "doc-usage-job" }, t(jobs[line.job])),
        h("span", { class: "doc-usage-model" }, line.model ? `${engine} · ${modelName(line.model)}` : engine),
        h("span", { class: "doc-usage-figures" }, parts.join(" · ")));
      if (bound) row.title = t("docUsageLower");
      return row;
    }));
  }
  track(showUsage);

  // --- The summary -------------------------------------------------------------------------------------------------

  // The people of the meeting wherever the summary names them are chips with the name that the voice has now. A press names the
  // voice, in the same popover as the transcript.
  const chips = createPeople({ translate: t, open: editable ? (voice, from) => nameVoice(voice, from) : undefined });

  // Regenerate and Process again open one window: the model and effort for this run only (the saved ones first), what is done
  // again, the warning of an edited summary, and what it sends. Nothing of the settings changes.
  const regenButton = iconButton({ icon: "refresh-cw", label: t("docRegenerate"), class: "doc-regenerate", onClick: () => askRun(regenButton.button, false) });
  const regenSplit = regenButton.root;
  // Its tip says what it redoes and what it keeps, so nobody has to guess the difference with "Process again".
  track(() => {
    regenButton.setLabel(t("docRegenerate"));
    regenButton.root.dataset.tip = `${t("docRegenerate")}. ${t("docRegenerateLead")}`;
  });

  // The progress of the pass, from the stages that the work says (`meeting-summary` events), in the bar of the live view. The
  // summary under it dims and shimmers while it is written again, and the new one opens in when it arrives.
  // The steps that the engine says (`summary-steps.ts`): no engine streams its tokens, so the bar shimmers between them.
  const steps = mountSteps(t);
  track(() => steps.retranslate());
  const progress = collapse(h("div", { class: "live-progress doc-progress" }, steps.root));
  /** Whether the pass that runs classifies after its summary (Procesar de nuevo), and whether it is classifying now. */
  let passClassifies = false;
  let classifying = false;
  /** "Listo" stays a moment before the steps close. */
  let lingerUntil = 0;
  function drawProgress(stage?: SummaryStage): void {
    if (!stage) {
      steps.classify(passClassifies);
      steps.set("sent");
      return;
    }
    steps.set(later(steps.step, stepOfStage(stage.stage)), stage);
  }
  function finishSteps(): void {
    classifying = false;
    passClassifies = false;
    steps.set("done");
    lingerUntil = Date.now() + 1400;
    window.setTimeout(showStatus, 1450);
    showStatus();
  }
  /** The summary of the pass is in: the classification follows when the pass asked for it, else it is over. */
  function summaryIn(): void {
    if (!passClassifies) return finishSteps();
    if (steps.step === "done") return;
    classifying = true;
    steps.set("classifying");
    showStatus();
    // The sample device has no events: it plays the classification.
    if (!isTauri()) window.setTimeout(finishSteps, 2200);
  }
  let failedPass = false;
  /** Why the last pass failed, as the code of the engine (it has words in `failureKey`). */
  let failedCode: string | null = null;

  const status = h("p", { class: "doc-status", role: "status", hidden: true });
  const statusText = h("span");
  const makeWords = h("span");
  const makeSummary = actionButton({ icon: "sparkles", label: makeWords, class: "doc-make-summary" });
  const retrySummary = actionButton({ icon: "rotate-ccw", label: bind(h("span"), "meetingsPlanRetry"), class: "doc-retry-summary" });
  const otherModel = actionButton({ icon: "sliders-horizontal", label: bind(h("span"), "docRegenOther"), class: "doc-other-model" });
  status.append(icon("info"), statusText, makeSummary, retrySummary, otherModel);
  /** Nobody writes the summaries yet: the line says so, and its button leads to the place where that is chosen. */
  const unchosen = () => host.summaries !== undefined && !host.summaries.chosen();
  makeSummary.addEventListener("click", () => {
    if (unchosen()) host.summaries!.choose(makeSummary);
    else summarize().catch((error: unknown) => failed(error));
  });
  retrySummary.addEventListener("click", () => regenerate().catch((error: unknown) => failed(error)));
  otherModel.addEventListener("click", () => askRun(otherModel, false));

  // The summary in its five parts, with the tasks in the card of their owner (`summary-page.ts`). A window of another device
  // reads it, and the comparison of a trial draws two that nobody edits.
  const makePage = (canEdit: boolean): SummaryPage => mountSummaryPage({
    translate: t, refreshIcons: host.refreshIcons, editable: canEdit, people: chips, titles, hooks: editorHooks(canEdit),
    source: (ids, unsourced) => source(ids, unsourced),
    edited: () => {
      docDirty = true;
      queue({});
    },
    tasksChanged: next => {
      if (meeting) meeting.tasks = next;
      queue({ tasks: next });
    },
    participants: voiceIds,
    directory: async () => {
      const saved = await desktop.listMeetingVoices().catch(() => []);
      const names = new Map<string, string>();
      for (const name of [...saved.map(voice => voice.name), ...host.owners()]) if (name.trim()) names.set(name.trim().toLowerCase(), name.trim());
      return [...names.values()].sort((a, b) => a.localeCompare(b));
    },
    // The person at the device is stored by the name they gave in "Tu voz", else "Tú" / "You", as the chip and the exports say it.
    stored: voice => voice === "you" ? host.settings().ownerName?.trim() || t("docOwnerSelf") : chips.name(voice),
  });
  const sheet = makePage(editable);
  // "Guardarlo como prueba": the trial summary beside the one the meeting keeps, until "Usar este" or "Descartar".
  let trial: MeetingTrial | null = null;
  let trialPoll = 0;
  const trialNote = h("p", { class: "setting-note doc-trial-note", role: "status" });
  const trialDrop = actionButton({ tone: "secondary", icon: "x", label: bind(h("span"), "docTrialDrop"), onClick: () => void dropTrial().catch(failed) });
  const trialUse = actionButton({ tone: "primary", icon: "check", label: bind(h("span"), "docTrialUse"), onClick: () => void useTrial().catch(failed) });
  const trialCurrent = makePage(false);
  const trialNew = makePage(false);
  const trialNewHead = h("h3", { class: "section-label doc-trial-head" });
  const trialGrid = h("div", { class: "doc-trial-grid" },
    h("div", { class: "doc-trial-column" }, bind(h("h3", { class: "section-label doc-trial-head" }), "docTrialCurrent"), trialCurrent.root),
    h("div", { class: "doc-trial-column", "data-trial": "" }, trialNewHead, trialNew.root));
  const trialSection = h("section", { class: "doc-section doc-trial", hidden: true }, h("div", { class: "doc-trial-bar" }, trialNote, trialDrop, trialUse), trialGrid);
  const ordered = [progress.root, status, trialSection, sheet.root];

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
  /** Animated inline slot for tab-bar tools so showing/hiding glides smoothly and never clips open tips. */
  function tabSlot(child: HTMLElement): { root: HTMLElement; set(open: boolean): void } {
    const root = h("span", { class: "doc-tab-slot", inert: true }, h("span", {}, child));
    return {
      root,
      set(open: boolean) {
        root.toggleAttribute("data-open", open);
        root.inert = !open;
      },
    };
  }
  const regenSlot = tabSlot(regenSplit);
  const copySlot = tabSlot(copyTab.root);
  const splitSlot = tabSlot(splitTip);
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
      splitSlot.set(id !== "transcript");
      showRegenerate();
      if (id === "transcript") dockTranscript();
      else if (!layout.hasAttribute("data-panel")) panel.inert = true;
    },
  });
  // Regenerate sits beside the tabs of the summary: a button of the page, and not a choice of the menu.
  const tabEnd = h("div", { class: "doc-tab-end" }, copySlot.root, regenSlot.root, splitSlot.root);
  const tabBar = h("div", { class: "doc-tab-bar" }, tabs.bar, tabEnd);
  const titleLine = h("div", { class: "doc-title-line" }, title,
    editable && h("div", { class: "doc-title-tools" }, favoriteControl.root, menuBox, copyStatus));
  const page = h("div", { class: "doc-page" }, back, titleLine, parts.note.root, suggestBox.root, organize.card, properties, lossPanel, tabBar, tabs.panels);
  const article = h("article", { class: "doc" }, page);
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
  // How many pictures of shared screens there are, or why there are none.
  const picturesOpen = actionButton({
    icon: "images", label: "", class: "doc-pictures-open",
    onClick: () => {
      const first = meeting && [...(live?.model.pictures ?? meeting.pictures)].sort((a, b) => a.atMs - b.atMs)[0];
      if (first) openPicture(first, picturesOpen);
    },
  });
  const picturesWhy = h("span", {});
  const picturesNote = h("p", { class: "doc-pictures-why" }, icon("image-off"), picturesWhy);
  const picturesLine = collapse(h("div", { class: "doc-pictures" }, picturesOpen, picturesNote));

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
    h("div", { class: "doc-transcript-head" }, bind(h("h2", { id: "doc-transcript-title" }), "docTranscript"), h("span", { class: "doc-transcript-tools" }, copyBeside.root, expandTip, closeTip)),
    h("div", { class: "doc-transcript-scroll" }, parts.guide.root, returnSource, picturesLine.root, transcriptList, transcriptEmpty));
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
    const why = now?.screen.state === "following" ? now.screen.why : meeting.noPictures;
    const about = meeting.summaryOnly ? "" : picturesWords(pictures.length, why, t);
    if (about !== "") {
      setText(pictures.length > 0 ? picturesOpen.querySelector<HTMLElement>("span")! : picturesWhy, about);
      setHidden(picturesOpen, pictures.length === 0);
      setHidden(picturesNote, pictures.length > 0);
    }
    picturesLine.set(about !== "");
    const turns = now ? now.turns : turnsOf(lines.values(), meeting.pauses);
    const id = meeting.id;
    const applied = (next: MeetingDocument["voices"]) => {
      if (meeting?.id !== id) return;
      now?.voicesEvent({ kind: "voices", meeting: id, voices: next });
      void refreshVoices().catch(failed);
    };
    showParticipants(meeting.summaryOnly ? null : {
      meeting: id, turns: now ? now.settledTurns : turns, voices: now ? now.voiceState : meeting.voices, people: meeting.people, owner: host.settings().ownerName, applied,
    });
    showMeta();
    drawTranscript(turns, {
      translate: t, names, proposals, pending: new Set(now ? now.voiceState.known : meeting.voices.known),
      marked: markedIds(lines.values(), now ? now.marks : meeting.marks, now ? now.marked : new Set(meeting.marked)),
      onMark: editable && !meeting.summaryOnly ? markLine : undefined,
      pauses: now ? now.recording?.pauses : meeting.pauses,
      // A voice is named here, in the transcript, by a person at this device. A window that controls another device only reads.
      onVoice: editable ? (turn, head) => nameVoice(turn.speaker, head) : undefined,
      // A name that waits for a yes shows ✓ and ✕ at the first line of its voice, so it is confirmed where it is read.
      onAnswer: editable && !meeting.summaryOnly ? (turn, name, yes) => answerName(turn, name, yes) : undefined,
      answerAt: turn => turns.find(other => other.speaker === turn.speaker)?.key === turn.key,
      pictures: pictures.length === 0 ? undefined : {
        list: pictures, url: picture => desktop.meetingPictureUrl(meeting!.id, picture.id), caption: picture => pictureCaption(t, picture),
        open: picture => openPicture(picture),
      },
    });
    drawGaps(turns);
    parts.draw(transcriptList, id, turns);
    drawPeople();
  }

  /**
   * Yes or no to the name that waits for a voice, from the first line of that voice in the transcript: the same answer as
   * the popover's. A name that another voice already has would join the two, which only the popover asks about, so it opens.
   */
  function answerName(turn: Turn, name: string, yes: boolean): void {
    if (!meeting || turn.speaker === null) return;
    const voice = turn.speaker;
    const head = transcriptList.querySelector<HTMLElement>(`[data-turn="${turn.key}"] .turn-head`);
    const names = live?.model ? live.model.names : new Map(Object.entries(meeting.voices.names));
    if (yes && [...names].some(([other, taken]) => other !== voice && taken.trim().toLowerCase() === name.trim().toLowerCase())) {
      if (head) nameVoice(voice, head);
      return;
    }
    const id = meeting.id;
    const request = yes ? desktop.nameMeetingSpeaker(id, voice, name) : desktop.rejectMeetingName(id, voice);
    void request.then(next => {
      if (meeting?.id !== id) return;
      live?.model.voicesEvent({ kind: "voices", meeting: id, voices: next });
      return refreshVoices();
    }).catch(failed);
  }

  /** The chips of the summary say the names that the voices have now, in the document and in the cards of the sources. */
  function drawPeople(): void {
    if (!meeting) return;
    const now = live?.model;
    chips.update(now ? now.peopleData : {
      names: new Map(Object.entries(meeting.voices.names)), proposals: new Map(Object.entries(meeting.voices.proposals)), merged: meeting.voices.merged,
      tentative: tentativeVoices(segments.values()), pending: new Set(meeting.voices.known),
    });
    people.redraw();
    // Two voices that joined, or a name that a voice took, are one person: their tasks share a card.
    sheet.renamed();
  }

  /** Whether a name of the header is one that still waits for a yes: the same answer as the chips of the summary and the transcript. */
  function pendingName(word: string): boolean {
    if (!meeting) return false;
    const key = word.trim().toLocaleLowerCase();
    const voices = [...new Set([...Object.keys(meeting.voices.names), ...Object.keys(meeting.voices.proposals)])].map(voice => chips.canon(voice));
    const named = voices.filter(voice => chips.label(voice).trim().toLocaleLowerCase() === key);
    return named.length > 0 && named.every(voice => chips.state(voice) === "suggested");
  }

  function tentativeVoices(lines: Iterable<LiveSegment>): Set<string> {
    const found = new Set<string>();
    for (const line of lines) if (line.tentative && line.speaker && line.speaker !== "you") found.add(line.speaker);
    return found;
  }

  /** The voices of the meeting that can own a task: the person at the device first, then each voice that spoke by its number. */
  function voiceIds(): string[] {
    const found = new Set<string>();
    const lines = live?.model.segments ?? segments;
    for (const line of lines.values()) if (line.speaker && line.speaker !== "you") found.add(chips.canon(line.speaker));
    // A meeting that kept only its summary has no lines: its named voices are what is left.
    if (found.size === 0) for (const voice of Object.keys(meeting?.voices.names ?? {})) if (voice !== "you") found.add(chips.canon(voice));
    const number = (voice: string) => Number(/^v(\d+)$/.exec(voice)?.[1] ?? Infinity);
    return ["you", ...[...found].sort((a, b) => number(a) - number(b))];
  }

  /** The popover that names a voice: the same from the transcript and from a chip of the summary. */
  function nameVoice(voice: string | null, from: HTMLElement): void {
    if (!voice || !meeting) return;
    const now = live?.model;
    const id = meeting.id;
    const names = now ? now.names : new Map(Object.entries(meeting.voices.names));
    const proposals = now ? now.proposals : new Map(Object.entries(meeting.voices.proposals));
    const turns = now ? now.settledTurns : turnsOf(segments.values(), meeting.pauses);
    voices.open(from, {
      meeting: id, voice, voiceState: now?.voiceState ?? meeting.voices, label: speakerName(voice, t, names), name: names.get(voice) ?? null,
      proposal: proposals.get(voice) ?? null, quotes: quotesOf(turns, voice),
      applied: next => {
        if (meeting?.id !== id) return;
        now?.voicesEvent({ kind: "voices", meeting: id, voices: next });
        void refreshVoices().catch(failed);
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
    const original = formatSwitch(model, t);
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
    showMeta();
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

  /** The numbers of the cards of sources, so each one has its own id. */
  let cards = 0;

  /**
   * The source of a sentence: a small circle after it with the number of lines it comes from. Hover or keyboard focus shows
   * the lines (who said them and when); a press jumps to them in the transcript and marks them. It is a real button.
   */
  function source(ids: number[], unsourced: boolean): HTMLElement | undefined {
    if (ids.length === 0 && !unsourced) return;
    const lines = [...new Set(ids)].flatMap(id => segments.get(id) ?? []).sort((a, b) => a.startMs - b.startMs);
    const time = lines[0] ? clock(lines[0].startMs / 1000) : "";
    const none = lines.length === 0;
    const circle = h("button", { type: "button", class: "doc-cite", "data-source-time": time, "aria-disabled": none ? "true" : undefined }, none ? "?" : String(lines.length));
    const label = () => none ? t(meeting?.summaryOnly ? "docSourceGone" : "docUnsourced") : fill(t("docSourceAria"), { time });
    circle.setAttribute("aria-label", label());
    const card = hoverCard(circle, { id: `doc-cite-${cards += 1}`, class: "doc-cite-card" });
    const draw = (): void => {
      const rows = lines.slice(0, QUOTE_LINES).map(line => h("div", { class: "doc-cite-line" },
        h("div", { class: "doc-cite-by" }, line.speaker ? chips.chip(line.speaker, true) : h("span", {}, speakerName(null, t)), h("time", {}, clock(line.startMs / 1000))),
        h("p", {}, line.text)));
      if (rows.length === 0) rows.push(h("p", { class: "doc-cite-line doc-quote-none" }, label()));
      else rows.push(h("p", { class: "doc-cite-hint" }, icon("arrow-right"), t("docSourceHint")));
      card.panel.replaceChildren(...rows);
      // The card opens to the right of its circle, or to the left when the window ends before it would.
      card.root.toggleAttribute("data-end", circle.getBoundingClientRect().left + 360 > window.innerWidth - 12);
      host.refreshIcons();
    };
    circle.addEventListener("pointerenter", draw);
    circle.addEventListener("focus", draw);
    circle.addEventListener("click", () => {
      if (!none) showLines(lines.map(line => line.id), circle);
    });
    return h("span", { class: "doc-cite-box", contenteditable: "false" }, card.root);
  }

  /** The large picture of the viewer, with the other pictures of the meeting one step away (buttons and arrow keys). */
  function openPicture(picture: MeetingPicture, from?: HTMLElement): void {
    if (!meeting) return;
    const id = meeting.id;
    const all = [...meeting.pictures].sort((a, b) => a.atMs - b.atMs);
    viewer.openAt(all.map(known => ({ url: desktop.meetingPictureUrl(id, known.id), words: pictureCaption(t, known) })), Math.max(0, all.findIndex(known => known.id === picture.id)), from);
  }

  const layout = h("div", { class: "doc-layout" }, article, divider, panel);
  const participants = editable ? meetingParticipants({ translate: t, refreshIcons: host.refreshIcons, fail: host.fail }, layout) : null;
  if (participants) tabEnd.prepend(participants.root);
  function showParticipants(next: Parameters<NonNullable<typeof participants>["draw"]>[0]): void {
    participants?.draw(next);
    setHidden(openPeople.root, !next);
  }
  const voices = mountVoicePopover({ translate: t, refreshIcons: host.refreshIcons, fail: host.fail }, layout);
  const root = h("div", { class: "doc-view", hidden: true }, layout);

  function drawToolbar(): void {
    if (!meeting) return;
    setText(backText, t(host.backLabel()));
    const favorite = isMeetingFavorite(meeting.id);
    setAttribute(favoriteControl.button, "aria-pressed", String(favorite));
    favoriteControl.setLabel(t(favorite ? "docRemoveFavorite" : "docAddFavorite"));
  }

  new ResizeObserver(() => {
    layout.style.setProperty("--layout-width", `${layout.clientWidth}px`);
    setWidth(panelWidth);
    fitPanel();
    if (meeting && !root.hidden) drawToolbar();
  }).observe(layout);

  function drawLoss(): void {
    const losses = gapsOf(meeting?.losses ?? []);
    const show = !!meeting && !meeting.lossesSeen && !!meeting.lossNote;
    const dismiss = iconButton({ icon: "x", label: t("dismissNotice") });
    dismiss.button.addEventListener("click", () => {
      if (!meeting) return;
      meeting.lossesSeen = true;
      drawLoss();
      void desktop.updateMeeting(meeting.id, { lossesSeen: true }).catch(failed);
    });
    lossPanel.replaceChildren(...(show ? [
      notice({ icon: "triangle-alert", text: t("docLossWarning"), action: dismiss.root }),
      h("ul", {}, ...losses.map(loss => {
        const reason = loss.reason as string;
        const reasons: Record<string, Message> = {
          capture: "docLossCapture", queue: "docLossQueue", model: "docLossModel", storage: "docLossStorage", interrupted: "docLossInterrupted",
        };
        return h("li", {}, `${clock(loss.startMs / 1000)}–${clock(loss.endMs / 1000)} · ${t(reasons[reason] ?? "docLossInterrupted")}`);
      })),
    ] : []));
    setHidden(lossPanel, !show);
  }

  /** Marks each real gap where it happened: before the first turn that starts after it, or at the end of the last. */
  function drawGaps(turns: { key: number; startMs: number }[]): void {
    transcriptList.querySelectorAll(".turn-gap").forEach(mark => mark.remove());
    if (!meeting || turns.length === 0) return;
    for (const gap of gapsOf(meeting.losses ?? []).filter(loss => (loss.reason as string) !== "interrupted")) {
      const next = turns.find(turn => turn.startMs >= gap.startMs);
      const element = transcriptList.querySelector<HTMLElement>(`[data-turn="${(next ?? turns[turns.length - 1]).key}"]`);
      if (!element) continue;
      const seconds = Math.max(1, Math.round((gap.endMs - gap.startMs) / 1000));
      const mark = h("p", { class: "turn-gap" }, icon("triangle-alert"), fill(t("docGapMissing"), { time: seconds < 120 ? `${seconds} s` : `${Math.round(seconds / 60)} min` }));
      if (next) element.prepend(mark); else element.append(mark);
    }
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
      { glyph: "copy", label: t("docCopy"), run: () => copyDocument(), done: { glyph: "check", label: t("docCopied") } },
      {
        glyph: "upload", label: t("docExport"), question: t("docExportAsk"), detail: t("docExportDetail"),
        run: async () => {
          if (await canLeave()) await desktop.exportMeeting(id, host.language());
        },
      },
      ...(!editable || meeting.summaryOnly || meeting.segments.length === 0 || poll !== 0 ? [] : [{
        glyph: "refresh-cw", label: t("docProcessAgain"), tip: t("docProcessAgainLead"),
        run: async () => askRun(more.button, true),
      }]),
      ...(!editable || meeting.summaryOnly || meeting.transcribing || meeting.improving ? [] : [
        ...(segments.size > 1 ? [{
          glyph: "split", label: t("docSplitTwo"), tip: t("docSplitTwoTip"), rule: true,
          run: () => {
            tabs.select("transcript");
            parts.choose(id);
            drawSegments();
          },
        }] : []),
        { glyph: "merge", label: t("docJoin"), tip: t("docJoinTip"), rule: segments.size <= 1, run: () => parts.join(meeting!, more.button) },
      ]),
      ...(meeting.summaryOnly ? [] : [{
        glyph: "scissors", label: t("docKeepSummary"), question: t("docKeepAsk"), detail: t("docKeepDetail"), danger: true, rule: true,
        // The recording and its end pass still write the transcript: it can go once they are over.
        ...(meeting.transcribing || meeting.improving ? { disabled: true, tip: t("docKeepBusyTip") } : { tip: t("docKeepTip") }),
        run: async () => {
          const epoch = saveEpoch;
          if (!await canLeave() || epoch !== saveEpoch) return;
          await desktop.keepOnlyMeetingSummary(id);
          if (epoch === saveEpoch) await reload();
          host.changed();
        },
      }]),
      {
        glyph: "trash-2", label: t("docDelete"), question: t("docDeleteAsk"), detail: t("docDeleteDetail"), danger: true, rule: meeting.summaryOnly,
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
    showUsage();
    organize.show();
  }

  /** The blocks of a summary and the layout they are in: the one that the person edited, or the one that the model wrote. */
  const blocksOf = (summary: MeetingDocument["summary"], edited: string | null | undefined) =>
    edited ? disassemble(edited, titles()) : fromSummary(summary, titles(), new Map(Object.entries(meeting!.voices.names)), showsAsks(meeting!.kind));

  function showSummary(): void {
    if (!meeting) return;
    summaryAsks = showsAsks(meeting.kind);
    const built = blocksOf(meeting.summary, meeting.summaryDoc);
    summaryLayout = built.layout;
    sheet.show(built.blocks, built.layout, meeting.kind);
    // With no summary and nothing to do, the page has only the place where a task is added.
    setHidden(sheet.root, sheet.empty && sheet.tasks.count === 0 && !editable);
  }

  /** How a summary draws its people, sources and marks; a read-only one offers no action that edits. */
  function editorHooks(canEdit: boolean): EditorHooks {
    return {
      source: (ids, unsourced) => source(ids, unsourced),
      chip: voice => chips.chip(voice),
      name: voice => chips.name(voice),
      range: (start, end) => `${clock(start / 1000)}–${clock(end / 1000)}`,
      kind: kind => h("span", { class: "point-kind", "data-kind": kind, contenteditable: "false" }, icon(KIND_GLYPH[kind]), h("span", {}, t(KIND_WORDS[kind]))),
      // People inside a sentence are plain words with the short name; who spoke shows beside a topic and after a shared point.
      // In a sentence the person at the device has the name they gave: "Tú documenta la API" is no sentence.
      word: voice => (chips.canon(voice) === "you" && host.settings().ownerName?.trim() ? h("span", { class: "speaker-word", contenteditable: "false" }, host.settings().ownerName!.trim().split(/\s+/)[0]) : chips.word(voice)),
      item: kind => {
        const box = BOX_KIND[kind];
        return box
          ? h("span", { class: "point-kind summary-tag", "data-kind": box, contenteditable: "false" }, icon(KIND_GLYPH[box]), h("span", {}, t(KIND_WORDS[box])))
          : h("span", { class: "point-kind summary-tag", contenteditable: "false" }, icon("users"), h("span", {}, t(ROW_WORDS[kind])));
      },
      people: people => {
        const stack = chips.avatars(people);
        stack.setAttribute("aria-label", `${t("docTopicPeople")}: ${people.map(chips.full).join(", ")}`);
        return stack;
      },
      shared: people => h("span", { class: "summary-shared", contenteditable: "false" }, chips.avatars(people), h("span", {}, chips.joined(people, t("docAnd")))),
      row: kind => h("span", { class: "summary-row-word" }, t(ROW_WORDS[kind])),
      absent: () => h("span", { class: "summary-absent", contenteditable: "false" }, icon("user-minus"), h("span", {}, `${t("docAbsent")}:`)),
      folds: { open: section => fill(t("docFoldOpen"), { section }), close: section => fill(t("docFoldClose"), { section }), box: t("docDecided"), replies: count => fill(t("docContribCount"), { count }) },
      avatar: voice => h("span", { class: "summary-contrib-avatar", contenteditable: "false" }, chips.avatar(`@{${voice}}`)),
      verb: kind => h("span", { class: "summary-contrib-verb", contenteditable: "false" }, `${t(CONTRIB_WORDS[kind])}:`),
      outcome: kind => kind === "agreed"
        ? h("span", { class: "summary-outcome-mark", contenteditable: "false" }, icon("corner-down-right"), h("span", {}, t("docOutcomeAgreed")))
        : h("span", { class: "point-kind summary-outcome-open", "data-kind": "question", contenteditable: "false" }, icon(KIND_GLYPH.question), h("span", {}, t("kindQuestion"))),
      owner: (owner, text, sources) => {
        const voice = owner ? voiceOfToken(owner) : null;
        if (owner) return h("span", { class: "summary-outcome-owner", contenteditable: "false" }, icon("user-round"), voice && chips.canon(voice) === "you" ? t("docSeenByYou") : h("span", {}, `${t("docSeenBy")} `, voice ? chips.word(voice) : owner));
        // What is a task already has its owner, or its Assign, in a card.
        if (!canEdit || sheet.tasks.rows.some(({ task }) => saysTheSame(task, { text, sources }))) return null;
        const assign = h("button", { type: "button", class: "summary-outcome-assign" }, icon("user-round-plus"), h("span", {}, t("docOwnerAdd")));
        const root = tip({ text: t("docOutcomeAssignTip"), class: "summary-outcome-owner", attributes: { contenteditable: "false" } }, assign);
        assign.addEventListener("click", () => {
          sheet.tasks.assign(text.trim(), sources);
          setHidden(root, true);
        });
        return root;
      },
    };
  }

  /**
   * The type changed: the part that carries the meeting takes its place, and its words. A summary that the model wrote, and
   * the person never edited, is made again when the new type shows what people ask for.
   */
  function relayout(): void {
    if (!meeting) return;
    fadeThrough(sheet.root, () => {
      if (!meeting) return;
      if (!meeting.summaryDoc && !docDirty && summaryAsks !== showsAsks(meeting.kind)) showSummary();
      else sheet.show(sheet.blocks(), summaryLayout, meeting.kind);
    });
  }

  function showStatus(): void {
    if (!meeting) return;
    const writing = poll !== 0 || starting;
    const none = !meeting.summary && !meeting.summaryDoc && !meeting.summaryOnly;
    // While a pass works the bar says where it is. Without a summary, or after a pass that failed, the line says why.
    const failure = failedPass && !writing;
    const line = failure ? failureKey(failedCode) : none && !writing ? (unchosen() ? "docNoSummaryUnchosen" : "docNoSummary") : undefined;
    setHidden(status, line === undefined);
    if (line) setText(statusText, t(line));
    setText(makeWords, t(unchosen() ? "docChooseSummaries" : "docMakeSummary"));
    progress.set(writing || classifying || Date.now() < lingerUntil);
    summaryPanel.toggleAttribute("data-writing", writing);
    // While a pass writes, nobody types into what it replaces: the keyboard cannot reach the summary or the tasks either.
    sheet.setEditable(editable && !writing);
    sheet.root.inert = writing;
    const noRegen = !editable || meeting.summaryOnly || meeting.segments.length === 0;
    // A failed pass offers to try again, and the picker of models; a meeting without a summary offers to write one.
    setHidden(makeSummary, writing || !editable || meeting.segments.length === 0 || line === undefined || failure);
    setHidden(retrySummary, !(failure && !noRegen));
    setHidden(otherModel, !(failure && !noRegen));
    hiddenRegen = writing || noRegen;
    showRegenerate();
  }
  /** Regenerate writes the summary again: it shows only on the tab of the summary, where it does something. */
  let hiddenRegen = true;
  function showRegenerate(): void {
    regenSlot.set(!hiddenRegen && tabs.selected() === "summary");
    showCopy();
  }
  /** Copy shows on the tabs that have something to copy; a window on another device copies nothing. */
  function showCopy(): void {
    const has = { summary: !!(meeting?.summary || meeting?.summaryDoc || meeting?.summaryOnly), transcript: (meeting?.segments.length ?? 0) > 0 };
    const part = copyPart();
    copyTab.setLabel(copyWords(part));
    copySlot.set(editable && tabs.selected() !== "notes" && has[part]);
    copyBeside.setLabel(copyWords("transcript"));
    setHidden(copyBeside.root, !editable || !has.transcript);
  }
  track(showCopy);

  /**
   * The window of one run: "Procesar de nuevo" (`classify`: the summary, its title proposal and the classification, each
   * checkable) or "Regenerar" (the summary). The model and effort apply to this run only.
   */
  function askRun(from: HTMLElement, classify: boolean): void {
    if (!meeting) return;
    const chars = meeting.segments.reduce((sum, line) => sum + line.text.length, 0);
    const opened = openRunFor(from, {
      title: t(classify ? "docProcessAgain" : "docRegenerate"), meeting: title.value || meetingTitle(meeting, t),
      lead: t(classify ? "docProcessAgainLead" : "docRegenerateLead"),
      edited: !!(meeting.edited || meeting.summaryDoc), chars,
      redo: { summary: true, title: true, classify, ...(classify ? {} : { trial: false }) },
      fixed: classify ? undefined : { summary: true, classify: false },
      action: t("docRedoAction"),
      run: (profile, redo) => {
        tabs.select("summary");
        (redo.trial ? startTrial(profile) : runAgain(profile, redo)).catch((error: unknown) => failed(error));
      },
    });
    if (!opened) failed("meetingsEngineFailed");
  }

  /** The options of a run for the bridge: the engine, model and effort that the person chose. */
  const runProfile = (profile: MeetingProfile) => ({
    engine: profile.engine, model: profile.engine.kind === "unset" ? undefined : profile.engine.model || undefined, effort: profile.effort ?? undefined,
  });

  /** Writes the summary again with the saved profile, and watches it as `summarize` does. The edits go. */
  async function regenerate(profile?: MeetingProfile): Promise<void> {
    if (!meeting) return;
    const id = meeting.id;
    const reset = !!(meeting.summaryDoc || meeting.edited);
    const epoch = saveEpoch;
    if (!await canLeave() || epoch !== saveEpoch) return;
    await startPass(epoch, reset ? id : undefined, () => summarize(() => desktop.regenerateMeetingSummary(id, profile ? runProfile(profile) : {}), true));
  }

  /** What the window of a run chose. Without the summary only the classification runs, and the summary stays as it is. */
  async function runAgain(profile: MeetingProfile, redo: RunRedo): Promise<void> {
    if (!meeting) return;
    if (redo.summary) return processAgain(profile, redo);
    if (!isTauri()) organize.simulate();
    // Only the classification: its step shows until its events say it is over.
    passClassifies = true;
    steps.classify(true);
    summaryIn();
    await desktop.processMeetingAgain(meeting.id, { ...runProfile(profile), summary: false, classify: redo.classify, title: redo.title });
  }

  /** Locks the summary at once, resets it when asked, and starts the pass: nobody types into it while the calls run. */
  async function startPass(epoch: number, resetId: string | undefined, run: () => Promise<void>): Promise<void> {
    starting = true;
    showStatus();
    try {
      if (resetId) await desktop.updateMeeting(resetId, { resetSummary: true });
      if (epoch !== saveEpoch) return;
      await run();
    } finally {
      starting = false;
      showStatus();
    }
  }

  /** "Procesar de nuevo": the summary, the title and what the app does after them, with the same progress. */
  async function processAgain(profile: MeetingProfile, redo: RunRedo): Promise<void> {
    if (!meeting) return;
    const id = meeting.id;
    const reset = redo.summary && !!(meeting.summaryDoc || meeting.edited);
    const epoch = saveEpoch;
    if (!await canLeave() || epoch !== saveEpoch) return;
    await startPass(epoch, reset ? id : undefined, async () => {
      if (!isTauri()) organize.simulate();
      passClassifies = redo.classify;
      await summarize(() => desktop.processMeetingAgain(id, { ...runProfile(profile), summary: true, classify: redo.classify, title: redo.title }), true);
    });
  }

  /** The words of the work of this pass reach the bar. A pass that failed stops the wait. */
  function onSummaryEvent(event: SummaryEvent): void {
    if (!meeting || event.meeting !== meeting.id) return;
    organize.event(event);
    // The classification of a pass that asked for it, which goes on after the poll of its summary.
    if (passClassifies && (event.kind === "classified" || (event.kind === "state" && event.pass === "classify"))) {
      if (event.kind === "state" && event.state === "working") {
        classifying = true;
        steps.set("classifying");
        showStatus();
      } else if (event.kind === "classified" || event.state === "done" || event.state === "failed") finishSteps();
      return;
    }
    if (poll === 0) return;
    if (event.kind === "stage") drawProgress({ stage: event.stage, part: event.part, of: event.of });
    else if (event.kind === "state" && event.state === "failed") {
      passClassifies = false;
      failedPass = true;
      failedCode = event.code;
      window.clearInterval(poll);
      poll = 0;
      showStatus();
    }
  }
  if (isTauri()) void listen<SummaryEvent>("meeting-summary", event => onSummaryEvent(event.payload));

  /** Shows what the vault holds of a meeting, with new editors for the summary. */
  function show(next: MeetingDocument): void {
    const changedDocument = meeting?.id !== next.id;
    if (changedDocument) organize.reset();
    meeting = next;
    if (changedDocument) {
      trial = null;
      void loadTrial();
    }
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
    drawPeople();
    sheet.tasks.set(next.tasks);
    showSummary();
    drawSegments();
    showStatus();
    splitSlot.set(tabs.selected() !== "transcript");
    host.refreshIcons();
  }

  /** Draws the trial: a line while it is written or when it failed; both summaries side by side once it is ready. */
  function showTrial(): void {
    const ready = trial?.state === "ready" && !!trial.summary && !!meeting;
    setHidden(trialSection, !trial);
    setHidden(trialGrid, !ready);
    setHidden(trialUse, !ready);
    summaryPanel.toggleAttribute("data-trial", ready);
    setText(trialNote, trial?.state === "working" ? t("docTrialWorking") : trial?.state === "failed" ? `${t("docTrialFailed")} ${t(failureKey(trial.code))}` : "");
    setHidden(trialNote, ready);
    if (!ready || !meeting || !trial?.summary) {
      for (const view of [trialCurrent, trialNew]) {
        view.clear();
        view.tasks.set([]);
      }
      return;
    }
    const engine = trial.profile.engine;
    const model = engine.kind === "unset" ? "" : engine.model ?? "";
    setText(trialNewHead, model ? `${t("docTrialNew")} · ${modelName(model)}` : t("docTrialNew"));
    for (const [view, summary, edited, tasks] of [
      [trialCurrent, meeting.summary, meeting.summaryDoc, meeting.tasks], [trialNew, trial.summary, null, trial.summary.tasks.map(task => ({ ...task, done: false }))],
    ] as const) {
      const built = blocksOf(summary, edited);
      view.tasks.set(tasks);
      view.show(built.blocks, built.layout, meeting.kind);
    }
    host.refreshIcons();
  }

  /** Reads the trial of the meeting, and again while it is written. */
  async function loadTrial(): Promise<void> {
    window.clearTimeout(trialPoll);
    if (!meeting) return;
    const id = meeting.id;
    const next = await desktop.getMeetingTrial(id).catch(() => null);
    if (meeting?.id !== id) return;
    trial = next;
    showTrial();
    if (trial?.state === "working") trialPoll = window.setTimeout(() => void loadTrial(), POLL_MS);
  }

  async function startTrial(profile: MeetingProfile): Promise<void> {
    if (!meeting) return;
    await desktop.tryMeetingSummary(meeting.id, runProfile(profile));
    await loadTrial();
  }

  /** "Usar este": the trial becomes the summary; a summary that the person edited gives way, as with "Regenerar". */
  async function useTrial(): Promise<void> {
    if (!meeting) return;
    const id = meeting.id;
    if (!await canLeave() || meeting?.id !== id) return;
    // The trial is kept first: the edited summary gives way only once it is, so a refusal loses nothing of the person.
    const edited = !!meeting.summaryDoc || meeting.edited;
    await desktop.keepMeetingTrial(id);
    if (edited) await desktop.updateMeeting(id, { resetSummary: true });
    trial = null;
    showTrial();
    // The kept summary shows at once: nothing of the person waits, `canLeave` saved it.
    const next = await desktop.getMeeting(id);
    if (meeting?.id !== id) return;
    show(next);
    sheet.opensIn();
    summaryIn();
  }

  async function dropTrial(): Promise<void> {
    if (!meeting) return;
    window.clearTimeout(trialPoll);
    await desktop.dropMeetingTrial(meeting.id);
    trial = null;
    showTrial();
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
   * Asks for the summary and watches for it: the meeting is read again every few seconds until the summary changes. `request`
   * is the pass to start (the running one by default); after a reset the model's summary shows at once.
   */
  async function summarize(request?: () => Promise<void>, afterReset = false): Promise<void> {
    if (!meeting) return;
    const id = meeting.id;
    const epoch = saveEpoch;
    const before = meeting.summary?.updatedAt ?? 0;
    failedPass = false;
    failedCode = null;
    classifying = false;
    lingerUntil = 0;
    drawProgress();
    // The sample device has no events: it plays the steps of the call.
    if (!isTauri()) for (const [stage, at] of [["waiting", 1200], ["checking", 3400]] as const) window.setTimeout(() => { if (poll !== 0) drawProgress({ stage, part: null, of: null }); }, at);
    starting = true;
    showStatus();
    try {
      await (request ? request() : desktop.updateMeetingSummary(id));
    } catch (error) {
      starting = false;
      if (epoch === saveEpoch) {
        failedPass = true;
        failedCode = typeof error === "string" ? error : null;
        showStatus();
      }
      throw error;
    }
    starting = false;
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
          if (done) {
            sheet.opensIn();
            summaryIn();
          }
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
    /** Opens a meeting after the library has saved the previous one. */
    async open(id: string, tab: MeetingDocumentTab = "summary", current = () => true): Promise<void> {
      root.inert = true;
      window.clearInterval(poll);
      poll = 0;
      setPanel(false);
      failedPass = false;
      failedCode = null;
      const next = await desktop.getMeeting(id);
      if (!current()) return;
      setHidden(root, false);
      root.inert = false;
      showParticipants(null);
      voices.close();
      viewer.close();
      saveEpoch += 1;
      // The pass of the last meeting no longer watches this one.
      window.clearInterval(poll);
      poll = 0;
      starting = false;
      pending = {};
      docDirty = false;
      activeSource = undefined;
      setHidden(returnSource, true);
      tabs.select(tab);
      if (tab === "transcript") dockTranscript();
      article.scrollTop = 0;
      show(next);
      void organize.load();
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
      root.inert = true;
      if (!locked) await conceal(root);
      if (closing !== saveEpoch) return true;
      saveEpoch += 1;
      window.clearInterval(poll);
      poll = 0;
      starting = false;
      stopLive();
      more.close();
      more.root.querySelector(".more-menu-panel")?.replaceChildren();
      folderPopover.close();
      showParticipants(null);
      voices.close();
      voices.root.replaceChildren();
      viewer.close();
      sheet.clear();
      transcriptList.replaceChildren();
      segments = new Map();
      meeting = null;
      activeSource = undefined;
      parts.clear();
      title.value = "";
      notes.value = "";
      people.set([]);
      tags.set([]);
      sheet.tasks.set([]);
      folderPanel.replaceChildren();
      setText(dateValue, "");
      setText(metaNote, "");
      details.set(false);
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
    /** Reads the open meeting again: its type, tags or folder changed elsewhere. */
    refresh: reload,
    /** Saves now. */
    flush,
    /** Shows the cited line in the transcript panel. */
    reveal: (line: number) => showLines([line]),
    focus: () => afterReveal(root, () => back.focus({ preventScroll: true })),
    retranslate(): void {
      retitle();
      tabs.retranslate();
      people.retranslate();
      showMeta();
      tags.retranslate();
      organize.retranslate();
      parts.retranslate();
      sheet.retranslate();
      if (meeting) {
        showProperties();
        showStatus();
        drawSegments();
        drawToolbar();
        drawLoss();
        const missing = t(meeting.summaryOnly ? "docSourceGone" : "docUnsourced");
        for (const circle of root.querySelectorAll<HTMLElement>(".doc-cite")) {
          circle.setAttribute("aria-label", circle.hasAttribute("aria-disabled") ? missing : fill(t("docSourceAria"), { time: circle.dataset.sourceTime ?? "" }));
        }
        chips.refresh();
      }
      setText(transcriptEmpty, t(meeting?.summaryOnly ? "docSourceGone" : "docTranscriptEmpty"));
    },
  };
  return api;
}
