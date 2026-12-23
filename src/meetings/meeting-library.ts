import "./meeting-library.css";
import {
  desktop, type MeetingFilter, type MeetingFolder, type MeetingItem, type MeetingLibrary, type MeetingsSettings, type MeetingsState, type SearchAnswer,
} from "../bridge/desktop";
import { collapse, fill, h, icon, labels, mountDisclosure, setAttribute, setCollapse, setText } from "../ui/dom";
import { formatBytes } from "../bridge/files";
import { clearMeetingFavorites, isMeetingFavorite, meetingGeneration, onMeetingFavoritesChanged, syncMeetingFavorites, toggleMeetingFavorite } from "../bridge/meeting-favorites";
import { mountMeetingDocument, type MeetingDocumentTab } from "./meeting-document";
import { messages, type Language, type Message } from "../i18n/messages";
import { formatHourMinute, formatMeetingLength, formatRecent, formatShortDay } from "../ui/time";
import { appName, clock, meetingTitle } from "./meeting-live";
import { mountOrganizeManage } from "./meeting-organize-manage";
import { mountReorganize } from "./meeting-reorganize";
import { moreMenu, withContextMenu, type MenuChoice } from "../ui/menus";
import { actionButton, countBadge, emptyState as emptyStateView, iconButton, notice, searchField, selectField, textField, tip as tipped } from "../ui/ui";
import { fadeThrough, hideNow, only, setHidden } from "../ui/motion";
import { afterReveal } from "./meeting-navigation";
import { mountLibraryFolders } from "./meeting-library-folders";
import { mountLibraryTasks } from "./meeting-library-tasks";
import { stored, store } from "./library-store";

/**
 * The library of the Meetings section (storytelling section 4, mockup 05), like the explorer of Obsidian: a column with the
 * meeting that runs ("En curso"), the folders (the inbox first: the fixed one that holds what is not filed), and the tags; one
 * search box; and, when nothing is open, a dated table of meetings.
 * A meeting opens as a document (`meeting-document.ts`). A locked vault shows only the unlock screen, and the page keeps
 * nothing of a meeting while it is locked.
 *
 * Everything that came from a meeting (titles, names, tags, lines) is set as text. Only these small things live in the
 * browser's storage, as the person's own view: which folders are open and how the
 * column is sorted. Never a title or a line.
 */
type Host = {
  translate(key: Message): string;
  language(): Language;
  refreshIcons(): void;
  fail(error: unknown): void;
  /** True in a window that controls another device: the library is read only, with no live view. */
  remote: boolean;
  settings(): MeetingsSettings;
  /** Saves a change to the settings, as the Meetings settings do. */
  change(apply: (current: MeetingsSettings) => MeetingsSettings): void;
  /** Who writes the summaries: whether the person chose it, and the place where they do. */
  summaries?: { chosen(): boolean; choose(from: HTMLElement): void };
  beforeLock?(): Promise<boolean>;
  onLocked?(): void;
  /** The live view of the meeting that runs (`meeting-view.ts`). */
  live: { root: HTMLElement; show(on: boolean): Promise<void>; retranslate(): void };
  /** Starts a recording: the action of the empty library. */
  record(): void;
};

type View =
  | { kind: "dashboard" }
  | { kind: "inbox" }
  | { kind: "tasks" }
  | { kind: "folder"; id: string }
  | { kind: "tag"; tag: string }
  | { kind: "search" }
  | { kind: "meeting"; id: string }
  | { kind: "live" };

const STORE = { open: "lazy-worker-meetings-open", sort: "lazy-worker-meetings-sort", column: "lazy-worker-meetings-column", inbox: "lazy-worker-meetings-inbox", width: "lazy-worker-meetings-column-width" };
/** Pixels of the side column: what a drag may give it, its first width, and one arrow key. The main area keeps `MAIN_ROOM`. */
const COLUMN = { min: 220, max: 420, fallback: 260, step: 16 } as const;
const MAIN_ROOM = 420;
/** The inbox among the folders: it is no folder of the vault, whose meetings with no folder it holds. */
const INBOX = "inbox";
const POLL_MS = 3000;
const SEARCH_DELAY = 250;

const TAG_COLORS = ["#b5523b", "#1f9d66", "#2f7de1", "#d68a00", "#7b4fe0", "#139fb0"];
/** A tag keeps one color, from its name. */
function tagColor(tag: string): string {
  let hash = 0;
  for (const char of tag) hash = (hash * 31 + char.codePointAt(0)!) >>> 0;
  return TAG_COLORS[hash % TAG_COLORS.length];
}

const startOfDay = (date: Date) => new Date(date.getFullYear(), date.getMonth(), date.getDate());
const weekStart = (date: Date) => {
  const start = startOfDay(date);
  start.setDate(start.getDate() - ((start.getDay() + 6) % 7));
  return start;
};

