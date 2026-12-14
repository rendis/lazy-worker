import "./meeting-library.css";
import {
  desktop, type MeetingFilter, type MeetingFolder, type MeetingItem, type MeetingLibrary, type MeetingTask, type MeetingsSettings, type MeetingsState, type SearchAnswer,
} from "../bridge/desktop";
import { collapse, fill, h, icon, labels, mountDisclosure, setAttribute, setCollapse, setText } from "../ui/dom";
import { saveMeetingTask } from "../bridge/meeting-task";
import { formatBytes } from "../bridge/files";
import { clearMeetingFavorites, isMeetingFavorite, meetingGeneration, onMeetingFavoritesChanged, syncMeetingFavorites, toggleMeetingFavorite } from "../bridge/meeting-favorites";
import { mountMeetingDocument, type MeetingDocumentTab } from "./meeting-document";
import { messages, type Language, type Message } from "../i18n/messages";
import { formatDay, formatHourMinute, formatMeetingLength, formatRecent, formatShortDay } from "../ui/time";
import { meetingTitle } from "./meeting-live";
import { moreMenu, withContextMenu, type MenuChoice } from "../ui/menus";
import { actionButton, countBadge, emptyState as emptyStateView, iconButton, notice, searchField, selectField, textField } from "../ui/ui";
import { fadeThrough, hideNow, only, setHidden } from "../ui/motion";
import { askPermission } from "../ui/permission";
import { afterReveal } from "./meeting-navigation";

/**
 * The library of the Meetings section (storytelling section 4, mockup 05), like the explorer of Obsidian: a column with the
 * meeting that runs ("En curso"), "Recientes" (the meetings that are not filed), the person's folders, and their tags; one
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
  | { kind: "recent" }
  | { kind: "tasks" }
  | { kind: "folder"; id: string }
  | { kind: "tag"; tag: string }
  | { kind: "search" }
  | { kind: "meeting"; id: string }
  | { kind: "live" };

const STORE = { open: "lazy-worker-meetings-open", sort: "lazy-worker-meetings-sort", column: "lazy-worker-meetings-column", width: "lazy-worker-meetings-column-width" };
/** Pixels of the side column: what a drag may give it, its first width, and one arrow key. The main area keeps `MAIN_ROOM`. */
const COLUMN = { min: 220, max: 420, fallback: 260, step: 16 } as const;
const MAIN_ROOM = 420;
const POLL_MS = 3000;
const SEARCH_DELAY = 250;
const DRAG_PIXELS = 5;

function stored<T>(key: string, fallback: T): T {
  try {
    const value = localStorage.getItem(key);
    return value === null ? fallback : (JSON.parse(value) as T);
  } catch {
    return fallback;
  }
}

function store(key: string, value: unknown): void {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // The view only forgets this choice.
  }
}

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

