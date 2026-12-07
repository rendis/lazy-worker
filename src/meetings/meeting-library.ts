import "./meeting-library.css";
import {
  desktop, type MeetingFilter, type MeetingFolder, type MeetingItem, type MeetingLibrary, type MeetingTask, type MeetingsSettings, type MeetingsState, type SearchAnswer,
} from "../bridge/desktop";
import { collapse, disclosure, fill, h, icon, labels, mountDisclosure, setAttribute, setCollapse, setText, tipped } from "../ui/dom";
import { formatBytes } from "../bridge/files";
import { mountMeetingDocument } from "./meeting-document";
import { messages, type Language, type Message } from "../i18n/messages";
import { formatHourMinute, formatMeetingLength, formatShortDay } from "../ui/time";
import { meetingTitle } from "./meeting-live";
import { withContextMenu, type MenuChoice } from "../ui/menus";
import { actionButton, countBadge, emptyState as emptyStateView, iconButton, notice, searchField, textField } from "../ui/ui";
import { only, setHidden } from "../ui/motion";
import { askPermission } from "../ui/permission";

/**
 * The library of the Meetings section (storytelling section 4, mockup 05), like the explorer of Obsidian: a column with the
 * meeting that runs ("En curso"), "Recientes" (the meetings that are not filed), the person's folders, and their tags; one
 * search box; and, when nothing is open, a dashboard (Hoy, Pendientes de tus reuniones, Esta semana, older weeks).
 * A meeting opens as a document (`meeting-document.ts`). A locked vault shows only the unlock screen, and the page keeps
 * nothing of a meeting while it is locked.
 *
 * Everything that came from a meeting (titles, names, tags, lines) is set as text. Only these small things live in the
 * browser's storage, as the person's own view: which folders are open, which dashboard sections are folded, and how the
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

const STORE = { open: "lazy-worker-meetings-open", folded: "lazy-worker-meetings-folded", sort: "lazy-worker-meetings-sort", column: "lazy-worker-meetings-column", width: "lazy-worker-meetings-column-width" };
/** Pixels of the side column: what a drag may give it, its first width, and one arrow key. The main area keeps `MAIN_ROOM`. */
const COLUMN = { min: 220, max: 420, fallback: 260, step: 16 } as const;
const MAIN_ROOM = 420;
const POLL_MS = 3000;
const SEARCH_DELAY = 250;
const DRAG_PIXELS = 5;
/** Fold state of the dashboard when the person has not chosen: Hoy is open. */
const OPEN_BY_DEFAULT = new Set(["today"]);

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
  let columnOpen = stored<boolean>(STORE.column, true);
  const open = new Set<string>(stored<string[]>(STORE.open, []));
  const folded = new Map<string, boolean>(Object.entries(stored<Record<string, boolean>>(STORE.folded, {})));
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
  // The pending items of every meeting have a place of their own, apart from the lists of meetings. Inicio leads here.
  const tasksItem = h("button", { type: "button", class: "lib-item", "data-lib-tasks": "" }, icon("list-checks"), bind(h("span"), "libTasks"), countBadge());
  const foldersHead = h("h3", { class: "lib-head", "data-drop": "root" }, bind(h("span"), "libFolders"));
  const foldersBox = h("div", { class: "lib-tree", role: "tree" });
  const tagsBox = h("div", { class: "lib-tags" });
  const tagsHead = bind(h("h3", { class: "lib-head" }), "libTags");
  // What the column is told about the vault or the summaries: `meetings.ts` puts its notices here, in the pane they concern.
  const notices = h("div", { class: "lib-notices" });
  const column = h("aside", { class: "lib-column", id: "lib-column" }, tools, notices,
    h("nav", { class: "lib-nav", "aria-label": t("meetings") }, liveItem, recentItem, tasksItem, foldersHead, foldersBox, tagsHead, tagsBox));
  track(() => column.querySelector("nav")!.setAttribute("aria-label", t("meetings")));

  liveItem.addEventListener("click", () => go({ kind: "live" }));
  recentItem.addEventListener("click", () => go({ kind: "recent" }));
  tasksItem.addEventListener("click", () => go({ kind: "tasks" }));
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
  lockNow.addEventListener("click", () => {
    desktop.lockMeetings().then(() => poll()).catch(host.fail);
  });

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
    setText(tasksItem.querySelector<HTMLElement>(".count-badge")!, String(openTasks().length || ""));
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
    mark(tasksItem, view.kind === "tasks");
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

  const search = searchField({ placeholder: t("libSearchPlaceholder"), clearLabel: t("close"), class: "lib-search" });
  const { input, clear } = search;
  const searchBox = search.root;
  track(() => search.setWords(t("libSearchPlaceholder"), t("close")));
  const funnelControl = iconButton({ icon: "funnel", label: t("libFilters"), class: "lib-funnel" });
  const funnel = funnelControl.button;
  // The filters unfold under the search box and push the list down; they fold back on the same button.
  const filterPanel = h("div", { class: "lib-filters", role: "group", "aria-label": t("libFilters") });
  const funnelTip = funnelControl.root;
  const filterBox = collapse(filterPanel);
  track(() => {
    funnelControl.setLabel(t("libFilters"));
    filterPanel.setAttribute("aria-label", t("libFilters"));
  });
  mountDisclosure(funnel, filterBox.root);
  // The toggle of the left column sits in the main area, so it stays where the person left it when the column is closed.
  // Closing the column is a button at the end of its tools. Open again, it is one row at the top of the main area, so it stays where the person left it.
  const columnControl = iconButton({ icon: "panel-left-close", label: t("libColumnClose"), class: "lib-column-toggle", attributes: { "aria-controls": "lib-column" } });
  const columnToggle = columnControl.button;
  const columnTip = columnControl.root;
  columnTip.classList.add("lib-column-close");
  tools.append(columnTip);
  const reopenControl = iconButton({ icon: "panel-left-open", label: t("libColumnOpen"), class: "lib-column-toggle", attributes: { "aria-controls": "lib-column" } });
  const columnReopen = reopenControl.button;
  const reopenTip = reopenControl.root;
  const reopenBox = collapse(h("div", { class: "lib-reopen" }, reopenTip));
  const searchRow = h("div", { class: "lib-search-row" }, searchBox, funnelTip);
  const find = h("div", { class: "lib-find" }, searchRow, filterBox.root);
  // The search belongs to the list: it sits at the top of the column, under its tools.
  tools.after(find);

  const filtering = () => Object.values(filter).some(value => value !== undefined && value !== "");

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
    if (event.key === "Escape" && (query || filtering())) {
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
      if (view.kind === "search") go(cameFrom.kind === "search" || cameFrom.kind === "meeting" ? { kind: "dashboard" } : cameFrom);
      return;
    }
    if (view.kind !== "search") {
      if (view.kind !== "meeting") cameFrom = view;
      void closeDocument();
      view = { kind: "search" };
      markCurrent();
    }
    searching = true;
    searchTimer = window.setTimeout(runSearch, now ? 0 : SEARCH_DELAY);
    render();
  }

  async function runSearch(): Promise<void> {
    const seq = ++searchSeq;
    try {
      const found = query.trim() === ""
        ? { hits: (await desktop.listMeetings(filter)).meetings.map(item => ({ item, kind: "title" as const, snippet: "", segment: null, meaning: false })), meaning: true, pending: 0 }
        : await desktop.searchMeetings(query.trim(), filter);
      if (seq !== searchSeq) return;
      answer = found;
    } catch (error) {
      if (seq !== searchSeq) return;
      if (!lockedBy(error)) host.fail(error);
      answer = { hits: [], meaning: false, pending: 0 };
    }
    searching = false;
    render();
  }

  // --- The main area ---------------------------------------------------------------------------------------------------

  const content = h("div", { class: "lib-content" });
  const doc = mountMeetingDocument({
    translate: t, language: host.language, refreshIcons: host.refreshIcons, fail: host.fail, remote: host.remote,
    folders: () => data.folders, settings: host.settings,
    back: () => go(cameFrom.kind === "meeting" ? { kind: "dashboard" } : cameFrom),
    changed: () => void reload().catch(() => {}),
    recording: () => state?.recording ?? null,
    gone: () => {
      void reload().then(() => go(cameFrom.kind === "meeting" ? { kind: "dashboard" } : cameFrom));
    },
  });
  const main = h("div", { class: "lib-main" }, reopenBox.root, content, host.live.root, doc.root);
  // The edge between the column and the main area: a drag, a double click (back to the first width) or the arrow keys
  // set the width of the column, within limits, and it is kept. Only the width is stored, never content.
  const resizer = h("div", {
    class: "lib-resizer", role: "separator", tabindex: "0", "aria-orientation": "vertical", "aria-controls": "lib-column",
    "aria-valuemin": String(COLUMN.min), "aria-valuemax": String(COLUMN.max),
  });
  const root = h("div", { class: "lib" }, column, resizer, main, lockScreen);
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
    // The way back to the list shows only while the column is closed and no recording takes the whole width.
    reopenBox.set(!columnOpen && view.kind !== "live" && lock === null);
    for (const [control, key] of [[columnControl, "libColumnClose"], [reopenControl, "libColumnOpen"]] as const) {
      control.button.setAttribute("aria-expanded", String(columnOpen));
      control.setLabel(t(key));
    }
  }
  for (const button of [columnToggle, columnReopen]) {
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

  function go(next: View): void {
    if (view.kind === "meeting") void closeDocument();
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
    }
    render();
    markCurrent();
  }

  async function openMeeting(id: string, line?: number): Promise<void> {
    // The meeting that runs has no document yet: "En curso" shows it.
    if (!host.remote && state?.recording?.id === id) {
      go({ kind: "live" });
      return;
    }
    if (view.kind !== "meeting") cameFrom = view;
    view = { kind: "meeting", id };
    render();
    markCurrent();
    try {
      await doc.open(id);
      if (line !== undefined) doc.reveal(line);
    } catch (error) {
      if (!lockedBy(error)) host.fail(error);
      go({ kind: "dashboard" });
    }
  }

  async function closeDocument(): Promise<void> {
    await doc.close();
  }

  // The rows of lists: a meeting, with its time, length and people on a line under its title.
  function meetingRow(item: MeetingItem, options: { day?: boolean } = {}): HTMLElement {
    const locale = host.language();
    const when = [options.day ? formatShortDay(item.startedAt, locale) : "", formatHourMinute(item.startedAt, locale)].filter(Boolean).join(" ");
    const line = [when, formatMeetingLength(item.seconds), item.people.join(", ")].filter(Boolean).join(" · ");
    const tags = h("span", { class: "lib-row-tags" }, ...item.tags.slice(0, 2).map(tag => h("span", { class: "lib-row-tag", style: `--tag-color: ${tagColor(tag)}` }, `#${tag}`)),
      item.tags.length > 2 ? h("span", { class: "lib-row-tag lib-row-more" }, `+${item.tags.length - 2}`) : false);
    // "2 voces sin nombre", or the general words when something else waits.
    const waitingTip = item.unnamed > 0 ? (item.unnamed === 1 ? t("libUnnamedOne") : fill(t("libUnnamedMany"), { n: item.unnamed })) : t("libWaitingTip");
    const waiting = item.waiting ? h("span", { class: "lib-waiting", "data-tip": waitingTip, tabindex: "0", role: "img", "aria-label": waitingTip }) : false;
    // A title that the summary proposed and the person has not confirmed: a small mark, with its words as a tip.
    const suggested = item.suggestedTitle ? h("span", { class: "lib-suggested", "data-tip": t("libTitleSuggested"), tabindex: "0", role: "img", "aria-label": t("libTitleSuggested") }, icon("sparkles")) : false;
    // The title, then the time and the people with the tags after them, all at the start; only the two marks sit at the end.
    const row = h("button", { type: "button", class: "lib-row" },
      h("span", { class: "lib-row-text" }, h("span", { class: "lib-row-title" }, meetingTitle(item, t)), h("span", { class: "lib-row-meta" }, h("span", { class: "lib-row-line" }, line), tags)),
      h("span", { class: "lib-row-marks" }, suggested || undefined, waiting || undefined));
    row.addEventListener("click", () => openMeeting(item.id));
    if (editable) dragger(row, { kind: "meeting", id: item.id }, item.title);
    return row;
  }

  function section(id: string, titleText: string, count: number, rows: HTMLElement[], fallback: string, openDefault = OPEN_BY_DEFAULT.has(id)): HTMLElement {
    const d = disclosure({
      label: [h("span", { class: "lib-section-title" }, titleText), countBadge(String(count))],
      class: "lib-section-head",
      onChange: isOpen => {
        folded.set(id, !isOpen);
        store(STORE.folded, Object.fromEntries(folded));
      },
    }, rows.length > 0 ? h("div", { class: "lib-rows" }, ...rows) : h("p", { class: "lib-hint" }, fallback));
    d.set(!(folded.get(id) ?? !openDefault));
    return h("section", { class: "lib-section" }, d.trigger, d.root);
  }

  async function toggleTask(item: MeetingItem, index: number, row: HTMLElement): Promise<void> {
    const tasks: MeetingTask[] = item.tasks.map((task, at) => (at === index ? { ...task, done: true } : task));
    row.dataset.done = "";
    try {
      await desktop.updateMeeting(item.id, { tasks });
      window.setTimeout(() => void reload().catch(() => {}), 450);
    } catch (error) {
      delete row.dataset.done;
      host.fail(error);
    }
  }

  function dashboard(): HTMLElement[] {
    const locale = host.language();
    const now = new Date();
    const today = startOfDay(now).getTime() / 1000;
    const week = weekStart(now).getTime() / 1000;
    const todays = data.meetings.filter(item => item.startedAt >= today);
    const thisWeek = data.meetings.filter(item => item.startedAt >= week && item.startedAt < today);
    const older = data.meetings.filter(item => item.startedAt < week);
    const groups = new Map<number, MeetingItem[]>();
    for (const item of older) {
      const key = weekStart(new Date(item.startedAt * 1000)).getTime() / 1000;
      groups.set(key, [...(groups.get(key) ?? []), item]);
    }
    return [
      section("today", t("libToday"), todays.length, todays.map(item => meetingRow(item)), t("libNothingToday")),
      section("week", t("libThisWeek"), thisWeek.length, thisWeek.map(item => meetingRow(item, { day: true })), t("libNone")),
      ...[...groups].sort((a, b) => b[0] - a[0]).map(([key, list]) =>
        section(`w-${key}`, fill(t("libWeekOf"), { day: formatShortDay(key, locale) }), list.length, list.map(item => meetingRow(item, { day: true })), t("libNone"))),
    ];
  }

  /** The open pending items of every meeting, newest meeting first. */
  function openTasks(): { item: MeetingItem; task: MeetingTask; index: number }[] {
    return data.meetings.flatMap(item => item.tasks.map((task, index) => ({ item, task, index }))).filter(({ task }) => !task.done);
  }

  /** The place of the pending items: each one with its check, its owner and date, and the meeting it comes from. */
  function taskList(): HTMLElement[] {
    const open = openTasks();
    const rows = open.map(({ item, task, index }) => {
      const check = h("button", { type: "button", class: "doc-check", role: "checkbox", "aria-checked": "false", "aria-label": t("docTaskDone") }, icon("circle"));
      const by = [task.owner, task.due, meetingTitle(item, t)].filter(Boolean).join(" · ");
      const row = h("div", { class: "lib-task" }, tipped(check, t("docTaskDone")), h("span", { class: "lib-task-text" }, h("strong", {}, task.text), h("span", { class: "lib-task-by" }, by)));
      check.disabled = !editable;
      check.addEventListener("click", () => void toggleTask(item, index, row));
      row.querySelector(".lib-task-text")!.addEventListener("click", () => void openMeeting(item.id));
      return row;
    });
    return [
      h("div", { class: "lib-list-head" }, icon("list-checks"), h("h2", {}, t("libPending")), countBadge(String(open.length))),
      rows.length > 0 ? h("div", { class: "lib-rows" }, ...rows) : h("p", { class: "lib-hint" }, t("libNoPending")),
    ];
  }

  /** A list of meetings under a title with its icon: a folder, the unfiled ones, or a tag. */
  function listing(glyph: string, titleText: string, items: MeetingItem[], color?: string): HTMLElement[] {
    return [
      h("div", { class: "lib-list-head", style: color ? `--tag-color: ${color}` : undefined }, icon(glyph), h("h2", {}, titleText), countBadge(String(items.length))),
      items.length > 0 ? h("div", { class: "lib-rows" }, ...items.map(item => meetingRow(item, { day: true }))) : h("p", { class: "lib-hint" }, t("libNone")),
    ];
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
    if (!answer || searching && answer.hits.length === 0) {
      return [...notes, searching ? h("p", { class: "lib-hint", role: "status" }, t("libSearching")) : nothing()];
    }
    if (answer.hits.length === 0) return [...notes, nothing()];
    const kinds: Record<string, string> = { title: "type", properties: "tag", summary: "list-checks", notes: "notebook-pen", transcript: "message-square-text" };
    const locale = host.language();
    return [
      ...notes,
      h("p", { class: "lib-count-line", role: "status" }, fill(t("libResults"), { n: answer.hits.length })),
      h("div", { class: "lib-rows lib-results" }, ...answer.hits.map(hit => {
        const meaning = hit.meaning ? h("span", { class: "lib-meaning", "data-tip": t("libByMeaning"), tabindex: "0", role: "img", "aria-label": t("libByMeaning") }, icon("sparkles")) : false;
        const row = h("button", { type: "button", class: "lib-row lib-hit" }, icon(kinds[hit.kind] ?? "calendar"),
          h("span", { class: "lib-row-text" },
            h("span", { class: "lib-row-title" }, meetingTitle(hit.item, t), h("span", { class: "lib-row-when" }, ` · ${formatShortDay(hit.item.startedAt, locale)} ${formatHourMinute(hit.item.startedAt, locale)}`)),
            hit.snippet ? h("span", { class: "lib-snippet" }, hit.snippet) : false),
          meaning || undefined);
        row.addEventListener("click", () => void openMeeting(hit.item.id, hit.segment ?? undefined));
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
    only([content, host.live.root, doc.root], shown ? [] : view.kind === "live" ? [host.live.root] : view.kind === "meeting" ? [doc.root] : [content]);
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
      const child = nothing ? [emptyState]
        : view.kind === "dashboard" ? dashboard()
        : view.kind === "tasks" ? taskList()
        : view.kind === "recent" ? listing("clock", t("libRecent"), data.meetings.filter(item => item.folder === null))
        : view.kind === "folder" ? listing("folder", data.folders.find(folder => folder.id === (view as { id: string }).id)?.name ?? "", data.meetings.filter(item => item.folder === (view as { id: string }).id))
        : view.kind === "tag" ? listing("tag", `#${view.tag}`, data.meetings.filter(item => item.tags.includes((view as { tag: string }).tag)), tagColor(view.tag))
        : results();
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
    data = next;
    lock = null;
    loaded = true;
    if (view.kind === "folder" && !data.folders.some(folder => folder.id === (view as { id: string }).id)) view = { kind: "recent" };
    if (view.kind === "tag" && !data.tags.includes((view as { tag: string }).tag)) view = { kind: "dashboard" };
    lastShown = JSON.stringify([data, view, document.documentElement.lang]);
    if (same) return;
    drawColumn();
    drawFilters();
    render();
  }

  /** The vault locked: nothing of a meeting stays on the page. */
  async function forget(): Promise<void> {
    data = { meetings: [], folders: [], tags: [] };
    lastShown = "";
    answer = undefined;
    query = "";
    filter = {};
    input.value = "";
    view = { kind: "dashboard" };
    await doc.close().catch(() => {});
    content.replaceChildren();
    foldersBox.replaceChildren();
    tagsBox.replaceChildren();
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
      if (state.vault.exists && state.vault.locked && host.settings().requireTouchId) {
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
    if (state && state.vault.exists && state.vault.locked && host.settings().requireTouchId) {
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
    /** Where the notices of the view go: at the top of the column. */
    notices,
    /** Leaves the live view for the library while the recording goes on; "En curso" at the top of the column leads back. */
    leaveLive(): void {
      if (view.kind === "live") go({ kind: "dashboard" });
    },
    /** The state of the tool, read by the Meetings view: a recording that starts shows "En curso", and one that ends shows its meeting. */
    async state(next: MeetingsState): Promise<void> {
      const was = recording;
      state = next;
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
    async open(id: string): Promise<void> {
      if (state?.recording?.id === id && !host.remote) go({ kind: "live" });
      else await openMeeting(id);
    },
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
  drawColumn();
  drawFilters();
  render();
  return api;
}