export function mountLibrary(host: Host) {
  const t = host.translate;
  const { bind, track, retranslate } = labels(t);
  const editable = !host.remote;

  let data: MeetingLibrary = { meetings: [], folders: [], tags: [] };
  let state: MeetingsState | undefined;
  let view: View = { kind: "dashboard" };
  /** Where "‹ Reuniones" goes back to from a document. */
  let cameFrom: View = { kind: "dashboard" };
  let sort: "folders" | "date" = stored(STORE.sort, "folders");
  /** The left column (recent, folders, tags) is open. A per-viewer convenience, like the sort key. */
  let columnOpen = stored<boolean>(STORE.column, false);
  const open = new Set<string>(stored<string[]>(STORE.open, []));
  // The inbox starts open once, so a meeting that is not filed yet is seen without looking for it.
  if (!stored<boolean>(STORE.inbox, false)) {
    open.add(INBOX);
    store(STORE.inbox, true);
    store(STORE.open, [...open]);
  }
  let favoritesOnly = false;
  let newestFirst = true;
  let previousScope: View = { kind: "dashboard" };
  let returnPoint: { key: string; scrollTop: number } | undefined;
  let opening = 0;
  let vaultEpoch = 0;
  let query = "";
  let filter: MeetingFilter = {};
  let lock: "locked" | "recover" | null = null;
  let loaded = false;
  let editing: { kind: "new"; parent: string | null } | { kind: "rename"; id: string } | undefined;
  let searchSeq = 0;
  let searchTimer = 0;
  let answer: SearchAnswer | undefined;
  let searching = false;
  let recording = false;

  // --- The unlock screen ------------------------------------------------------------------------------------------------

  const lockTitle = bind(h("h2"), "libLockedTitle");
  const lockBody = h("p", { class: "setting-note" });
  // The button says Touch ID only where the system offers it; otherwise it asks for the account password and says "Abrir".
  const unlockWord = h("span");
  const unlock = actionButton({ icon: "fingerprint", label: unlockWord, tone: "primary", class: "lib-unlock" });
  const lockEncrypted = bind(h("p", { class: "setting-note lib-lock-encrypted" }), "libLockedEncrypted");
  const phrase = textField({ rows: 3, class: "lib-phrase", attributes: { "aria-label": t("libRecoverPlaceholder") } });
  track(() => {
    phrase.placeholder = t("libRecoverPlaceholder");
    phrase.setAttribute("aria-label", t("libRecoverPlaceholder"));
  });
  const recover = actionButton({ icon: "key-round", label: bind(h("span"), "libRecover"), tone: "primary", class: "lib-unlock" });
  const lockError = h("p", { class: "setting-note lib-lock-error", role: "alert", hidden: true });
  const lockScreen = emptyStateView({
    icon: "lock", title: lockTitle, text: lockBody, action: unlock, more: [phrase, recover, lockError, lockEncrypted], class: "meetings-state lib-lock", attributes: { hidden: true },
  });
  unlock.addEventListener("click", () => {
    attempt(() => desktop.unlockMeetings());
  });
  recover.addEventListener("click", () => {
    const words = phrase.value.trim().replace(/\s+/g, " ");
    attempt(() => desktop.recoverMeetings(words)).finally(() => { phrase.value = ""; });
  });

  /** Unlocks (or recovers) and reads the library. A failure says why on the screen, never in a notice that shows meeting content. */
  async function attempt(run: () => Promise<void>): Promise<void> {
    setHidden(lockError, true);
    try {
      await run();
      lock = null;
      await reload();
    } catch (error) {
      if (error === "vaultKeyMissing") lock = "recover";
      else if (typeof error === "string" && error in messages.en) {
        lockError.textContent = t(error as Message);
        setHidden(lockError, false);
      } else host.fail(error);
      render();
    }
  }

  // --- The column ------------------------------------------------------------------------------------------------------

  const newFolderControl = iconButton({ icon: "folder-plus", label: t("libNewFolder") });
  const sortControl = iconButton({ icon: "arrow-up-down", label: t("libSortDate"), attributes: { "aria-pressed": "false" } });
  const lockControl = iconButton({ icon: "lock", label: t("libLockNow") });
  const organizeControl = iconButton({ icon: "tags", label: t("orgManage") });
  // Reorganize is occasional and acts on this column's tree, so it sits with the column's tools as an icon.
  const reorganizeControl = iconButton({ icon: "wand-sparkles", label: t("orgReorganize") });
  const reorganizeButton = reorganizeControl.button;
  const newFolder = newFolderControl.button;
  const sortButton = sortControl.button;
  const lockNow = lockControl.button;
  const tip = (control: { root: HTMLElement; setLabel(text: string): void }, key: Message) => {
    track(() => control.setLabel(t(key)));
    return control.root;
  };
  const tools = h("div", { class: "lib-tools" }, editable ? tip(newFolderControl, "libNewFolder") : false, tip(sortControl, "libSortDate"), editable ? tip(organizeControl, "orgManage") : false, editable ? tip(reorganizeControl, "orgReorganize") : false, editable ? tip(lockControl, "libLockNow") : false);
  const liveItem = h("button", { type: "button", class: "lib-item lib-live", hidden: true }, h("span", { class: "live-dot", "aria-hidden": "true" }), bind(h("span"), "libInProgress"));
  const allItem = h("button", { type: "button", class: "lib-item" }, icon("clock"), bind(h("span"), "docBack"), countBadge());
  const expandAllControl = iconButton({ icon: "chevrons-up-down", label: t("libExpandFolders"), class: "lib-head-action" });
  const collapseAllControl = iconButton({ icon: "chevrons-down-up", label: t("libCollapseFolders"), class: "lib-head-action" });
  const folderHeadActions = h("span", { class: "lib-head-actions" }, tip(expandAllControl, "libExpandFolders"), tip(collapseAllControl, "libCollapseFolders"));
  const foldersHead = h("div", { class: "lib-head lib-head-row", "data-drop": "root" }, bind(h("h3", { class: "lib-head-label" }), "libFolders"), folderHeadActions);
  const foldersBox = h("div", { class: "lib-tree", role: "tree" });
  const tagsBox = h("div", { class: "lib-tags" });
  const tagsHead = bind(h("h3", { class: "lib-head" }), "libTags");
  // What the column is told about the vault or the summaries: `meetings.ts` puts its notices here, in the pane they concern.
  const notices = h("div", { class: "lib-notices" });
  const column = h("aside", { class: "lib-column", id: "lib-column" }, tools, notices,
    h("nav", { class: "lib-nav", "aria-label": t("meetings") }, liveItem, allItem, foldersHead, foldersBox, tagsHead, tagsBox));
  track(() => column.querySelector("nav")!.setAttribute("aria-label", t("meetings")));

  liveItem.addEventListener("click", () => go({ kind: "live" }));
  allItem.addEventListener("click", () => {
    favoritesOnly = false;
    go({ kind: "dashboard" });
  });
  newFolder.addEventListener("click", () => {
    editing = { kind: "new", parent: null };
    drawColumn();
    foldersBox.querySelector<HTMLInputElement>(".lib-name-input")?.focus();
  });
  sortButton.addEventListener("click", () => {
    sort = sort === "folders" ? "date" : "folders";
    store(STORE.sort, sort);
    drawColumn();
  });
  async function lockVault(discardDrafts = false): Promise<void> {
    if (host.remote || root.inert || lock !== null) return;
    root.inert = true;
    try {
      if (!await doc.canLeave()) return;
      await taskOps.flushWrites();
      if (lock !== null || (!discardDrafts && host.beforeLock && !await host.beforeLock())) return;
      if (lock !== null) return;
      await desktop.lockMeetings();
      lock = "locked";
      await forget();
      render();
    } finally {
      root.inert = false;
    }
  }
  lockNow.addEventListener("click", () => void lockVault().catch(host.fail));

  const byName = (a: MeetingFolder, b: MeetingFolder) => a.name.localeCompare(b.name, host.language());

  function leaf(item: MeetingItem): HTMLElement {
    const button = h("button", { type: "button", class: "lib-leaf", role: "treeitem", "data-leaf": item.id }, icon("file-text"), h("span", { class: "lib-name" }, meetingTitle(item, t)));
    if (item.suggestedTitle) button.append(h("span", { class: "lib-suggested", "data-tip": t("libTitleSuggested"), "aria-hidden": "true" }, icon("sparkles")));
    button.title = meetingTitle(item, t);
    button.addEventListener("click", () => openMeeting(item.id));
    if (editable) dragger(button, { kind: "meeting", id: item.id }, item.title);
    withContextMenu(button, {
      label: () => fill(t("libMeetingMore"), { meeting: meetingTitle(item, t) }), fail: error => host.fail(error),
      refreshIcons: () => host.refreshIcons(), choices: () => meetingChoices(item),
    });
    return button;
  }

  /**
   * The menu of a meeting in the column, as the menu of a file in the Finder: open it, then what the document menu does
   * with it. A meeting that shows in the document saves what the person wrote first.
   */
  function meetingChoices(item: MeetingItem): MenuChoice[] {
    const id = item.id;
    const shown = () => view.kind === "meeting" && view.id === id;
    const saved = async () => {
      if (shown()) await doc.flush();
    };
    return [
      { glyph: "star", label: t(isMeetingFavorite(item.id) ? "docRemoveFavorite" : "docAddFavorite"), run: () => toggleMeetingFavorite(item.id) },
      { glyph: "file-text", label: t("open"), run: () => openMeeting(id) },
      {
        glyph: "copy", label: t("docCopy"), done: { glyph: "check", label: t("docCopied") }, rule: true,
        run: async () => {
          await saved();
          await desktop.copyMeeting(id, host.language());
        },
      },
      ...(editable ? [
        {
          glyph: "upload", label: t("docExport"), question: t("docExportAsk"), detail: t("docExportDetail"),
          run: async () => {
            await saved();
            await desktop.exportMeeting(id, host.language());
          },
        },
        ...(item.folder ? [{
          glyph: "folder-up", label: t("libMoveOut"),
          run: async () => {
            await desktop.updateMeeting(id, { folder: "" });
            await reload();
          },
        }] : []),
        {
          glyph: "trash-2", label: t("docDelete"), question: t("docDeleteAsk"), detail: t("docDeleteDetail"), danger: true, rule: true,
          run: async () => {
            const was = shown();
            await desktop.deleteMeeting(id);
            await reload();
            if (was) go(cameFrom.kind === "meeting" ? { kind: "dashboard" } : cameFrom);
          },
        },
      ] : []),
    ];
  }

  function nameInput(initial: string, commit: (name: string) => void): HTMLElement {
    const input = h("input", { class: "lib-name-input", type: "text", maxlength: "200", value: initial, "aria-label": t("libFolderName") });
    let done = false;
    const finish = (save: boolean) => {
      if (done) return;
      done = true;
      editing = undefined;
      const name = input.value.trim();
      if (save && name && name !== initial) commit(name);
      else drawColumn();
    };
    input.addEventListener("keydown", event => {
      if (event.key === "Enter") {
        event.preventDefault();
        finish(true);
      } else if (event.key === "Escape") {
        event.stopPropagation();
        finish(false);
      }
    });
    input.addEventListener("blur", () => finish(true));
    return h("div", { class: "lib-row-tree lib-editing" }, icon("folder"), input);
  }

  function syncFolderActions(): void {
    const show = sort === "folders" && data.folders.length > 0;
    setHidden(folderHeadActions, !show);
    if (!show) return;
    const allOpen = open.has(INBOX) && data.folders.every(folder => open.has(folder.id));
    const anyOpen = open.has(INBOX) || data.folders.some(folder => open.has(folder.id));
    expandAllControl.button.disabled = allOpen;
    collapseAllControl.button.disabled = !anyOpen;
  }
  function setAllFolders(expand: boolean): void {
    open.clear();
    if (expand) for (const id of [INBOX, ...data.folders.map(folder => folder.id)]) open.add(id);
    store(STORE.open, [...open]);
    for (const button of foldersBox.querySelectorAll<HTMLButtonElement>(".lib-folder[data-folder]")) {
      setAttribute(button, "aria-expanded", String(expand));
      const box = button.closest(".lib-node")?.querySelector<HTMLElement>(":scope > .collapse");
      if (box) setCollapse(box, expand);
    }
    syncFolderActions();
  }
  expandAllControl.button.addEventListener("click", () => setAllFolders(true));
  collapseAllControl.button.addEventListener("click", () => setAllFolders(false));

  /** A folder with what it holds. The inbox is one that nobody can rename, move or delete. */
  function folderNode(folder: MeetingFolder, depth: number): HTMLElement {
    const inbox = folder.id === INBOX;
    const children = data.folders.filter(other => other.parent === folder.id).sort(byName);
    const meetings = data.meetings.filter(item => item.folder === (inbox ? null : folder.id));
    const isOpen = open.has(folder.id) || (editing?.kind === "new" && editing.parent === folder.id);
    const chevron = h("span", { class: "lib-chevron", "aria-hidden": "true" }, icon("chevron-right"));
    const toggle = h("button", { type: "button", class: "lib-folder", role: "treeitem", "aria-expanded": String(isOpen), "data-folder": folder.id },
      chevron, ...(inbox
        ? [tipped({ class: "lib-inbox", text: t("libInboxTip") }, icon("inbox"), h("span", { class: "lib-name" }, folder.name)), countBadge(meetings.length > 0 ? String(meetings.length) : "")]
        : [icon("folder"), h("span", { class: "lib-name" }, folder.name)]));
    if (!inbox) toggle.title = folder.name;
    const setOpen = (next: boolean) => {
      if (next) open.add(folder.id);
      else open.delete(folder.id);
      store(STORE.open, [...open]);
      setAttribute(toggle, "aria-expanded", String(next));
      setCollapse(box.root, next);
      syncFolderActions();
    };
    // Single click selects the folder without changing its expansion; clicking the chevron or double-clicking toggles it.
    toggle.addEventListener("click", event => {
      if ((event.target as Element).closest(".lib-chevron")) {
        setOpen(!open.has(folder.id));
        return;
      }
      go(inbox ? { kind: "inbox" } : { kind: "folder", id: folder.id });
    });
    toggle.addEventListener("dblclick", event => {
      if ((event.target as Element).closest(".lib-chevron")) return;
      setOpen(!open.has(folder.id));
    });
    toggle.addEventListener("keydown", event => {
      if (event.key === "ArrowRight" && !open.has(folder.id)) {
        event.preventDefault();
        setOpen(true);
      } else if (event.key === "ArrowLeft" && open.has(folder.id)) {
        event.preventDefault();
        setOpen(false);
      }
    });
    // A folder row keeps only its name: a secondary click (or the menu key) opens its actions, as in the Finder.
    if (editable && !inbox) withContextMenu(toggle, {
      label: () => fill(t("libFolderMore"), { folder: folder.name }), fail: error => host.fail(error), refreshIcons: () => host.refreshIcons(),
      choices: () => [
        {
          glyph: "folder-plus", label: t("libAddSubfolder"),
          run: () => {
            open.add(folder.id);
            editing = { kind: "new", parent: folder.id };
            drawColumn();
            foldersBox.querySelector<HTMLInputElement>(".lib-name-input")?.focus();
          },
        },
        {
          glyph: "pencil", label: t("libRename"),
          run: () => {
            editing = { kind: "rename", id: folder.id };
            drawColumn();
            foldersBox.querySelector<HTMLInputElement>(".lib-name-input")?.select();
          },
        },
        { glyph: "trash-2", label: t("libDeleteFolder"), question: t("libDeleteFolderAsk"), detail: t("libDeleteFolderDetail"), danger: true, run: () => removeFolder(folder.id) },
      ],
    });
    const head = editing?.kind === "rename" && editing.id === folder.id
      ? nameInput(folder.name, name => renameFolder(folder.id, name))
      : inbox ? h("div", { class: "lib-row-tree", "data-drop": "unfiled" }, toggle)
      : h("div", { class: "lib-row-tree", "data-drop": "folder", "data-folder-id": folder.id }, toggle);
    if (editable && head.dataset.folderId) dragger(head, { kind: "folder", id: folder.id }, folder.name);
    const inner: HTMLElement[] = [
      ...(editing?.kind === "new" && editing.parent === folder.id ? [nameInput("", name => createFolder(name, folder.id))] : []),
      ...children.map(child => folderNode(child, depth + 1)),
      ...meetings.map(leaf),
    ];
    const box = { root: h("div", { class: "collapse", inert: true }, h("div", {}, ...inner)) };
    setCollapse(box.root, isOpen);
    return h("div", { class: "lib-node", style: `--depth: ${depth}`, role: "group" }, head, box.root);
  }

  function dateGroups(items: MeetingItem[]): { title: string; items: MeetingItem[] }[] {
    const now = new Date();
    const today = startOfDay(now).getTime() / 1000;
    const week = weekStart(now).getTime() / 1000;
    const groups = new Map<number, MeetingItem[]>();
    for (const item of items) {
      const key = item.startedAt >= today ? today : item.startedAt >= week ? week : weekStart(new Date(item.startedAt * 1000)).getTime() / 1000;
      groups.set(key, [...(groups.get(key) ?? []), item]);
    }
    return [...groups].sort((a, b) => b[0] - a[0]).map(([key, list]) => ({
      title: key === today ? t("libToday") : key === week ? t("libThisWeek") : fill(t("libWeekOf"), { day: formatShortDay(key, host.language()) }),
      items: list,
    }));
  }

  function drawColumn(): void {
    setText(allItem.querySelector<HTMLElement>(".count-badge")!, String(data.meetings.length || ""));
    const pending = data.meetings.reduce((sum, item) => sum + item.tasks.filter(task => !task.done).length, 0);
    setText(taskCount, String(pending || ""));
    setHidden(liveItem, !recording);
    setAttribute(sortButton, "aria-pressed", String(sort === "date"));
    sortControl.setLabel(t(sort === "date" ? "libSortFolders" : "libSortDate"));
    setHidden(lockNow, !host.settings().requireTouchId);
    const head = foldersHead.querySelector<HTMLElement>(".lib-head-label")!;
    setText(head, t(sort === "date" ? "libByDate" : "libFolders"));
    syncFolderActions();
    if (sort === "date") {
      foldersBox.replaceChildren(...dateGroups(data.meetings).flatMap(group => [h("h4", { class: "lib-subhead" }, group.title), ...group.items.map(leaf)]));
    } else {
      const top = data.folders.filter(folder => folder.parent === null).sort(byName);
      foldersBox.replaceChildren(
        ...(editing?.kind === "new" && editing.parent === null ? [nameInput("", name => createFolder(name, null))] : []),
        folderNode({ id: INBOX, name: t("libInbox"), parent: null }, 0),
        ...top.map(folder => folderNode(folder, 0)),
      );
    }
    const counts = new Map<string, number>();
    for (const item of data.meetings) for (const tag of item.tags) counts.set(tag, (counts.get(tag) ?? 0) + 1);
    tagsBox.replaceChildren(...(data.tags.length === 0 ? [h("p", { class: "lib-hint" }, t("libNoTags"))] : data.tags.map(tag => {
      const button = h("button", { type: "button", class: "lib-item lib-tag", style: `--tag-color: ${tagColor(tag)}` }, h("span", { class: "lib-tag-dot", "aria-hidden": "true" }), h("span", { class: "lib-name" }, `#${tag}`), countBadge(String(counts.get(tag) ?? 0)));
      button.dataset.tag = tag;
      button.addEventListener("click", () => go({ kind: "tag", tag }));
      return button;
    })));
    // With no meeting yet, the empty lists say nothing: the tags (which come from meetings) and the folders (until there is one,
    // or the person makes one) leave the column, and the new-folder button in its tools is the way to the first folder.
    // Each is shown or hidden once per drawing, so nothing shows for an instant and fades.
    const bare = data.meetings.length === 0;
    const noFolders = bare && data.folders.length === 0 && !editing;
    for (const node of [tagsHead, tagsBox]) setHidden(node, bare);
    for (const node of [foldersHead, foldersBox]) setHidden(node, noFolders);
    markCurrent();
    host.refreshIcons();
  }

  /** Marks the item of the column that the main area shows. */
  function markCurrent(): void {
    const mark = (node: Element, on: boolean) => (on ? node.setAttribute("aria-current", "page") : node.removeAttribute("aria-current"));
    mark(liveItem, view.kind === "live");
    mark(allItem, view.kind === "dashboard");
    column.querySelectorAll<HTMLElement>("[data-folder]").forEach(node => mark(node, node.dataset.folder === INBOX ? view.kind === "inbox" : view.kind === "folder" && view.id === node.dataset.folder));
    column.querySelectorAll<HTMLElement>("[data-leaf]").forEach(node => mark(node, view.kind === "meeting" && view.id === node.dataset.leaf));
    column.querySelectorAll<HTMLElement>("[data-tag]").forEach(node => mark(node, view.kind === "tag" && view.tag === node.dataset.tag));
  }

  // --- Folders & dragging ----------------------------------------------------------------------------------------------

  const folderOps = mountLibraryFolders({
    column,
    foldersBox,
    editable,
    translate: t,
    settings: host.settings,
    folders: () => data.folders,
    setFolders: folders => { data = { ...data, folders }; },
    markFolderOpen: id => {
      open.add(id);
      store(STORE.open, [...open]);
    },
    clearLastShown: () => { lastShown = ""; },
    onFolderRemoved: gone => {
      if (view.kind === "folder" && gone.has(view.id)) view = { kind: "inbox" };
    },
    drawColumn,
    reload,
    refreshIcons: host.refreshIcons,
    fail: host.fail,
  });
  const { createFolder, renameFolder, removeFolder, dragger } = folderOps;

  // --- Search and filters ----------------------------------------------------------------------------------------------

  const search = searchField({ placeholder: t("libSearchPlaceholder"), clearLabel: t("libClearQuery"), class: "lib-search" });
  const { input, clear } = search;
  const searchBox = search.root;
  track(() => search.setWords(t("libSearchPlaceholder"), t("libClearQuery")));
  const funnelControl = iconButton({ icon: "list-filter", label: t("libFilters"), class: "lib-funnel" });
  const funnel = funnelControl.button;
  const funnelCount = countBadge();
  funnel.append(bind(h("span", { class: "lib-filter-label" }), "libFilterAction"), funnelCount);
  // The filters unfold under the search box and push the list down; they fold back on the same button.
  const filterPanel = h("div", { class: "lib-filters", role: "group", "aria-label": t("libFilters") });
  const funnelTip = funnelControl.root;
  const filterBox = collapse(filterPanel);
  track(() => {
    funnelControl.setLabel(t("libFilters"));
    filterPanel.setAttribute("aria-label", t("libFilters"));
  });
  const filterDisclosure = mountDisclosure(funnel, filterBox.root);
  // Escape folds the filters back and gives the focus to their button.
  filterPanel.addEventListener("keydown", event => {
    if (event.key !== "Escape" || !filterDisclosure.open) return;
    event.stopPropagation();
    filterDisclosure.set(false);
    funnel.focus({ preventScroll: true });
  });
  // The toggle of the left column is one button that never moves: it stands over the library, at the start of the
  // column's tools, which keep its room. Open or closed only its icon crossfades, so the pointer finds it where it
  // pressed it, and nothing of the sliding column passes under it.
  const columnIcons = h("span", { class: "lib-toggle-icons" }, icon("panel-left-close"), icon("panel-left-open"));
  const columnControl = iconButton({ icon: columnIcons, label: t("libColumnClose"), class: "lib-column-toggle", attributes: { "aria-controls": "lib-column" } });
  const columnToggle = columnControl.button;
  // Home stands beside it, so a meeting, the live view and every list are one press from all the meetings.
  const homeControl = iconButton({ icon: "house", label: t("docBack"), class: "lib-home" });
  track(() => homeControl.setLabel(t("docBack")));
  const toggleBox = h("div", { class: "lib-toggle" }, columnControl.root, homeControl.root);
  tools.prepend(h("span", { class: "lib-toggle-room", "aria-hidden": "true" }));
  const searchRow = h("div", { class: "lib-search-row" }, searchBox, funnelTip);
  const find = h("div", { class: "lib-find" }, searchRow, filterBox.root);
  // The search is always in the page (the tasks have their own): it folds away only while the tasks show.
  const searchDisclosure = collapse(find);
  find.id = "meetings-find";
  track(() => input.setAttribute("aria-label", t("libMeetingSearch")));

  const filtering = () => Object.values(filter).some(value => value !== undefined && value !== "");
  const effectiveFilter = (): MeetingFilter => {
    const scope = view.kind === "search" ? previousScope : view;
    return {
      ...(scope.kind === "folder" ? { folder: scope.id } : {}),
      ...(scope.kind === "inbox" ? { folder: "" } : {}),
      ...(scope.kind === "tag" ? { tag: scope.tag } : {}),
      ...filter,
      // The vault calls the inbox an empty folder.
      ...(filter.folder === INBOX ? { folder: "" } : {}),
    };
  };

  function drawFilters(): void {
    // A picker names what it filters with an icon; it is outlined in the choice color while it filters.
    const named = (key: Message, glyph: string, control: HTMLElement, active: boolean) => {
      control.toggleAttribute("data-active", active);
      return h("label", { class: "lib-filter" }, h("span", { class: "lib-filter-name" }, icon(glyph), t(key)), control);
    };
    const select = (key: Message, glyph: string, options: [string, string][], current: string | undefined, apply: (value: string | undefined) => void) => {
      const control = selectField({ attributes: { "aria-label": t(key) } });
      control.append(h("option", { value: "" }, t("libFilterAny")), ...options.map(([value, name]) => h("option", { value }, name)));
      control.value = current ?? "";
      const box = h("span", { class: "group-by-control" }, control, icon("chevron-down"));
      control.addEventListener("change", () => {
        box.toggleAttribute("data-active", control.value !== "");
        apply(control.value || undefined);
      });
      return named(key, glyph, box, current !== undefined && current !== "");
    };
    const folderOptions: [string, string][] = [[INBOX, t("libInbox")]];
    const walk = (parent: string | null, depth: number) => {
      for (const folder of data.folders.filter(other => other.parent === parent).sort(byName)) {
        folderOptions.push([folder.id, `${"\u00a0\u00a0".repeat(depth)}${folder.name}`]);
        walk(folder.id, depth + 1);
      }
    };
    walk(null, 0);
    const people = [...new Set(data.meetings.flatMap(item => item.people))].sort((a, b) => a.localeCompare(b, host.language()));
    // A date is typed in the order of the app's language (dd/mm/aaaa, mm/dd/yyyy) and starts empty: the browser's own date
    // field follows the system region and not the app, and shows today when nothing is set.
    const order = new Intl.DateTimeFormat(host.language(), { day: "2-digit", month: "2-digit", year: "numeric" }).formatToParts(new Date(2000, 11, 25))
      .filter(part => part.type === "day" || part.type === "month" || part.type === "year").map(part => part.type as "day" | "month" | "year");
    const letters = host.language().startsWith("es") ? { day: "dd", month: "mm", year: "aaaa" } : { day: "dd", month: "mm", year: "yyyy" };
    const shape = order.map(part => letters[part]).join("/");
    const shown = (seconds: number) => new Date(seconds * 1000).toLocaleDateString(host.language(), { day: "2-digit", month: "2-digit", year: "numeric" });
    const parse = (text: string): Date | undefined => {
      const found = text.trim().match(/^(\d{1,4})\D+(\d{1,2})\D+(\d{1,4})$/);
      if (!found) return undefined;
      const values = { [order[0]]: Number(found[1]), [order[1]]: Number(found[2]), [order[2]]: Number(found[3]) };
      const year = values.year < 100 ? 2000 + values.year : values.year;
      const day = new Date(year, values.month - 1, values.day);
      return day.getFullYear() === year && day.getMonth() === values.month - 1 && day.getDate() === values.day ? day : undefined;
    };
    const date = (key: Message, current: number | undefined, end: boolean, apply: (value: number | undefined) => void) => {
      const control = textField({ class: "lib-date", attributes: { type: "text", inputmode: "numeric", autocomplete: "off", placeholder: shape, "aria-label": `${t(key)} (${shape})` } }) as HTMLInputElement;
      if (current) control.value = shown(current);
      control.addEventListener("change", () => {
        const empty = control.value.trim() === "";
        const day = empty ? undefined : parse(control.value);
        control.toggleAttribute("aria-invalid", !empty && !day);
        if (!empty && !day) return;
        control.toggleAttribute("data-active", day !== undefined);
        if (day && end) day.setHours(23, 59, 59);
        apply(day ? Math.floor(day.getTime() / 1000) : undefined);
        if (day) control.value = shown(Math.floor(day.getTime() / 1000));
      });
      return named(key, "calendar-days", control, current !== undefined);
    };
    const reset = actionButton({ icon: "x", label: t("libFilterClear"), class: "lib-filter-clear" });
    reset.disabled = !filtering();
    reset.addEventListener("click", () => {
      filter = {};
      drawFilters();
      changedSearch(true);
    });
    const set = (change: Partial<MeetingFilter>) => {
      filter = { ...filter, ...change };
      for (const key of Object.keys(filter) as (keyof MeetingFilter)[]) if (filter[key] === undefined) delete filter[key];
      drawFunnel();
      reset.disabled = !filtering();
      changedSearch(true);
    };
    filterPanel.replaceChildren(
      select("libFilterFolder", "folder", folderOptions, filter.folder, folder => set({ folder })),
      select("libFilterTag", "tag", data.tags.map(tag => [tag, `#${tag}`]), filter.tag, tag => set({ tag })),
      select("libFilterPerson", "user-round", people.map(person => [person, person]), filter.person, person => set({ person })),
      date("libFilterFrom", filter.from, false, from => set({ from })),
      date("libFilterTo", filter.to, true, to => set({ to })),
      h("div", { class: "lib-filter-foot" }, reset),
    );
    drawFunnel();
    host.refreshIcons();
  }

  /** The Filter button says how many filters are on: a count beside its word and its tint. */
  function drawFunnel(): void {
    const on = Object.values(filter).filter(value => value !== undefined && value !== "").length;
    funnel.toggleAttribute("data-active", on > 0);
    setText(funnelCount, on ? String(on) : "");
  }

  input.addEventListener("input", () => {
    query = input.value;
    setHidden(clear, query === "");
    changedSearch(false);
  });
  input.addEventListener("keydown", event => {
    if (event.key === "Escape" && query) {
      event.stopPropagation();
      input.value = "";
      query = "";
      setHidden(clear, true);
      changedSearch(true);
    }
  });
  clear.addEventListener("click", () => {
    input.value = "";
    query = "";
    setHidden(clear, true);
    changedSearch(true);
    input.focus();
  });

  /** The query or the filters changed: search again, or go back to where the person was. */
  function changedSearch(now: boolean): void {
    window.clearTimeout(searchTimer);
    if (query.trim() === "" && !filtering()) {
      searchSeq += 1;
      answer = undefined;
      searching = false;
      if (view.kind === "search") go(previousScope);
      return;
    }
    if (view.kind !== "search") {
      previousScope = view.kind === "meeting" ? { kind: "dashboard" } : view;
      view = { kind: "search" };
      markCurrent();
    }
    const seq = ++searchSeq;
    searching = true;
    searchTimer = window.setTimeout(() => void runSearch(seq), now ? 0 : SEARCH_DELAY);
    render();
  }

  async function runSearch(seq: number): Promise<void> {
    const scope = effectiveFilter();
    try {
      const found = query.trim() === ""
        ? { hits: (await desktop.listMeetings(scope)).meetings.map(item => ({ item, kind: "title" as const, snippet: "", segment: null, meaning: false })), meaning: true, pending: 0 }
        : await desktop.searchMeetings(query.trim(), scope);
      if (seq !== searchSeq) return;
      answer = found;
    } catch (error) {
      if (seq !== searchSeq) return;
      if (lockedBy(error)) {
        await forget();
        render();
        return;
      }
      host.fail(error);
      answer = { hits: [], meaning: false, pending: 0 };
    }
    searching = false;
    render();
  }

  // --- The main area ---------------------------------------------------------------------------------------------------

  const content = h("div", { class: "lib-content" });
  const heading = h("h2", { tabindex: "-1" });
  const pageIcon = h("span", { class: "lib-page-icon", "aria-hidden": "true" });
  const recordButton = actionButton({ icon: "mic", label: bind(h("span"), "meetingsRecord"), tone: "primary", class: "lib-record" });
  recordButton.addEventListener("click", () => {
    if (state?.recording) go({ kind: "live" });
    else host.record();
  });
  reorganizeButton.addEventListener("click", () => void reorganize.open(reorganizeButton).catch(host.fail));
  const titleGroup = h("div", { class: "lib-heading-title" }, pageIcon, heading);
  let lastHeadingTitle: string | undefined;
  let lastHeadingGlyph: string | undefined;
  const head = h("div", { class: "lib-heading" }, titleGroup, h("div", { class: "lib-heading-line" }, h("span", { class: "lib-heading-actions" }, recordButton)));
  const allTab = h("button", { type: "button", "aria-pressed": "true" }, icon("table-2"), bind(h("span"), "libAllMeetings"));
  const favoritesTab = h("button", { type: "button", "aria-pressed": "false" }, icon("star"), bind(h("span"), "libFavoriteMeetings"));
  const taskCount = countBadge();
  const tasksTab = h("button", { type: "button", "aria-pressed": "false", "data-lib-tasks": "" },
    icon("list-checks"), bind(h("span"), "libTasks"), taskCount);
  for (const [button, selected] of [[allTab, false], [favoritesTab, true]] as const) {
    button.addEventListener("click", () => {
      if (view.kind === "tasks") {
        favoritesOnly = selected;
        go({ kind: "dashboard" });
      } else if (favoritesOnly !== selected) {
        favoritesOnly = selected;
        fadeThrough(content, render);
      }
    });
  }
  homeControl.button.addEventListener("click", () => {
    favoritesOnly = false;
    if (view.kind === "dashboard") fadeThrough(content, render);
    else go({ kind: "dashboard" });
  });
  tasksTab.addEventListener("click", () => {
    if (view.kind !== "tasks") showTasks();
  });
  const modes = h("div", { class: "lib-table-modes" }, allTab, favoritesTab, tasksTab);
  const toolsBar = h("div", { class: "lib-table-tools" }, modes);
  const taskOps = mountLibraryTasks({
    editable,
    content,
    heading,
    words: { bind, track },
    ownerName: () => host.settings().ownerName,
    refresh: () => fadeThrough(content, render),
    translate: t,
    language: host.language,
    meetings: () => data.meetings,
    vaultEpoch: () => vaultEpoch,
    inTasksView: () => view.kind === "tasks",
    reload,
    render,
    openMeeting: id => void openMeeting(id, undefined, "summary", id),
    reportFailure,
  });
  const { resetTaskFilters, taskList } = taskOps;

  // "En curso": the recording and the ones that wait while another call is recorded, each with its state and its time.
  const runningRows = h("div", { class: "lib-running-rows" });
  const running = collapse(h("section", { class: "lib-running" }, bind(h("h3", { class: "lib-head" }), "libInProgress"), runningRows));
  let drawnRunning = "";
  function drawRunning(): void {
    const list = host.remote || lock !== null ? [] : [state?.recording, ...(state?.held ?? [])].filter(item => !!item);
    // One recording alone has its own view and "En curso" in the column: the list is for a call answered during another.
    running.set(list.length > 1);
    if (list.length < 2) return;
    const now = JSON.stringify([list.map(item => [item.id, item.title, item.seconds, item.held, item.paused]), document.documentElement.lang]);
    if (now === drawnRunning) return;
    drawnRunning = now;
    runningRows.replaceChildren(...list.map(item => {
      const waits = item.held === true;
      const title = meetingTitle({ title: item.title ?? "", titleAuto: !item.title, app: item.app ?? null }, t);
      const show = h("button", { type: "button", class: "lib-running-open" }, icon("audio-lines"),
        h("span", { class: "lib-row-text" }, h("strong", { class: "lib-name", title }, title), h("span", {}, [appName(item.app), clock(item.seconds)].filter(Boolean).join(" · "))),
        h("span", { class: "lib-running-state", "data-held": waits || item.paused ? "" : undefined },
          waits || item.paused ? icon("pause") : h("span", { class: "live-dot", "aria-hidden": "true" }), t(waits || item.paused ? "livePausedListening" : "meetingLiveRecording")));
      show.addEventListener("click", () => void openMeeting(item.id));
      const back = waits ? iconButton({
        icon: "play", label: t("floatResumeThis"),
        onClick: () => void desktop.resumeMeetingRecording(item.id).then(poll).catch(host.fail),
      }) : undefined;
      return h("div", { class: "lib-running-row" }, show, back?.root);
    }));
    host.refreshIcons();
  }

  const searchModes = h("div", { class: "lib-scope-filters" });
  // What Meetings still needs before it is whole (`meeting-banner.ts`): a strip of its own that folds away when nothing is missing.
  const banner = h("div", { class: "lib-banner" });
  const sheet = h("div", { class: "lib-sheet" }, head, notices, banner, running.root, toolsBar, searchDisclosure.root, searchModes, taskOps.filters.root, content);
  const listChanged = async () => {
    await reload();
    if (view.kind === "meeting") await doc.refresh();
  };
  const manage = mountOrganizeManage({ translate: t, language: host.language, refreshIcons: host.refreshIcons, fail: reportFailure, changed: listChanged });
  const reorganize = mountReorganize({
    translate: t, language: host.language, refreshIcons: host.refreshIcons, fail: reportFailure, library: () => data, changed: listChanged,
    criteria: { saved: () => host.settings().organizeCriteria, save: organizeCriteria => host.change(current => ({ ...current, organizeCriteria })) },
  });
  organizeControl.button.addEventListener("click", () => void manage.open(organizeControl.button));
  const doc = mountMeetingDocument({
    manage: from => void manage.open(from),
    translate: t, language: host.language, refreshIcons: host.refreshIcons, fail: reportFailure, remote: host.remote,
    folders: () => data.folders, settings: host.settings, summaries: host.summaries,
    // The names that tasks of any meeting already have as owners: the directory of people for the owner picker.
    owners: () => [...new Set(data.meetings.flatMap(item => item.tasks.flatMap(task => (task.owner?.trim() ? [task.owner.trim()] : []))))],
    back: () => go(cameFrom.kind === "meeting" ? { kind: "dashboard" } : cameFrom, () => {
      const point = returnPoint;
      returnPoint = undefined;
      afterReveal(sheet, () => {
        if (point) {
          main.scrollTop = point.scrollTop;
          const row = content.querySelector<HTMLButtonElement>(`[data-meeting-row="${CSS.escape(point.key)}"]`);
          if (row) {
            row.focus({ preventScroll: true });
            return;
          }
        }
        heading.focus({ preventScroll: true });
      });
    }),
    library: () => data.meetings.filter(item => item.id !== state?.recording?.id && !state?.held?.some(other => other.id === item.id)),
    openOther: id => void openMeeting(id),
    backLabel: () => cameFrom.kind === "search" ? "libBackToResults" : cameFrom.kind === "tasks" ? "libBackToTasks" : "docBack",
    changed: () => void reload().catch(() => {}),
    recording: () => state?.recording ?? null,
    gone: () => {
      void reload().then(() => go(cameFrom.kind === "meeting" ? { kind: "dashboard" } : cameFrom));
    },
  });
  const main = h("div", { class: "lib-main" }, sheet, host.live.root, doc.root);
  // The edge between the column and the main area: a drag, a double click (back to the first width) or the arrow keys
  // set the width of the column, within limits, and it is kept. Only the width is stored, never content.
  const resizer = h("div", {
    class: "lib-resizer", role: "separator", tabindex: "0", "aria-orientation": "vertical", "aria-controls": "lib-column",
    "aria-valuemin": String(COLUMN.min), "aria-valuemax": String(COLUMN.max),
  });
  // The toggle comes first: it is the first thing on the left of the view, so the keyboard meets it first.
  const root = h("div", { class: "lib" }, toggleBox, column, resizer, main, lockScreen);
  let columnWidth: number = stored<number>(STORE.width, COLUMN.fallback);
  /** The width the column can have now: the limits, and room for the main area in a small window. */
  function fit(width: number): number {
    const room = root.clientWidth > 0 ? root.clientWidth - MAIN_ROOM : COLUMN.max;
    return Math.round(Math.max(COLUMN.min, Math.min(COLUMN.max, room, Number.isFinite(width) ? width : COLUMN.fallback)));
  }
  function drawWidth(): void {
    const shown = fit(columnWidth);
    root.style.setProperty("--lib-column-width", `${shown}px`);
    resizer.setAttribute("aria-valuenow", String(shown));
  }
  function setWidth(width: number, keep: boolean): void {
    columnWidth = fit(width);
    drawWidth();
    if (keep) store(STORE.width, columnWidth);
  }
  resizer.addEventListener("pointerdown", event => {
    if (event.button !== 0) return;
    event.preventDefault();
    resizer.setPointerCapture(event.pointerId);
    const startX = event.clientX;
    const start = fit(columnWidth);
    // While the edge follows the pointer, the grid does not animate: the column must stay under the finger.
    root.toggleAttribute("data-resizing", true);
    const move = (moved: PointerEvent): void => setWidth(start + moved.clientX - startX, false);
    const end = (): void => {
      root.removeAttribute("data-resizing");
      resizer.removeEventListener("pointermove", move);
      store(STORE.width, columnWidth);
    };
    resizer.addEventListener("pointermove", move);
    resizer.addEventListener("pointerup", end, { once: true });
    resizer.addEventListener("pointercancel", end, { once: true });
  });
  resizer.addEventListener("dblclick", () => setWidth(COLUMN.fallback, true));
  resizer.addEventListener("keydown", event => {
    const by: Record<string, number> = { ArrowLeft: -COLUMN.step, ArrowRight: COLUMN.step };
    if (event.key in by) setWidth(fit(columnWidth) + by[event.key], true);
    else if (event.key === "Home") setWidth(COLUMN.min, true);
    else if (event.key === "End") setWidth(COLUMN.max, true);
    else return;
    event.preventDefault();
  });
  new ResizeObserver(drawWidth).observe(root);
  drawWidth();
  track(() => resizer.setAttribute("aria-label", t("libColumnResize")));

  /** Opens or closes the left column: the grid animates it (`--motion-move`), and a closed column takes no focus. */
  function drawColumnState(): void {
    root.toggleAttribute("data-collapsed", !columnOpen);
    column.inert = !columnOpen || view.kind === "live";
    // The toggle steps aside only while a recording takes the whole width or the vault is locked.
    const shown = view.kind !== "live" && lock === null;
    toggleBox.toggleAttribute("data-open", shown);
    toggleBox.inert = !shown;
    columnToggle.setAttribute("aria-expanded", String(columnOpen));
    columnControl.setLabel(t(columnOpen ? "libColumnClose" : "libColumnOpen"));
  }
  for (const button of [columnToggle]) {
    button.addEventListener("click", () => {
      columnOpen = !columnOpen;
      store(STORE.column, columnOpen);
      drawColumnState();
    });
  }
  track(drawColumnState);

  // The first thing a person sees with no meeting: what happens. Record is in the header of the view, and the body names it.
  const emptyState = emptyStateView({
    icon: "mic", title: bind(h("h2"), "meetingsEmptyTitle"), text: bind(h("p", { class: "setting-note" }), "meetingsEmptyBody")
  });

  function go(next: View, done?: () => void): void {
    const token = ++opening;
    const apply = () => {
      if (token !== opening) return;
      showView(next);
      done?.();
    };
    if (view.kind === "meeting" && doc.id() !== null) {
      void doc.close().then(closed => { if (closed) apply(); }).catch(host.fail);
    } else if (view.kind !== "live" && next.kind !== "live" && (view.kind === "tasks") !== (next.kind === "tasks")) {
      fadeThrough(content, apply);
    } else apply();
  }

  function showView(next: View): void {
    if (next.kind === "search") {
      view = next;
    } else {
      if (query || filtering()) {
        query = "";
        filter = {};
        input.value = "";
        setHidden(clear, true);
        searchSeq += 1;
        answer = undefined;
        drawFilters();
      }
      view = next;
      if (next.kind === "tasks") filterDisclosure.set(false);
    }
    render();
    markCurrent();
  }

  async function openMeeting(id: string, line?: number, tab?: MeetingDocumentTab, from?: string): Promise<void> {
    // The meeting that runs has no document yet: "En curso" shows it.
    if (!host.remote && state?.recording?.id === id) {
      go({ kind: "live" });
      return;
    }
    const token = ++opening;
    if (view.kind === "tasks") await taskOps.flushWrites();
    if (doc.id() !== null && !await doc.canLeave()) return;
    if (token !== opening) return;
    if (view.kind !== "meeting") {
      cameFrom = view;
      returnPoint = from === undefined ? undefined : { key: from, scrollTop: main.scrollTop };
    }
    view = { kind: "meeting", id };
    render();
    markCurrent();
    try {
      await doc.open(id, tab, () => token === opening);
      if (token !== opening) return;
      if (line !== undefined) doc.reveal(line);
      else doc.focus();
    } catch (error) {
      if (token !== opening) return;
      if (lockedBy(error)) {
        await forget();
        render();
      } else {
        host.fail(error);
        go({ kind: "dashboard" });
      }
    }
  }

  // The rows of lists: a meeting, with its time, length and people on a line under its title.
  function meetingRow(item: MeetingItem): HTMLElement {
    const folder = data.folders.find(known => known.id === item.folder);
    const title = meetingTitle(item, t);
    const waiting = item.unnamed === 1 ? t("libUnnamedOne")
      : item.unnamed > 1 ? fill(t("libUnnamedMany"), { n: item.unnamed }) : t("libWaitingTip");
    const mark = (glyph: string, key: string, className: string) => h("span", {
      class: className, "data-tip": key, role: "img", "aria-label": key,
    }, icon(glyph));
    const row = h("button", { type: "button", class: "lib-row lib-table-row", "data-meeting-row": item.id },
      h("span", { class: "lib-table-title" },
        icon(item.seconds > 0 ? "file-audio" : "file-text"), h("span", { class: "lib-name", title }, title),
        (host.remote ? item.favorite : isMeetingFavorite(item.id)) && mark("star", t("libFavoriteMeetings"), "lib-favorite-star"),
        Boolean(item.suggestedTitle) && mark("sparkles", t("libTitleSuggested"), "lib-suggested"),
        item.waiting && mark("circle", waiting, "lib-table-pending")),
      h("span", {}, folder ? h("span", { class: "lib-folder-tag", style: `--folder-color: ${tagColor(folder.id)}`, title: folder.name }, folder.name) : h("span", { class: "lib-inbox-tag" }, icon("inbox"), h("span", { class: "lib-name" }, t("libInbox")))),
      h("span", {}, formatRecent(item.startedAt, host.language(), { today: t("homeToday"), yesterday: t("homeYesterday") })),
      h("span", {}, formatMeetingLength(item.seconds)));
    row.addEventListener("click", () => void openMeeting(item.id, undefined, undefined, item.id));
    if (editable) {
      dragger(row, { kind: "meeting", id: item.id }, item.title);
      withContextMenu(row, { label: () => title, choices: () => meetingChoices(item), refreshIcons: host.refreshIcons, fail: host.fail });
    }
    if (!editable) return row;
    // The same choices as the secondary click, from a More button that shows on the row under the pointer or the focus,
    // so a person who never right-clicks still finds Delete. It sits beside the row button, never inside it.
    const more = moreMenu({
      label: fill(t("libMeetingMore"), { meeting: title }), class: "lib-row-more",
      choices: () => meetingChoices(item), refreshIcons: () => host.refreshIcons(), fail: error => host.fail(error),
    });
    return h("div", { class: "lib-table-line" }, row, more.root);
  }

  function meetingTable(items: MeetingItem[]): HTMLElement[] {
    const inView = items.filter(item => !favoritesOnly || (host.remote ? item.favorite : isMeetingFavorite(item.id)))
      .sort((a, b) => (newestFirst ? b.startedAt - a.startedAt : a.startedAt - b.startedAt));
    if (inView.length === 0) return [h("p", { class: "lib-hint lib-table-empty" }, t(favoritesOnly ? "libNoFavorites" : "libNone"))];
    const date = h("button", { type: "button", class: "lib-sort-date", "aria-label": t(newestFirst ? "libSortOldest" : "libSortNewest") },
      icon("calendar-days"), t("docDate"), icon(newestFirst ? "chevron-down" : "chevron-up"));
    date.addEventListener("click", () => {
      newestFirst = !newestFirst;
      render();
      content.querySelector<HTMLButtonElement>(".lib-sort-date")?.focus({ preventScroll: true });
    });
    return [
      h("div", { class: "lib-table-head lib-table-row" }, h("span", {}, icon("file-text"), t("libMeetingColumn")),
        h("span", {}, icon("folder"), t("docFolder")), date, h("span", {}, icon("clock-3"), t("libDurationColumn"))),
      h("div", { class: "lib-rows lib-table" }, ...inView.map(meetingRow)),
    ];
  }


  function showTasks(): void {
    resetTaskFilters();
    go({ kind: "tasks" });
  }

  /** A folder id plus every nested subfolder under it, guarding against cycles. */
  function folderBranch(rootId: string): Set<string> {
    const ids = new Set<string>([rootId]);
    let grew = true;
    while (grew) {
      grew = false;
      for (const folder of data.folders) {
        if (folder.parent !== null && ids.has(folder.parent) && !ids.has(folder.id)) {
          ids.add(folder.id);
          grew = true;
        }
      }
    }
    return ids;
  }

  function scopeLabel(scope: View): string {
    if (scope.kind === "folder") return data.folders.find(folder => folder.id === scope.id)?.name ?? t("meetings");
    if (scope.kind === "tag") return `#${scope.tag}`;
    return scope.kind === "inbox" ? t("libInbox") : t("meetings");
  }

  function drawSearchScope(): void {
    const inSearch = view.kind === "search";
    const searchScope = inSearch ? previousScope : view;
    const chips = Object.entries(filter).flatMap(([name, value]) => {
      if (value === undefined || value === "") return [];
      const key = name as keyof MeetingFilter;
      const labels = { folder: "libFilterFolder", tag: "libFilterTag", person: "libFilterPerson", from: "libFilterFrom", to: "libFilterTo" } as const;
      const text = key === "folder" ? value === INBOX ? t("libInbox") : data.folders.find(folder => folder.id === value)?.name ?? value
        : typeof value === "number" ? formatShortDay(value, host.language()) : value;
      const label = `${t(labels[key])} · ${text}`;
      const chip = h("button", { type: "button", class: "lib-scope-chip", "aria-label": `${t("libFilterClear")} · ${label}` }, label, icon("x"));
      chip.addEventListener("click", () => {
        delete filter[key];
        drawFilters();
        changedSearch(true);
        funnel.focus({ preventScroll: true });
      });
      return chip;
    });
    const scoped = inSearch && (searchScope.kind === "folder" || searchScope.kind === "inbox" || searchScope.kind === "tag");
    const everywhere = scoped ? h("button", { type: "button", class: "lib-scope-chip" }, t("libSearchEverywhere"), icon("arrow-right")) : undefined;
    if (everywhere) everywhere.addEventListener("click", () => {
      previousScope = { kind: "dashboard" };
      changedSearch(true);
      input.focus();
    });
    searchModes.replaceChildren(
      ...(inSearch ? [h("span", { class: "lib-scope-description" }, scoped ? scopeLabel(searchScope) : t("libSearchEverywhere"))] : []),
      ...chips, ...(everywhere ? [everywhere] : []));
    setHidden(searchModes, !inSearch && chips.length === 0);
  }

  function results(): HTMLElement[] {
    const embedding = state?.models.embedding;
    const notes: HTMLElement[] = [];
    if (answer && query.trim() !== "" && !answer.meaning && embedding && embedding.status !== "ready") {
      const downloading = embedding.status === "downloading";
      const words = downloading
        ? fill(t("meetingsModelProgress"), { percent: Math.floor(100 * embedding.done / Math.max(1, embedding.bytes)) })
        : fill(t("libWordsOnly"), { size: formatBytes(embedding.bytes, host.language()) });
      const getControl = iconButton({ icon: "download", label: t("meetingsDownload") });
      const get = getControl.button;
      const getTip = getControl.root;
      setHidden(getTip, downloading);
      get.disabled = !editable;
      get.addEventListener("click", () => {
        desktop.downloadMeetingModel("embedding").then(() => poll()).catch(host.fail);
      });
      notes.push(notice({ icon: "info", text: words, action: getTip }));
    } else if (answer && answer.pending > 0 && query.trim() !== "") {
      notes.push(notice({ icon: "loader-circle", text: fill(t("libIndexing"), { n: answer.pending }) }));
    }
    // Nothing found says so and what to try, as every empty place does; while the search runs it only says that it runs.
    const nothing = () => emptyStateView({ icon: "search", title: t("libNoResults"), text: t("libNoResultsHint") });
    if (!answer || searching) {
      return [...notes, searching ? h("p", { class: "lib-hint", role: "status" }, t("libSearching")) : nothing()];
    }
    const hits = answer.hits.filter(hit => !favoritesOnly || (host.remote ? hit.item.favorite : isMeetingFavorite(hit.item.id)));
    if (hits.length === 0) return [...notes, nothing()];
    const kinds = { title: ["type", "libMeetingColumn"], properties: ["tag", "docProperties"], summary: ["list-checks", "docSummary"],
      notes: ["notebook-pen", "docNotes"], transcript: ["message-square-text", "docTranscript"] } as const;
    const locale = host.language();
    return [
      ...notes,
      h("p", { class: "lib-count-line", role: "status" }, hits.length === 1 ? t("libOneResult") : fill(t("libResults"), { n: hits.length })),
      h("div", { class: "lib-rows lib-results" }, ...hits.map(hit => {
        const [glyph, place] = kinds[hit.kind];
        const meaning = hit.meaning ? h("span", { class: "lib-meaning", "data-tip": t("libByMeaning"), tabindex: "0", role: "img", "aria-label": t("libByMeaning") }, icon("sparkles")) : false;
        const row = h("button", { type: "button", class: "lib-row lib-hit", "data-meeting-row": hit.item.id }, icon(glyph),
          h("span", { class: "lib-row-text" },
            h("span", { class: "lib-row-title" }, meetingTitle(hit.item, t), h("span", { class: "lib-row-when" }, ` · ${formatShortDay(hit.item.startedAt, locale)} ${formatHourMinute(hit.item.startedAt, locale)}`)),
            hit.snippet ? h("span", { class: "lib-snippet" }, hit.snippet) : false),
          h("span", { class: "lib-hit-kind" }, t(place)), meaning || undefined);
        row.addEventListener("click", () => void openMeeting(hit.item.id, hit.segment ?? undefined, hit.kind === "notes" ? "notes" : undefined, hit.item.id));
        return row;
      })),
    ];
  }

  /** Draws the main area for the view and the state of the vault. */
  function render(): void {
    const shown = lock !== null;
    drawRunning();
    root.toggleAttribute("data-locked", shown);
    // The live view brings its own panes of glass, so the main area drops its own while it shows.
    root.toggleAttribute("data-live", !shown && view.kind === "live");
    root.toggleAttribute("data-doc", !shown && view.kind === "meeting");
    drawColumnState();
    homeControl.button.toggleAttribute("data-current", !shown && view.kind === "dashboard" && !favoritesOnly);
    // The lock screen and the library never take room together: the one that goes fades out before the other comes in.
    only([lockScreen, column, main], shown ? [lockScreen] : [column, main]);
    only([sheet, host.live.root, doc.root], shown ? [] : view.kind === "live" ? [host.live.root] : view.kind === "meeting" ? [doc.root] : [sheet]);
    if (shown) {
      const touch = state?.vault.biometrics === true;
      setText(lockBody as HTMLElement, t(host.remote ? "libLockedRemote" : lock === "recover" ? "libRecoverBody" : touch ? "libLockedBody" : "libLockedBodyPassword"));
      setText(unlockWord, t(touch ? "libUnlockTouchId" : "libUnlock"));
      setText(lockTitle, t(lock === "recover" ? "libRecoverTitle" : "libLockedTitle"));
      only([unlock, phrase, recover], host.remote ? [] : lock === "recover" ? [phrase, recover] : [unlock]);
      return;
    }
    if (view.kind !== "meeting" && view.kind !== "live") {
      // With no meeting, the dashboard of empty weeks gives way to one block: what happens, and the action that starts it.
      const nothing = loaded && data.meetings.length === 0 && view.kind === "dashboard";
      const tasks = view.kind === "tasks";
      const scope = view.kind === "search" ? previousScope : view;
      const glyph = scope.kind === "folder" ? "folder" : scope.kind === "inbox" ? "inbox" : scope.kind === "tag" ? "tag" : "audio-lines";
      const nextTitle = scopeLabel(scope);
      const drawTitle = () => {
        if (pageIcon.dataset.icon !== glyph) {
          pageIcon.dataset.icon = glyph;
          pageIcon.replaceChildren(icon(glyph));
        }
        setText(heading, nextTitle);
        host.refreshIcons();
      };
      if (lastHeadingTitle === undefined) {
        lastHeadingTitle = nextTitle;
        lastHeadingGlyph = glyph;
        drawTitle();
      } else if (nextTitle !== lastHeadingTitle || glyph !== lastHeadingGlyph) {
        lastHeadingTitle = nextTitle;
        lastHeadingGlyph = glyph;
        fadeThrough(titleGroup, drawTitle);
      }
      searchDisclosure.set(!tasks && !nothing);
      taskOps.filters.set(tasks);
      hideNow(recordButton, host.remote);
      hideNow(reorganizeControl.root, host.remote || data.meetings.length === 0);
      recordButton.disabled = state?.supported === false || state?.vault.damaged === true;
      const recordLabel = recordButton.querySelector<HTMLElement>("[data-text]");
      if (recordLabel) setText(recordLabel, t(state?.recording ? "libReturnLive" : "meetingsRecord"));
      setAttribute(allTab, "aria-pressed", String(!tasks && !favoritesOnly));
      setAttribute(favoritesTab, "aria-pressed", String(!tasks && favoritesOnly));
      setAttribute(tasksTab, "aria-pressed", String(tasks));
      filterBox.root.inert = tasks || !filterBox.root.hasAttribute("data-open");
      drawSearchScope();
      const child = tasks ? taskList()
        : view.kind === "search" ? results()
        : nothing ? [emptyState]
        : view.kind === "inbox" ? meetingTable(data.meetings.filter(item => item.folder === null))
        : view.kind === "folder" ? (() => {
          const branch = folderBranch((view as { id: string }).id);
          return meetingTable(data.meetings.filter(item => item.folder !== null && branch.has(item.folder)));
        })()
        : view.kind === "tag" ? meetingTable(data.meetings.filter(item => item.tags.includes((view as { tag: string }).tag)))
        : meetingTable(data.meetings);
      content.replaceChildren(...child);
      host.refreshIcons();
    }
    void host.live.show(!host.remote && view.kind === "live").catch(host.fail);
  }

  // --- Reading the vault -----------------------------------------------------------------------------------------------

  /** Says whether the error is the vault that is locked (or its key missing), and shows the screen for it. */
  function lockedBy(error: unknown): boolean {
    if (error !== "meetingsLocked" && error !== "vaultKeyMissing") return false;
    lock = error === "vaultKeyMissing" ? "recover" : "locked";
    return true;
  }

  function reportFailure(error: unknown): void {
    if (lockedBy(error)) void forget().then(render);
    else host.fail(error);
  }

  /** What the last full draw showed, so a reload with nothing new draws nothing. */
  let lastShown = "";
  async function reload(): Promise<void> {
    if (state && !state.vault.exists) {
      data = { meetings: [], folders: [], tags: [] };
      loaded = true;
      lock = null;
      drawColumn();
      drawFilters();
      render();
      return;
    }
    let next: typeof data;
    const readAt = host.remote ? vaultEpoch : meetingGeneration();
    try {
      next = await desktop.listMeetings();
    } catch (error) {
      if (lockedBy(error)) {
        await forget();
        render();
        return;
      }
      throw error;
    }
    // The library comes back on screen after every visit to Settings. With the same meetings, the same view and the
    // same language, nothing changes, so nothing is drawn again: a full redraw blocks the page for a moment and
    // stutters the motion of the header.
    const shown = JSON.stringify([next, view, document.documentElement.lang]);
    const same = loaded && lock === null && shown === lastShown;
    if (readAt !== (host.remote ? vaultEpoch : meetingGeneration())) return;
    const foldersChanged = !loaded || JSON.stringify(next.folders) !== JSON.stringify(data.folders);
    data = next;
    // A direct link can finish loading the document before its folder names arrive.
    if (foldersChanged && doc.id() !== null) doc.foldersChanged();
    lock = null;
    loaded = true;
    if (view.kind === "folder" && !data.folders.some(folder => folder.id === (view as { id: string }).id)) view = { kind: "inbox" };
    if (view.kind === "tag" && !data.tags.includes((view as { tag: string }).tag)) view = { kind: "dashboard" };
    lastShown = JSON.stringify([data, view, document.documentElement.lang]);
    if (!host.remote) syncMeetingFavorites(next.meetings, readAt);
    if (same) return;
    drawColumn();
    drawFilters();
    render();
  }

  /** The vault locked: nothing of a meeting stays on the page. */
  async function forget(): Promise<void> {
    vaultEpoch += 1;
    host.onLocked?.();
    hideNow(main, true);
    hideNow(column, true);
    data = { meetings: [], folders: [], tags: [] };
    taskOps.clearDrafts();
    resetTaskFilters();
    setText(taskCount, "");
    folderOps.clearUndo();
    editing = undefined;
    cameFrom = previousScope = { kind: "dashboard" };
    returnPoint = undefined;
    if (!host.remote) clearMeetingFavorites();
    lastShown = "";
    answer = undefined;
    searching = false;
    searchSeq += 1;
    window.clearTimeout(searchTimer);
    query = "";
    filter = {};
    input.value = "";
    view = { kind: "dashboard" };
    opening += 1;
    content.replaceChildren();
    foldersBox.replaceChildren();
    tagsBox.replaceChildren();
    filterPanel.replaceChildren();
    searchModes.replaceChildren();
    setText(heading, "");
    lastHeadingTitle = undefined;
    filterDisclosure.set(false);
    await doc.close(true).catch(() => {});
  }

  const onScreen = () => root.offsetParent !== null && !document.hidden;
  let polling = false;

  /** Reads the state of the vault and the models while the library shows: a lock closes the page, an unlock opens it. */
  async function poll(): Promise<void> {
    if (polling || host.remote) return;
    polling = true;
    try {
      state = await desktop.getMeetingsState();
      const wasLocked = lock !== null;
      if (state.vault.exists && state.vault.locked) {
        if (!wasLocked) {
          lock = "locked";
          await forget();
          render();
        }
      } else if (wasLocked && lock === "locked" && !state.vault.locked) {
        await reload();
      }
      drawRunning();
      if (view.kind === "search" && answer && !answer.meaning && state.models.embedding.status === "downloading") render();
    } catch {
      // The next poll reads again.
    } finally {
      polling = false;
    }
  }
  window.setInterval(() => {
    if (onScreen()) void poll();
  }, POLL_MS);

  /** Shows the library for the state of the vault: the unlock screen, or the meetings. Reads the vault only while the library shows. */
  async function refreshLibrary(): Promise<void> {
    stale = false;
    if (!host.remote) state = await desktop.getMeetingsState();
    if (state && state.vault.exists && state.vault.locked) {
      lock = "locked";
      await forget();
      render();
      return;
    }
    await reload();
  }

  // The vault is read when the library comes on screen, not while the app starts: reading it can ask for Touch ID.
  let visible = false;
  let stale = true;
  new IntersectionObserver(entries => {
    visible = entries.some(entry => entry.isIntersecting);
    if (visible) refreshLibrary().catch(host.fail);
  }).observe(root);

  const api = {
    root,
    lockNow: lockVault,
    /** The readiness and vault notices at the top of the library. */
    notices,
    /** Where the preparation strip of Meetings sits, under the header of the library. */
    banner,
    /** Leaves the live view for the library while the recording goes on; "En curso" at the top of the column leads back. */
    leaveLive(): void {
      if (view.kind === "live") go({ kind: "dashboard" });
    },
    /** The state of the tool, read by the Meetings view: a recording that starts shows "En curso", and one that ends shows its meeting. */
    async state(next: MeetingsState): Promise<void> {
      const was = recording;
      state = next;
      if (next.vault.exists && next.vault.locked) {
        if (lock === null) {
          lock = "locked";
          await forget();
          render();
        }
        return;
      }
      if (lock === "locked" && !next.vault.locked && visible) await reload();
      recording = !!next.recording && !host.remote;
      drawRunning();
      setHidden(liveItem, !recording);
      if (recording && !was) go({ kind: "live" });
      if (!recording && was) {
        if (view.kind === "live") go({ kind: "dashboard" });
        stale = true;
      }
      if (visible && stale) await refreshLibrary().catch(host.fail);
    },
    /** Opens a meeting by its id: the one that runs shows live, any other as a document. */
    async open(id: string, line?: number, tab?: MeetingDocumentTab): Promise<void> {
      if (state?.recording?.id === id && !host.remote) go({ kind: "live" });
      else await openMeeting(id, line, tab);
    },
    showLibrary(): void { go({ kind: "dashboard" }); },
    showTasks,
    summariesChanged: () => doc.summariesChanged(),
    retranslate(): void {
      retranslate();
      doc.retranslate();
      manage.retranslate();
      reorganize.retranslate();
      host.live.retranslate();
      drawColumn();
      drawFilters();
      render();
    },
    /** Saves what the person wrote and closes the document: the view changes or the window hides. */
    async leave(): Promise<void> {
      await doc.flush();
    },
  };
  onMeetingFavoritesChanged(() => {
    if (view.kind !== "meeting" && view.kind !== "live" && lock === null) render();
  });
  drawColumn();
  drawFilters();
  render();
  return api;
}