function newId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(8));
  return `f-${[...bytes].map(byte => byte.toString(16).padStart(2, "0")).join("")}`;
}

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
  let favoritesOnly = false;
  let newestFirst = true;
  let previousScope: View = { kind: "dashboard" };
  let returnPoint: { key: string; scrollTop: number } | undefined;
  let opening = 0;
  let vaultEpoch = 0;
  let taskWrites = Promise.resolve();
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
  const newFolder = newFolderControl.button;
  const sortButton = sortControl.button;
  const lockNow = lockControl.button;
  const tip = (control: { root: HTMLElement; setLabel(text: string): void }, key: Message) => {
    track(() => control.setLabel(t(key)));
    return control.root;
  };
  const tools = h("div", { class: "lib-tools" }, editable ? tip(newFolderControl, "libNewFolder") : false, tip(sortControl, "libSortDate"), editable ? tip(lockControl, "libLockNow") : false);
  const liveItem = h("button", { type: "button", class: "lib-item lib-live", hidden: true }, h("span", { class: "live-dot", "aria-hidden": "true" }), bind(h("span"), "libInProgress"));
  const recentItem = h("button", { type: "button", class: "lib-item", "data-drop": "unfiled" }, icon("clock"), bind(h("span"), "libRecent"), countBadge());
  const foldersHead = h("h3", { class: "lib-head", "data-drop": "root" }, bind(h("span"), "libFolders"));
  const foldersBox = h("div", { class: "lib-tree", role: "tree" });
  const tagsBox = h("div", { class: "lib-tags" });
  const tagsHead = bind(h("h3", { class: "lib-head" }), "libTags");
  // What the column is told about the vault or the summaries: `meetings.ts` puts its notices here, in the pane they concern.
  const notices = h("div", { class: "lib-notices" });
  const column = h("aside", { class: "lib-column", id: "lib-column" }, tools, notices,
    h("nav", { class: "lib-nav", "aria-label": t("meetings") }, liveItem, recentItem, foldersHead, foldersBox, tagsHead, tagsBox));
  track(() => column.querySelector("nav")!.setAttribute("aria-label", t("meetings")));

  liveItem.addEventListener("click", () => go({ kind: "live" }));
  recentItem.addEventListener("click", () => go({ kind: "recent" }));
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
    root.inert = doc.top.inert = true;
    try {
      if (!await doc.canLeave()) return;
      await taskWrites;
      if (lock !== null || (!discardDrafts && host.beforeLock && !await host.beforeLock())) return;
      if (lock !== null) return;
      await desktop.lockMeetings();
      lock = "locked";
      await forget();
      render();
    } finally {
      root.inert = doc.top.inert = false;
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
          glyph: "upload", label: t("docExport"), question: t("docExportAsk"),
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
          glyph: "trash-2", label: t("docDelete"), question: t("docDeleteAsk"), danger: true, rule: true,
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

  function folderNode(folder: MeetingFolder, depth: number): HTMLElement {
    const children = data.folders.filter(other => other.parent === folder.id).sort(byName);
    const meetings = data.meetings.filter(item => item.folder === folder.id);
    const isOpen = open.has(folder.id) || (editing?.kind === "new" && editing.parent === folder.id);
    const toggle = h("button", { type: "button", class: "lib-folder", role: "treeitem", "aria-expanded": String(isOpen), "data-folder": folder.id },
      icon("chevron-right"), icon("folder"), h("span", { class: "lib-name" }, folder.name));
    toggle.title = folder.name;
    toggle.addEventListener("click", () => {
      if (open.has(folder.id)) open.delete(folder.id);
      else open.add(folder.id);
      store(STORE.open, [...open]);
      setAttribute(toggle, "aria-expanded", String(open.has(folder.id)));
      setCollapse(box.root, open.has(folder.id));
      go({ kind: "folder", id: folder.id });
    });
    // A folder row keeps only its name: a secondary click (or the menu key) opens its actions, as in the Finder.
    if (editable) withContextMenu(toggle, {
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
        { glyph: "trash-2", label: t("libDeleteFolder"), question: t("libDeleteFolderAsk"), danger: true, run: () => removeFolder(folder.id) },
      ],
    });
    const head = editing?.kind === "rename" && editing.id === folder.id
      ? nameInput(folder.name, name => renameFolder(folder.id, name))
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
    setText(recentItem.querySelector<HTMLElement>(".count-badge")!, String(data.meetings.filter(item => item.folder === null).length || ""));
    const pending = data.meetings.reduce((sum, item) => sum + item.tasks.filter(task => !task.done).length, 0);
    setText(taskCount, String(pending || ""));
    setHidden(liveItem, !recording);
    setAttribute(sortButton, "aria-pressed", String(sort === "date"));
    sortControl.setLabel(t(sort === "date" ? "libSortFolders" : "libSortDate"));
    setHidden(lockNow, !host.settings().requireTouchId);
    const head = foldersHead.querySelector<HTMLElement>("span")!;
    setText(head, t(sort === "date" ? "libByDate" : "libFolders"));
    if (sort === "date") {
      foldersBox.replaceChildren(...dateGroups(data.meetings).flatMap(group => [h("h4", { class: "lib-subhead" }, group.title), ...group.items.map(leaf)]));
    } else {
      const top = data.folders.filter(folder => folder.parent === null).sort(byName);
      foldersBox.replaceChildren(
        ...(editing?.kind === "new" && editing.parent === null ? [nameInput("", name => createFolder(name, null))] : []),
        ...top.map(folder => folderNode(folder, 0)),
        ...(top.length === 0 && !editing ? [h("p", { class: "lib-hint" }, t("libNoFolders"))] : []),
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
    mark(recentItem, view.kind === "recent");
    column.querySelectorAll<HTMLElement>("[data-folder]").forEach(node => mark(node, view.kind === "folder" && view.id === node.dataset.folder));
    column.querySelectorAll<HTMLElement>("[data-leaf]").forEach(node => mark(node, view.kind === "meeting" && view.id === node.dataset.leaf));
    column.querySelectorAll<HTMLElement>("[data-tag]").forEach(node => mark(node, view.kind === "tag" && view.tag === node.dataset.tag));
  }

  // --- Folders ---------------------------------------------------------------------------------------------------------

  /** The folders before the last change that Cmd+Z takes back (a new folder, a rename, a move), as in the Finder. */
  let undoFolders: MeetingFolder[] | undefined;

  /**
   * Saves the folders. The column shows them at once; a save that fails draws again what the vault holds, so a name the
   * person typed never stays on screen as if it were kept. `undoable` lets Cmd+Z take the change back.
   */
  async function saveFolders(folders: MeetingFolder[], undoable = false, focus?: string): Promise<void> {
    const before = data.folders;
    // The folder that was named or moved keeps the focus through each drawing, as a selection in the Finder does, so
    // Cmd+Z reaches the column.
    const refocus = () => {
      if (focus) foldersBox.querySelector<HTMLElement>(`[data-folder="${CSS.escape(focus)}"]`)?.focus({ preventScroll: true });
    };
    data = { ...data, folders };
    drawColumn();
    refocus();
    try {
      try {
        await desktop.saveMeetingFolders(folders);
      } catch (error) {
        if (error !== "meetingsLocked") throw error;
        // The person asked for a folder: the vault opens for it, as Grabar opens it, and is made on its first use, so a
        // first folder never ends in "locked" with nothing to open. A vault that exists asks the person, and what it
        // asks is explained first.
        const vault = (await desktop.getMeetingsState()).vault;
        if (vault.exists && host.settings().requireTouchId) {
          const go = await askPermission({
            glyph: "fingerprint", title: t("permVaultTitle"), why: t("permVaultWhy"),
            next: t(vault.biometrics ? "permVaultNextTouch" : "permVaultNextPassword"), action: t("permissionRequest"),
          });
          if (!go) {
            await reload();
            return;
          }
        }
        await desktop.unlockMeetings();
        await desktop.saveMeetingFolders(folders);
      }
      undoFolders = undoable ? before : undefined;
      await reload();
      refocus();
    } catch (error) {
      host.fail(error);
      data = { ...data, folders: before };
      lastShown = "";
      drawColumn();
      await reload().catch(() => {});
    }
  }

  // Cmd+Z (Ctrl+Z) in the column takes back the last folder change, while no field has the focus.
  column.addEventListener("keydown", event => {
    if (event.key.toLowerCase() !== "z" || !(event.metaKey || event.ctrlKey) || event.shiftKey || event.altKey) return;
    if ((event.target as Element).closest("input, textarea, [contenteditable=\"true\"]") || !undoFolders || !editable) return;
    event.preventDefault();
    const previous = undoFolders;
    undoFolders = undefined;
    void saveFolders(previous);
  });

  function createFolder(name: string, parent: string | null): void {
    const id = newId();
    if (parent) open.add(parent);
    open.add(id);
    store(STORE.open, [...open]);
    void saveFolders([...data.folders, { id, name, parent }], true, id);
  }

  function renameFolder(id: string, name: string): void {
    void saveFolders(data.folders.map(folder => (folder.id === id ? { ...folder, name } : folder)), true, id);
  }

  /** A folder and everything under it. */
  function within(id: string): Set<string> {
    const ids = new Set([id]);
    for (let grew = true; grew;) {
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

  function removeFolder(id: string): void {
    const gone = within(id);
    if (view.kind === "folder" && gone.has(view.id)) view = { kind: "recent" };
    void saveFolders(data.folders.filter(folder => !gone.has(folder.id)));
  }

  // --- Moving by dragging ----------------------------------------------------------------------------------------------

  type Drag = { kind: "meeting" | "folder"; id: string };
  let justDragged = false;
  column.addEventListener("click", event => {
    if (justDragged) {
      event.stopPropagation();
      event.preventDefault();
    }
  }, true);

  /** Makes `node` draggable with the pointer. A drag moves a meeting into a folder, or a folder under another. */
  function dragger(node: HTMLElement, what: Drag, label: string): void {
    node.addEventListener("pointerdown", down => {
      // A Control-click on a Mac is a secondary click: it opens the menu, never a drag.
      if (down.button !== 0 || down.ctrlKey) return;
      const from = { x: down.clientX, y: down.clientY };
      let ghost: HTMLElement | undefined;
      let over: HTMLElement | null = null;
      const target = (event: PointerEvent): HTMLElement | null => {
        const found = (document.elementFromPoint(event.clientX, event.clientY)?.closest("[data-drop]") ?? null) as HTMLElement | null;
        if (!found) return null;
        if (what.kind === "folder" && found.dataset.drop === "folder" && within(what.id).has(found.dataset.folderId!)) return null;
        if (what.kind === "folder" && found.dataset.drop === "unfiled") return null;
        return found;
      };
      const move = (event: PointerEvent) => {
        if (!ghost) {
          if (Math.hypot(event.clientX - from.x, event.clientY - from.y) < DRAG_PIXELS) return;
          ghost = h("div", { class: "lib-ghost", "aria-hidden": "true" }, icon(what.kind === "folder" ? "folder" : "file-text"), h("span", {}, label));
          document.body.append(ghost);
          host.refreshIcons();
          column.dataset.dragging = "";
        }
        ghost.style.transform = `translate(${event.clientX + 12}px, ${event.clientY + 8}px)`;
        const next = target(event);
        if (next !== over) {
          over?.removeAttribute("data-over");
          next?.setAttribute("data-over", "");
          over = next;
        }
      };
      const finish = (event: PointerEvent, drop: boolean) => {
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", up);
        window.removeEventListener("pointercancel", cancel);
        const dropped = ghost && drop ? target(event) : null;
        over?.removeAttribute("data-over");
        ghost?.remove();
        delete column.dataset.dragging;
        if (ghost) {
          justDragged = true;
          window.setTimeout(() => { justDragged = false; }, 0);
        }
        if (dropped) void dropOn(what, dropped);
      };
      const up = (event: PointerEvent) => finish(event, true);
      const cancel = (event: PointerEvent) => finish(event, false);
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", up);
      window.addEventListener("pointercancel", cancel);
    });
  }

  async function dropOn(what: Drag, place: HTMLElement): Promise<void> {
    const folder = place.dataset.drop === "folder" ? place.dataset.folderId! : null;
    if (what.kind === "meeting") {
      try {
        await desktop.updateMeeting(what.id, { folder: folder ?? "" });
        if (folder) {
          open.add(folder);
          store(STORE.open, [...open]);
        }
        await reload();
      } catch (error) {
        host.fail(error);
      }
      return;
    }
    if (folder) {
      open.add(folder);
      store(STORE.open, [...open]);
    }
    await saveFolders(data.folders.map(known => (known.id === what.id ? { ...known, parent: folder } : known)), true, what.id);
  }

  // --- Search and filters ----------------------------------------------------------------------------------------------

  const search = searchField({ placeholder: t("libSearchPlaceholder"), clearLabel: t("libClearQuery"), class: "lib-search" });
  const { input, clear } = search;
  const searchBox = search.root;
  track(() => search.setWords(t("libSearchPlaceholder"), t("libClearQuery")));
  const funnelControl = iconButton({ icon: "list-filter", label: t("libFilters"), class: "lib-funnel" });
  const funnel = funnelControl.button;
  funnel.append(bind(h("span", { class: "lib-filter-label" }), "libFilterAction"));
  // The filters unfold under the search box and push the list down; they fold back on the same button.
  const filterPanel = h("div", { class: "lib-filters", role: "group", "aria-label": t("libFilters") });
  const funnelTip = funnelControl.root;
  const filterBox = collapse(filterPanel);
  track(() => {
    funnelControl.setLabel(t("libFilters"));
    filterPanel.setAttribute("aria-label", t("libFilters"));
  });
  const filterDisclosure = mountDisclosure(funnel, filterBox.root);
  // The toggle of the left column is one button that never moves: it stands over the library, at the start of the
  // column's tools, which keep its room. Open or closed only its icon crossfades, so the pointer finds it where it
  // pressed it, and nothing of the sliding column passes under it.
  const columnIcons = h("span", { class: "lib-toggle-icons" }, icon("panel-left-close"), icon("panel-left-open"));
  const columnControl = iconButton({ icon: columnIcons, label: t("libColumnClose"), class: "lib-column-toggle", attributes: { "aria-controls": "lib-column" } });
  const columnToggle = columnControl.button;
  const toggleBox = h("div", { class: "lib-toggle" }, columnControl.root);
  tools.prepend(h("span", { class: "lib-toggle-room", "aria-hidden": "true" }));
  const searchRow = h("div", { class: "lib-search-row" }, searchBox);
  const find = h("div", { class: "lib-find" }, searchRow, filterBox.root);
  const searchToggle = iconButton({ icon: "search", label: t("libMeetingSearch") });
  const searchDisclosure = collapse(find);
  searchToggle.button.setAttribute("aria-controls", "meetings-find");
  find.id = "meetings-find";
  const finder = mountDisclosure(searchToggle.button, searchDisclosure.root, open => {
    if (open) afterReveal(input, () => input.focus());
    drawSearchScope();
  });
  track(() => {
    searchToggle.setLabel(t("libMeetingSearch"));
    input.setAttribute("aria-label", t("libMeetingSearch"));
  });

  const filtering = () => Object.values(filter).some(value => value !== undefined && value !== "");
  const effectiveFilter = (): MeetingFilter => {
    const scope = view.kind === "search" ? previousScope : view;
    return {
      ...(scope.kind === "folder" ? { folder: scope.id } : {}),
      ...(scope.kind === "tag" ? { tag: scope.tag } : {}),
      ...filter,
    };
  };

  function drawFilters(): void {
    const select = (key: Message, options: [string, string][], current: string | undefined, apply: (value: string | undefined) => void) => {
      const control = h("select", { "aria-label": t(key) }, h("option", { value: "" }, t("libFilterAny")), ...options.map(([value, name]) => h("option", { value }, name)));
      control.value = current ?? "";
      control.addEventListener("change", () => apply(control.value || undefined));
      return h("label", { class: "lib-filter" }, h("span", {}, t(key)), h("span", { class: "group-by-control" }, control, icon("chevron-down")));
    };
    const folderOptions: [string, string][] = [];
    const walk = (parent: string | null, depth: number) => {
      for (const folder of data.folders.filter(other => other.parent === parent).sort(byName)) {
        folderOptions.push([folder.id, `${" ".repeat(depth)}${folder.name}`]);
        walk(folder.id, depth + 1);
      }
    };
    walk(null, 0);
    const people = [...new Set(data.meetings.flatMap(item => item.people))].sort((a, b) => a.localeCompare(b, host.language()));
    const date = (key: Message, current: number | undefined, end: boolean, apply: (value: number | undefined) => void) => {
      const control = h("input", { type: "date", "aria-label": t(key) });
      if (current) control.value = new Date(current * 1000).toLocaleDateString("sv");
      control.addEventListener("change", () => {
        const [year, month, day] = control.value.split("-").map(Number);
        apply(control.value ? Math.floor(new Date(year, month - 1, day, end ? 23 : 0, end ? 59 : 0, end ? 59 : 0).getTime() / 1000) : undefined);
      });
      return h("label", { class: "lib-filter" }, h("span", {}, t(key)), control);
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
      funnel.toggleAttribute("data-active", filtering());
      reset.disabled = !filtering();
      changedSearch(true);
    };
    filterPanel.replaceChildren(
      select("libFilterFolder", folderOptions, filter.folder, folder => set({ folder })),
      select("libFilterTag", data.tags.map(tag => [tag, `#${tag}`]), filter.tag, tag => set({ tag })),
      select("libFilterPerson", people.map(person => [person, person]), filter.person, person => set({ person })),
      date("libFilterFrom", filter.from, false, from => set({ from })),
      date("libFilterTo", filter.to, true, to => set({ to })),
      reset,
    );
    funnel.toggleAttribute("data-active", filtering());
    host.refreshIcons();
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
  const head = h("div", { class: "lib-heading" }, pageIcon, h("div", { class: "lib-heading-line" }, heading, recordButton));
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
  tasksTab.addEventListener("click", () => {
    if (view.kind !== "tasks") showTasks();
  });
  const modes = h("div", { class: "lib-table-modes" }, allTab, favoritesTab, tasksTab);
  const toolsBar = h("div", { class: "lib-table-tools" }, modes, funnelTip, searchToggle.root);
  const taskSearch = searchField({ placeholder: t("libTaskSearch"), clearLabel: t("libClearQuery") });
  const taskStatus = bind(selectField({}), "libTaskStatus", "aria-label");
  for (const [value, label] of [["open", "libToDo"], ["done", "libCompleted"], ["all", "libAllTasks"]] as const) {
    taskStatus.append(bind(h("option", { value }), label));
  }
  const taskFilters = collapse(h("div", { class: "lib-task-filters" }, taskSearch.root,
    h("span", { class: "group-by-control" }, taskStatus, icon("chevron-down"))));
  track(() => taskSearch.setWords(t("libTaskSearch"), t("libClearQuery")));
  taskStatus.addEventListener("change", () => fadeThrough(content, render));
  taskSearch.input.addEventListener("input", () => {
    setHidden(taskSearch.clear, !taskSearch.input.value);
    fadeThrough(content, render);
  });
  function clearTaskSearch(): void {
    taskSearch.input.value = "";
    setHidden(taskSearch.clear, true);
    taskSearch.input.focus();
    fadeThrough(content, render);
  }
  taskSearch.clearButton.addEventListener("click", clearTaskSearch);
  taskSearch.input.addEventListener("keydown", event => {
    if (event.key === "Escape" && taskSearch.input.value) {
      event.stopPropagation();
      clearTaskSearch();
    }
  });
  const searchModes = h("div", { class: "lib-scope-filters" });
  const sheet = h("div", { class: "lib-sheet" }, head, notices, toolsBar, searchDisclosure.root, filterBox.root, searchModes, taskFilters.root, content);
  const doc = mountMeetingDocument({
    translate: t, language: host.language, refreshIcons: host.refreshIcons, fail: reportFailure, remote: host.remote,
    folders: () => data.folders, settings: host.settings, summaries: host.summaries,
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
  const root = h("div", { class: "lib" }, column, resizer, main, lockScreen, toggleBox);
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
      if (next.kind === "tasks") {
        filterDisclosure.set(false);
        finder.set(false);
      }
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
    if (view.kind === "tasks") await taskWrites;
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
      h("span", {}, folder ? h("span", { class: "lib-folder-tag", style: `--folder-color: ${tagColor(folder.id)}`, title: folder.name }, folder.name) : "—"),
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

  // Only edited forms survive list redraws. Their original task remains the baseline for conflict detection.
  const taskDrafts = new Map<string, { edit: HTMLButtonElement; form: HTMLElement }>();

  async function updateTask(
    item: MeetingItem, task: MeetingTask, index: number, patch: Partial<MeetingTask>, focus: "check" | "edit",
  ): Promise<void> {
    const epoch = vaultEpoch;
    const result = await saveMeetingTask(item.id, index, task, patch, () => epoch === vaultEpoch);
    if (epoch !== vaultEpoch) return;
    if (result === "conflict") {
      await reload();
      throw "libTaskConflict";
    }
    const key = `${item.id}:${index}`;
    if (focus === "edit") taskDrafts.delete(key);
    await reload();
    if (epoch !== vaultEpoch || view.kind !== "tasks") return;
    (content.querySelector<HTMLElement>(`[data-task-${focus}="${CSS.escape(key)}"]`) ?? heading).focus({ preventScroll: true });
  }

  function editTask(item: MeetingItem, task: MeetingTask, index: number, key: string) {
    const edit = h("button", { type: "button", class: "lib-task-title lib-task-edit", "data-task-edit": key,
      "aria-label": `${t("libTaskEdit")} · ${task.text}` }, h("span", {}, task.text), icon("pencil"));
    const name = textField({ attributes: { type: "text", value: task.text, maxlength: "600", required: true } });
    const owner = textField({ attributes: { type: "text", value: task.owner ?? "", maxlength: "100" } });
    const due = textField({ attributes: { type: "text", value: task.due ?? "", maxlength: "100" } });
    const field = (label: Message, input: HTMLElement) => h("label", { class: "lib-task-field" }, t(label), input);
    const save = actionButton({ icon: "check", label: t("save"), tone: "primary" });
    save.type = "submit";
    const cancel = actionButton({ icon: "x", label: t("cancel") });
    const fields = h("div", { class: "lib-task-edit-fields" }, field("docTaskText", name), field("docTaskOwner", owner), field("docTaskDue", due));
    const form = h("form", { class: "lib-task-form" }, fields, h("div", { class: "lib-task-edit-actions" }, cancel, save));
    const box = collapse(form);
    box.root.classList.add("lib-task-edit-box");
    const disclosure = mountDisclosure(edit, box.root, open => {
      if (open) name.focus({ preventScroll: true });
    });
    const editor = { edit, form: box.root };
    form.addEventListener("input", () => taskDrafts.set(key, editor));
    const close = () => {
      taskDrafts.delete(key);
      disclosure.set(false);
      if (!edit.isConnected) return;
      render();
      content.querySelector<HTMLElement>(`[data-task-edit="${CSS.escape(key)}"]`)?.focus({ preventScroll: true });
    };
    cancel.addEventListener("click", close);
    form.addEventListener("keydown", event => {
      if (event.key !== "Escape" || save.disabled) return;
      event.stopPropagation();
      close();
    });
    form.addEventListener("submit", event => {
      event.preventDefault();
      const value = name.value.trim();
      if (!value || save.disabled) return;
      fields.inert = true;
      save.disabled = true;
      cancel.disabled = true;
      const patch = { text: value, owner: owner.value.trim() || null, due: due.value.trim() || null };
      const epoch = vaultEpoch;
      taskWrites = taskWrites.then(async () => {
        if (epoch !== vaultEpoch) return;
        try {
          await updateTask(item, task, index, patch, "edit");
          if (epoch === vaultEpoch && edit.isConnected) close();
        } catch (error) {
          reportFailure(error);
        } finally {
          fields.inert = false;
          save.disabled = false;
          cancel.disabled = false;
        }
      });
    });
    return editor;
  }

  /** The open pending items of every meeting, newest meeting first. */
  function resetTaskFilters(): void {
    taskSearch.input.value = "";
    hideNow(taskSearch.clear, true);
    taskStatus.value = "open";
  }

  function showTasks(): void {
    resetTaskFilters();
    go({ kind: "tasks" });
  }

  function taskList(): HTMLElement[] {
    const fold = (value: string) => value.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
    const term = fold(taskSearch.input.value.trim());
    const status = taskStatus.value;
    const groups = [...data.meetings].sort((a, b) => b.startedAt - a.startedAt).flatMap(item => {
      const label = meetingTitle(item, t);
      const byMeeting = !term || fold(label).includes(term);
      const rows = item.tasks.map((task, index) => ({ task, index })).filter(({ task }) =>
        (status === "all" || task.done === (status === "done")) &&
        (byMeeting || fold(task.text).includes(term) || fold(task.owner ?? "").includes(term))
      ).sort((a, b) => Number(a.task.done) - Number(b.task.done)).map(({ task, index }) => {
        const key = `${item.id}:${index}`;
        const check = h("input", { type: "checkbox", "aria-label": task.text, "data-task-check": key });
        check.checked = task.done;
        check.disabled = !editable;
        check.addEventListener("change", () => {
          check.disabled = true;
          const done = check.checked;
          const epoch = vaultEpoch;
          taskWrites = taskWrites.then(async () => {
            if (epoch !== vaultEpoch) return;
            try {
              await updateTask(item, task, index, { done }, "check");
            } catch (error) {
              check.checked = task.done;
              reportFailure(error);
            } finally {
              check.disabled = !editable;
            }
          });
        });
        const cleaned = task.due?.trim() ?? "";
        const due = /^\d{4}-\d{2}-\d{2}$/.test(cleaned) ? formatDay(cleaned, host.language()) : cleaned;
        const editor = editable ? taskDrafts.get(key) ?? editTask(item, task, index, key) : undefined;
        return h("div", { class: "lib-task", "data-done": String(task.done) }, check,
          editor?.edit ?? h("span", { class: "lib-task-title" }, task.text),
          h("span", { class: "lib-task-owner", title: task.owner ?? "" }, task.owner ?? ""),
          h("span", { class: "lib-task-due", title: due }, due), editor?.form);
      });
      if (!rows.length) return [];
      const date = formatRecent(item.startedAt, host.language(), { today: t("homeToday"), yesterday: t("homeYesterday") });
      const link = h("button", { type: "button", class: "lib-task-meeting", "data-meeting-row": item.id, title: label },
        h("span", { class: "lib-name" }, label), icon("arrow-up-right"));
      link.addEventListener("click", () => void openMeeting(item.id, undefined, "summary", item.id));
      return [h("section", { class: "lib-task-group" }, h("h3", {}, link, h("span", {}, date)), ...rows)];
    });
    const empty = term || status === "done" ? "libNoResults" : "libNoPending";
    return groups.length ? groups : [h("p", { class: "lib-hint lib-table-empty", role: "status" }, t(empty))];
  }

  function scopeLabel(scope: View): string {
    if (scope.kind === "folder") return data.folders.find(folder => folder.id === scope.id)?.name ?? t("meetings");
    if (scope.kind === "tag") return `#${scope.tag}`;
    return scope.kind === "recent" ? t("libRecent") : t("meetings");
  }

  function drawSearchScope(): void {
    const inSearch = view.kind === "search";
    const searchScope = inSearch ? previousScope : view;
    const chips = Object.entries(filter).flatMap(([name, value]) => {
      if (value === undefined || value === "") return [];
      const key = name as keyof MeetingFilter;
      const labels = { folder: "libFilterFolder", tag: "libFilterTag", person: "libFilterPerson", from: "libFilterFrom", to: "libFilterTo" } as const;
      const text = key === "folder" ? data.folders.find(folder => folder.id === value)?.name ?? value
        : typeof value === "number" ? formatShortDay(value, host.language()) : value;
      const label = `${t(labels[key])} · ${text}`;
      const chip = h("button", { type: "button", class: "lib-scope-chip", "aria-label": `${t("libFilterClear")} · ${label}` }, label, icon("x"));
      chip.addEventListener("click", () => {
        delete filter[key];
        drawFilters();
        changedSearch(true);
        (searchDisclosure.root.hasAttribute("data-open") ? input : funnel).focus({ preventScroll: true });
      });
      return chip;
    });
    const queryChip = inSearch && query.trim() !== "" && !finder.open
      ? h("button", { type: "button", class: "lib-scope-chip", "aria-label": `${t("libClearQuery")} · ${query.trim()}` }, query.trim(), icon("x"))
      : undefined;
    if (queryChip) queryChip.addEventListener("click", () => {
      input.value = "";
      query = "";
      setHidden(clear, true);
      changedSearch(true);
      searchToggle.button.focus({ preventScroll: true });
    });
    const scoped = inSearch && (searchScope.kind === "folder" || searchScope.kind === "tag");
    const everywhere = scoped ? h("button", { type: "button", class: "lib-scope-chip" }, t("libSearchEverywhere"), icon("arrow-right")) : undefined;
    if (everywhere) everywhere.addEventListener("click", () => {
      previousScope = { kind: "dashboard" };
      changedSearch(true);
      input.focus();
    });
    searchModes.replaceChildren(
      ...(inSearch ? [h("span", { class: "lib-scope-description" }, scoped ? scopeLabel(searchScope) : t("libSearchEverywhere"))] : []),
      ...(queryChip ? [queryChip] : []), ...chips, ...(everywhere ? [everywhere] : []));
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
    root.toggleAttribute("data-locked", shown);
    // The live view brings its own panes of glass, so the main area drops its own while it shows.
    root.toggleAttribute("data-live", !shown && view.kind === "live");
    root.toggleAttribute("data-doc", !shown && view.kind === "meeting");
    drawColumnState();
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
      const glyph = scope.kind === "folder" ? "folder" : scope.kind === "tag" ? "tag" : "audio-lines";
      if (pageIcon.dataset.icon !== glyph) {
        pageIcon.dataset.icon = glyph;
        pageIcon.replaceChildren(icon(glyph));
      }
      setText(heading, scopeLabel(scope));
      setHidden(funnelTip, tasks);
      setHidden(searchToggle.root, tasks);
      taskFilters.set(tasks);
      hideNow(recordButton, host.remote);
      recordButton.disabled = state?.supported === false || state?.vault.damaged === true;
      const recordLabel = recordButton.querySelector<HTMLElement>("[data-text]");
      if (recordLabel) setText(recordLabel, t(state?.recording ? "libReturnLive" : "meetingsRecord"));
      setAttribute(allTab, "aria-pressed", String(!tasks && !favoritesOnly));
      setAttribute(favoritesTab, "aria-pressed", String(!tasks && favoritesOnly));
      setAttribute(tasksTab, "aria-pressed", String(tasks));
      filterBox.root.inert = tasks || !filterBox.root.hasAttribute("data-open");
      find.inert = tasks;
      drawSearchScope();
      const child = tasks ? taskList()
        : view.kind === "search" ? results()
        : nothing ? [emptyState]
        : view.kind === "recent" ? meetingTable(data.meetings.filter(item => item.folder === null))
        : view.kind === "folder" ? meetingTable(data.meetings.filter(item => item.folder === (view as { id: string }).id))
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
    if (view.kind === "folder" && !data.folders.some(folder => folder.id === (view as { id: string }).id)) view = { kind: "recent" };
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
    taskDrafts.clear();
    resetTaskFilters();
    setText(taskCount, "");
    undoFolders = undefined;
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
    filterDisclosure.set(false);
    finder.set(false);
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
    documentBar: doc.top,
    lockNow: lockVault,
    /** The readiness and vault notices at the top of the library. */
    notices,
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
