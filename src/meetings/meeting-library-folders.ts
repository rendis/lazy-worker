import { desktop, type MeetingFolder, type MeetingsSettings } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { h, icon } from "../ui/dom";
import { askPermission } from "../ui/permission";

const DRAG_PIXELS = 5;
export type Drag = { kind: "meeting" | "folder"; id: string };

function newId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(8));
  return `f-${[...bytes].map(byte => byte.toString(16).padStart(2, "0")).join("")}`;
}

export type LibraryFoldersHost = {
  column: HTMLElement;
  foldersBox: HTMLElement;
  editable: boolean;
  translate(key: Message): string;
  settings(): MeetingsSettings;
  folders(): MeetingFolder[];
  setFolders(folders: MeetingFolder[]): void;
  markFolderOpen(id: string): void;
  clearLastShown(): void;
  onFolderRemoved(gone: Set<string>): void;
  drawColumn(): void;
  reload(): Promise<void>;
  refreshIcons(): void;
  fail(error: unknown): void;
};

/** Folder CRUD, Cmd+Z undo, and pointer drag-and-drop for the Meetings library column. */
export function mountLibraryFolders(host: LibraryFoldersHost) {
  const t = host.translate;
  let undoFolders: MeetingFolder[] | undefined;

  async function saveFolders(folders: MeetingFolder[], undoable = false, focus?: string): Promise<void> {
    const before = host.folders();
    const refocus = () => {
      if (focus) host.foldersBox.querySelector<HTMLElement>(`[data-folder="${CSS.escape(focus)}"]`)?.focus({ preventScroll: true });
    };
    host.setFolders(folders);
    host.drawColumn();
    refocus();
    try {
      try {
        await desktop.saveMeetingFolders(folders);
      } catch (error) {
        if (error !== "meetingsLocked") throw error;
        const vault = (await desktop.getMeetingsState()).vault;
        if (vault.exists && host.settings().requireTouchId) {
          const go = await askPermission({
            glyph: "fingerprint", title: t("permVaultTitle"), why: t("permVaultWhy"),
            next: t(vault.biometrics ? "permVaultNextTouch" : "permVaultNextPassword"), action: t("permissionRequest"),
          });
          if (!go) {
            await host.reload();
            return;
          }
        }
        await desktop.unlockMeetings();
        await desktop.saveMeetingFolders(folders);
      }
      undoFolders = undoable ? before : undefined;
      await host.reload();
      refocus();
    } catch (error) {
      host.fail(error);
      host.setFolders(before);
      host.clearLastShown();
      host.drawColumn();
      await host.reload().catch(() => {});
    }
  }

  host.column.addEventListener("keydown", event => {
    if (event.key.toLowerCase() !== "z" || !(event.metaKey || event.ctrlKey) || event.shiftKey || event.altKey) return;
    if ((event.target as Element).closest("input, textarea, [contenteditable=\"true\"]") || !undoFolders || !host.editable) return;
    event.preventDefault();
    const previous = undoFolders;
    undoFolders = undefined;
    void saveFolders(previous);
  });

  function createFolder(name: string, parent: string | null): void {
    const id = newId();
    if (parent) host.markFolderOpen(parent);
    host.markFolderOpen(id);
    void saveFolders([...host.folders(), { id, name, parent }], true, id);
  }

  function renameFolder(id: string, name: string): void {
    void saveFolders(host.folders().map(folder => (folder.id === id ? { ...folder, name } : folder)), true, id);
  }

  /** A folder and everything under it. */
  function within(id: string): Set<string> {
    const ids = new Set([id]);
    const list = host.folders();
    for (let grew = true; grew;) {
      grew = false;
      for (const folder of list) {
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
    host.onFolderRemoved(gone);
    void saveFolders(host.folders().filter(folder => !gone.has(folder.id)));
  }

  let justDragged = false;
  host.column.addEventListener("click", event => {
    if (justDragged) {
      event.stopPropagation();
      event.preventDefault();
    }
  }, true);

  /** Makes `node` draggable with the pointer. A drag moves a meeting into a folder, or a folder under another. */
  function dragger(node: HTMLElement, what: Drag, label: string): void {
    node.addEventListener("pointerdown", down => {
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
          host.column.dataset.dragging = "";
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
        delete host.column.dataset.dragging;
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
        if (folder) host.markFolderOpen(folder);
        await host.reload();
      } catch (error) {
        host.fail(error);
      }
      return;
    }
    if (folder) host.markFolderOpen(folder);
    await saveFolders(host.folders().map(known => (known.id === what.id ? { ...known, parent: folder } : known)), true, what.id);
  }

  return {
    saveFolders,
    createFolder,
    renameFolder,
    within,
    removeFolder,
    dragger,
    clearUndo(): void { undoFolders = undefined; },
  };
}
