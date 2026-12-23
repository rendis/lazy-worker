/**
 * Boards / Pizarras Library view inside the Lazy Worker panel.
 *
 * Unified visual gallery inspired by Apple/GoodNotes document & folder tiles:
 * - Title-line actions: `Annotate screen` and `•••` (New folder, Import). New board lives beside New folder in the library toolbar.
 * - Folder drill-down header (`< Folder Name`) with inherited folder on `+ New board`.
 * - Underline filter tabs with icons (`All`, `Favorites`, `Recents`).
 * - Full-width single-icon search bar + sort menu + New folder modal trigger + Grid/List toggle.
 * - Unified spacious tile grid: layered colored folder tiles + framed whiteboard thumbnail tiles
 *   with 1-click top-right favorite star, centered bold titles, and centered date/count captions.
 * - One window names a folder (with its 6 colors and a live preview) or a board, and says there what went wrong.
 */
import { readBoardFile } from "./engine/media";
import { BOARD_FILES } from "./keys";
import { defaultBoardPaper } from "./engine/preferences";
import "./library.css";
import {
  desktop,
  type WhiteboardBoardSummary,
  type WhiteboardFolder,
  type WhiteboardLibrarySnapshot,
} from "../bridge/desktop";
import { native } from "../bridge/preview/base";
import type { Message } from "../i18n/messages";
import { h, icon, setText } from "../ui/dom";
import { fill } from "../ui/fill";
import { moreMenu, openContextMenu, openMenuAt, withContextMenu, type MenuChoice } from "../ui/menus";
import { hideNow, setHidden } from "../ui/motion";
import { formatMeetingDate, formatRecent } from "../ui/time";
import {
  actionButton,
  emptyState,
  iconButton,
  iconField,
  notice,
  segmentIndicator,
  segmentsGroup,
  textField,
  windowShell,
} from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { uint8ToBase64 } from "./engine/capture-preview";

export type LibraryHost = {
  translate: (key: Message) => string;
  refreshIcons: () => void;
  headerActions: HTMLElement;
  headerEl: HTMLElement;
};

type FilterTab = "all" | "favorites" | "recents";
type SortMode = "edited" | "title" | "created";
type ViewMode = "grid" | "list";
type FolderTone = "blue" | "green" | "purple" | "teal" | "amber" | "rose";

export type WhiteboardLibraryHandle = {
  refresh(automatic?: boolean): Promise<void>;
  retranslate(): void;
};

const FOLDER_PALETTE: Record<FolderTone, { back: string; front: string; highlight: string; name: Message }> = {
  blue: { back: "#4a97f5", front: "#76b9ff", highlight: "#95cbff", name: "wbColorBlue" },
  green: { back: "#69d858", front: "#9ef48c", highlight: "#bbf8ae", name: "wbColorGreen" },
  purple: { back: "#9f6af0", front: "#c796f8", highlight: "#d8b4fb", name: "wbColorPurple" },
  teal: { back: "#30b999", front: "#6be0c2", highlight: "#8fecda", name: "wbColorTeal" },
  amber: { back: "#e39b2e", front: "#ffd07b", highlight: "#ffdfa2", name: "wbColorAmber" },
  rose: { back: "#e66c8e", front: "#ffa3bc", highlight: "#ffbfd0", name: "wbColorRose" },
};

const FOLDER_TONE_ORDER: readonly FolderTone[] = ["blue", "green", "purple", "teal", "amber", "rose"];
const MAX_FOLDER_DEPTH = 5;

const SORTS: Record<SortMode, { glyph: string; key: Message }> = {
  edited: { glyph: "clock", key: "wbSortEdited" },
  title: { glyph: "list-filter", key: "wbSortTitle" },
  created: { glyph: "star", key: "wbSortNewest" },
};

const ERROR_WORDS: Record<string, Message> = {
  whiteboardFolderDepthLimit: "wbFolderDepthLimit",
  whiteboardInvalidFolderMove: "wbInvalidFolderMove",
  whiteboardBoardTooLarge: "wbBoardTooLarge",
  whiteboardNewerVersion: "wbNewerVersion",
  whiteboardKeyMissing: "wbKeyMissing",
  whiteboardDecryptFailed: "wbDecryptFailed",
  whiteboardKeyDenied: "wbKeyDenied",
  whiteboardInvalidImport: "wbImportInvalid",
};
/** Errors of one request, not of the library: reading it again changes nothing. */
const REFUSALS = new Set(["whiteboardFolderDepthLimit", "whiteboardInvalidFolderMove", "whiteboardInvalidImport", "whiteboardBoardTooLarge"]);
const errorCode = (err: unknown): string => (typeof err === "string" ? err : err instanceof Error ? err.message : "whiteboardStorageFailed");

type DragPayload = { kind: "board" | "folder"; id: string };

function resolveTone(raw: string | null | undefined, fallbackIndex = 0): FolderTone {
  if (raw && raw in FOLDER_PALETTE) return raw as FolderTone;
  return FOLDER_TONE_ORDER[fallbackIndex % FOLDER_TONE_ORDER.length];
}

/** Crisp layered macOS/GoodNotes-style folder SVG silhouette. */
function folderGraphicSvg(tone: FolderTone): SVGSVGElement {
  const colors = FOLDER_PALETTE[tone];
  const ns = "http://www.w3.org/2000/svg";
  const svgEl = document.createElementNS(ns, "svg");
  svgEl.setAttribute("viewBox", "0 0 160 120");
  svgEl.setAttribute("aria-hidden", "true");
  svgEl.classList.add("wb-folder-svg");

  const back = document.createElementNS(ns, "path");
  back.setAttribute(
    "d",
    "M14 26 C14 17 21 10 30 10 L58 10 C64 10 68 13 72 18 L78 24 L134 24 C143 24 150 31 150 40 L150 96 C150 105 143 112 134 112 L26 112 C17 112 10 105 10 96 L10 26 Z",
  );
  back.setAttribute("fill", colors.back);

  const front = document.createElementNS(ns, "rect");
  front.setAttribute("x", "10");
  front.setAttribute("y", "30");
  front.setAttribute("width", "140");
  front.setAttribute("height", "82");
  front.setAttribute("rx", "15");
  front.setAttribute("fill", colors.front);

  const gloss = document.createElementNS(ns, "rect");
  gloss.setAttribute("x", "14");
  gloss.setAttribute("y", "32");
  gloss.setAttribute("width", "132");
  gloss.setAttribute("height", "3");
  gloss.setAttribute("rx", "1.5");
  gloss.setAttribute("fill", colors.highlight);
  gloss.setAttribute("opacity", "0.75");

  svgEl.append(back, front, gloss);
  return svgEl;
}

export function mountWhiteboardLibrary(root: HTMLElement, host: LibraryHost): WhiteboardLibraryHandle {
  const tr = (key: Message) => host.translate(key);
  const isEs = () => document.documentElement.lang?.startsWith("es");

  let snapshot: WhiteboardLibrarySnapshot = { folders: [], boards: [], recents: [], favorites: [] };
  let filter: FilterTab = "all";
  let sortMode: SortMode = "edited";
  let viewMode: ViewMode = "grid";
  let activeFolderId: string | null = null;
  let searchQuery = "";
  let searchResults: WhiteboardBoardSummary[] | null = null;
  let keyError: string | null = null;
  let loaded = false;

  function folderById(id: string | null | undefined): WhiteboardFolder | null {
    if (!id) return null;
    return snapshot.folders.find(f => f.id === id) ?? null;
  }

  function folderDepth(id: string | null | undefined): number {
    let depth = 0;
    let cur = id ?? null;
    const seen = new Set<string>();
    while (cur && !seen.has(cur)) {
      seen.add(cur);
      const f = folderById(cur);
      if (!f) break;
      depth += 1;
      cur = f.parentId ?? null;
    }
    return depth;
  }

  function folderSubtreeHeight(id: string): number {
    const seen = new Set<string>();
    const visit = (cid: string): number => {
      if (seen.has(cid)) return 0;
      seen.add(cid);
      const children = snapshot.folders.filter(f => (f.parentId ?? null) === cid);
      if (!children.length) return 1;
      return 1 + Math.max(...children.map(c => visit(c.id)));
    };
    return visit(id);
  }

  function isDescendantFolder(candidateId: string, ancestorId: string): boolean {
    let cur: string | null = candidateId;
    const seen = new Set<string>();
    while (cur && !seen.has(cur)) {
      seen.add(cur);
      const f = folderById(cur);
      if (!f) return false;
      if ((f.parentId ?? null) === ancestorId) return true;
      cur = f.parentId ?? null;
    }
    return false;
  }

  function folderBreadcrumbChain(id: string | null): WhiteboardFolder[] {
    const chain: WhiteboardFolder[] = [];
    let cur = id;
    const seen = new Set<string>();
    while (cur && !seen.has(cur)) {
      seen.add(cur);
      const f = folderById(cur);
      if (!f) break;
      chain.unshift(f);
      cur = f.parentId ?? null;
    }
    return chain;
  }

  function orderedFolderTree(): { folder: WhiteboardFolder; depth: number }[] {
    const out: { folder: WhiteboardFolder; depth: number }[] = [];
    const seen = new Set<string>();
    const visit = (parentId: string | null, depth: number) => {
      const children = snapshot.folders
        .filter(f => (f.parentId ?? null) === parentId)
        .sort((a, b) => a.name.localeCompare(b.name, isEs() ? "es" : "en"));
      for (const child of children) {
        if (seen.has(child.id)) continue;
        seen.add(child.id);
        out.push({ folder: child, depth });
        visit(child.id, depth + 1);
      }
    };
    visit(null, 0);
    return out;
  }

  function canDropOnTarget(payload: DragPayload | null, targetFolderId: string | null): boolean {
    if (!payload) return false;
    if (payload.kind === "board") {
      const board = snapshot.boards.find(b => b.id === payload.id);
      if (!board) return false;
      return (board.folderId ?? null) !== targetFolderId;
    }
    const folder = folderById(payload.id);
    if (!folder) return false;
    if ((folder.parentId ?? null) === targetFolderId) return false;
    if (targetFolderId === payload.id) return false;
    if (targetFolderId && isDescendantFolder(targetFolderId, payload.id)) return false;
    const targetDepth = targetFolderId ? folderDepth(targetFolderId) : 0;
    return targetDepth + folderSubtreeHeight(payload.id) <= MAX_FOLDER_DEPTH;
  }

  function performDrop(payload: DragPayload, targetFolderId: string | null): void {
    if (!canDropOnTarget(payload, targetFolderId)) return;
    void apply(payload.kind === "board"
      ? desktop.updateWhiteboardBoardMeta(payload.id, { folderId: targetFolderId })
      : desktop.moveWhiteboardFolder(payload.id, targetFolderId));
  }

  let justDragged = false;
  root.addEventListener(
    "click",
    ev => {
      if (justDragged) {
        ev.stopPropagation();
        ev.preventDefault();
      }
    },
    true,
  );

  function clearAllDropTargets(): void {
    for (const node of Array.from(document.querySelectorAll(".wb-drop-target"))) {
      node.classList.remove("wb-drop-target");
    }
  }

  function attachDropTarget(el: HTMLElement, targetFolderId: string | null): void {
    el.dataset.wbDropTarget = targetFolderId ?? "__root__";
    el.dataset.dropLabel = fill(tr("wbMoveInto"), { name: folderById(targetFolderId)?.name ?? tr("whiteboard") });
  }

  function attachDraggable(el: HTMLElement, payload: DragPayload, label: string): void {
    el.setAttribute("draggable", "false");
    el.addEventListener("dragstart", ev => ev.preventDefault());

    el.addEventListener("pointerdown", down => {
      if (down.button !== 0 || down.ctrlKey || down.metaKey) return;
      const origin = down.target as HTMLElement | null;
      if (origin?.closest(".wb-tile-corner-btn, .wb-list-actions, .more-menu")) return;
      // Prevent WebKit's native image/selection drag from hijacking pointermove/pointerup.
      down.preventDefault();

      const pointerId = down.pointerId;
      const startX = down.clientX;
      const startY = down.clientY;
      const DRAG_THRESHOLD = 7;
      let dragging = false;
      let finished = false;
      let ghost: HTMLElement | null = null;
      let overEl: HTMLElement | null = null;
      let overTargetId: string | null | undefined = undefined;

      const resolveDropAt = (x: number, y: number): { el: HTMLElement; targetId: string | null } | null => {
        const hit = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-wb-drop-target]") ?? null;
        if (!hit || hit === el) return null;
        const raw = hit.dataset.wbDropTarget;
        if (!raw) return null;
        const targetId = raw === "__root__" ? null : raw;
        if (!canDropOnTarget(payload, targetId)) return null;
        return { el: hit, targetId };
      };

      const onMove = (ev: PointerEvent) => {
        if (finished || ev.pointerId !== pointerId) return;
        // Safety guard: if primary mouse button is no longer held, never stay stuck dragging.
        if ((ev.buttons & 1) === 0) {
          finish(ev, false);
          return;
        }
        if (!dragging) {
          if (Math.hypot(ev.clientX - startX, ev.clientY - startY) < DRAG_THRESHOLD) return;
          dragging = true;
          el.classList.add("wb-dragging");
          document.body.classList.add("wb-is-dragging");
          ghost = h(
            "div",
            { class: "wb-drag-ghost", "aria-hidden": "true" },
            icon(payload.kind === "folder" ? "folder" : "pen-tool"),
            h("span", { class: "wb-drag-ghost-label" }, label),
          );
          document.body.append(ghost);
          host.refreshIcons();
        }
        if (ghost) {
          ghost.style.transform = `translate3d(${Math.round(ev.clientX + 14)}px, ${Math.round(ev.clientY + 10)}px, 0)`;
        }
        const match = resolveDropAt(ev.clientX, ev.clientY);
        const nextEl = match?.el ?? null;
        if (nextEl !== overEl) {
          overEl?.classList.remove("wb-drop-target");
          nextEl?.classList.add("wb-drop-target");
          overEl = nextEl;
          overTargetId = match ? match.targetId : undefined;
        }
      };

      const onKey = (ev: KeyboardEvent) => {
        if (ev.key === "Escape") finish(null, false);
      };

      const finish = (ev: PointerEvent | null, commit: boolean) => {
        if (finished) return;
        finished = true;
        window.removeEventListener("pointermove", onMove, true);
        window.removeEventListener("pointerup", onUp, true);
        window.removeEventListener("pointercancel", onCancel, true);
        window.removeEventListener("keydown", onKey, true);
        window.removeEventListener("blur", onCancel);

        const finalMatch = dragging && commit && ev ? resolveDropAt(ev.clientX, ev.clientY) : null;
        const dropTargetId = finalMatch ? finalMatch.targetId : commit && dragging ? overTargetId : undefined;

        clearAllDropTargets();
        overEl = null;
        overTargetId = undefined;
        ghost?.remove();
        ghost = null;
        el.classList.remove("wb-dragging");
        document.body.classList.remove("wb-is-dragging");

        if (dragging) {
          justDragged = true;
          window.setTimeout(() => {
            justDragged = false;
          }, 0);
        }
        if (dropTargetId !== undefined) {
          performDrop(payload, dropTargetId);
        }
      };

      const onUp = (ev: PointerEvent) => {
        if (ev.pointerId !== pointerId) return;
        finish(ev, true);
      };
      const onCancel = () => finish(null, false);

      window.addEventListener("pointermove", onMove, true);
      window.addEventListener("pointerup", onUp, true);
      window.addEventListener("pointercancel", onCancel, true);
      window.addEventListener("keydown", onKey, true);
      window.addEventListener("blur", onCancel);
    });
  }

  const importInput = h("input", { type: "file", accept: BOARD_FILES });
  hideNow(importInput, true);
  importInput.addEventListener("change", async () => {
    const file = importInput.files?.[0];
    importInput.value = "";
    if (!file) return;
    try {
      await desktop.importWhiteboardFile(uint8ToBase64(await readBoardFile(file)), activeFolderId);
      await refresh(false);
    } catch (err) {
      handleStorageError(err);
    }
  });

  /** One change of the library: the call, then the list as it is now. A failure shows in the banner. */
  const apply = (change: Promise<unknown>): Promise<void> => change.then(() => refresh(false)).catch(handleStorageError);

  function openFolder(id: string | null): void {
    activeFolderId = id;
    renderAll();
  }

  const folderBackBtn = h("button", { type: "button", class: "wb-folder-back" }, icon("chevron-left"));
  hideNow(folderBackBtn, true);
  folderBackBtn.addEventListener("click", () => openFolder(folderById(activeFolderId)?.parentId ?? null));
  const headerHeading = host.headerEl.querySelector<HTMLElement>("h1")!;
  headerHeading.before(folderBackBtn);

  // --- The window that names a folder or a board --------------------------------------------------------------------

  type NameJob = {
    title: string; label: string; value: string; max: number; yes: string;
    /** The color of a folder. A board has none. */
    tone?: FolderTone;
    save: (name: string, tone: FolderTone | undefined) => Promise<unknown>;
  };
  let job: NameJob | undefined;
  let nameWindow: ReturnType<typeof buildNameWindow> | undefined;

  function buildNameWindow() {
    const preview = h("div", { class: "wb-name-preview" });
    const input = textField({}) as HTMLInputElement;
    const swatches = h("div", { class: "wb-name-swatches", role: "group" });
    const problem = h("div");
    hideNow(problem, true);
    const form = h("form", { class: "wb-name-form", id: "wb-name-form" }, preview, input, swatches, problem);
    const yes = h("span");
    const { root: shell, section } = windowShell({
      id: "wb-name-window", class: "wb-name-window", title: "", body: [form],
      footer: h("footer", { class: "action-footer" }, h("span", { class: "action-spacer" }),
        actionButton({ tone: "primary", type: "submit", icon: "check", label: [yes], attributes: { form: "wb-name-form" } })),
    });
    document.querySelector(".workspace")!.append(shell);
    const frame = mountWindow(shell, section.querySelector<HTMLElement>("#wb-name-close")!, { onClose: () => { job = undefined; } });

    function renderTone(): void {
      const tone = job?.tone;
      hideNow(preview, !tone);
      hideNow(swatches, !tone);
      if (!tone) return;
      preview.replaceChildren(folderGraphicSvg(tone));
      const dots = FOLDER_TONE_ORDER.map(name => {
        const dot = h("button", { type: "button", class: "wb-color-dot", "aria-label": tr(FOLDER_PALETTE[name].name), "aria-pressed": String(name === tone) });
        dot.style.background = FOLDER_PALETTE[name].front;
        dot.style.borderColor = FOLDER_PALETTE[name].back;
        dot.addEventListener("click", () => {
          job!.tone = name;
          renderTone();
          swatches.querySelector<HTMLElement>('[aria-pressed="true"]')?.focus();
        });
        return dot;
      });
      swatches.replaceChildren(...dots);
    }

    let saving = false;
    form.addEventListener("submit", async event => {
      event.preventDefault();
      const current = job;
      const name = input.value.trim();
      if (!name) input.focus();
      if (!name || !current || saving) return;
      saving = true;
      try {
        await current.save(name, current.tone);
        if (job === current) frame.close();
        await refresh(false);
      } catch (err) {
        if (job !== current) return handleStorageError(err);
        problem.replaceChildren(notice({ text: errorText(errorCode(err)), tone: "warning", role: "alert" }));
        setHidden(problem, false);
        host.refreshIcons();
      } finally {
        saving = false;
      }
    });

    return (next: NameJob, from: HTMLElement): void => {
      job = next;
      setText(section.querySelector<HTMLElement>("#wb-name-title")!, next.title);
      setText(yes, next.yes);
      input.value = next.value;
      input.maxLength = next.max;
      input.setAttribute("aria-label", next.label);
      input.placeholder = next.label;
      swatches.setAttribute("aria-label", tr("wbFolderColor"));
      hideNow(problem, true);
      renderTone();
      host.refreshIcons();
      frame.open(from, input);
      input.select();
    };
  }

  function askName(next: NameJob, from: HTMLElement): void {
    nameWindow ??= buildNameWindow();
    nameWindow(next, from);
  }

  function askNewFolder(from: HTMLElement, parentId = activeFolderId): void {
    askName({
      title: tr("wbNewFolder"), label: tr("wbNewFolderPrompt"), value: "", max: 120, yes: tr("wbCreateFolder"),
      tone: FOLDER_TONE_ORDER[snapshot.folders.length % FOLDER_TONE_ORDER.length],
      save: (name, tone) => desktop.createWhiteboardFolder(name, tone, parentId),
    }, from);
  }

  let creating = false;
  async function createBoard(): Promise<void> {
    if (creating) return;
    creating = true;
    try {
      const created = await desktop.createWhiteboardBoard(tr("wbUntitled"), activeFolderId, defaultBoardPaper());
      await refresh(false);
      await desktop.openWhiteboardBoard(false, created.summary.id);
    } catch (err) {
      handleStorageError(err);
    } finally {
      creating = false;
    }
  }

  // --- The header, the tabs and the toolbar, made once and drawn again in place, so the focus stays ----------------------

  const annotateWords = h("span");
  const headerMenu = moreMenu({
    label: tr("floatMenu"),
    choices: () => [
      ...(folderDepth(activeFolderId) < MAX_FOLDER_DEPTH
        ? [{ glyph: "folder-plus", label: tr("wbNewFolder"), run: () => askNewFolder(headerMenu.button) }] : []),
      { glyph: "upload", label: tr("wbImport"), run: () => importInput.click() },
    ],
    fail: handleStorageError, refreshIcons: host.refreshIcons,
  });
  host.headerActions.replaceChildren(actionButton({
    icon: "monitor", label: [annotateWords],
    onClick: () => void desktop.startWhiteboardScreen().catch(handleStorageError),
  }), headerMenu.root);

  function renderHeader(): void {
    const folder = folderById(activeFolderId);
    hideNow(folderBackBtn, !folder);
    folderBackBtn.setAttribute("aria-label", tr("wbBackToBoards"));
    setText(headerHeading, folder?.name ?? tr("whiteboard"));
    setText(annotateWords, tr("wbAnnotateScreen"));
    headerMenu.setLabel(tr("floatMenu"));
  }

  const tabs = ([["all", "layout-grid", "wbFilterAll"], ["favorites", "star", "wbFilterFavorites"], ["recents", "clock", "wbFilterRecents"]] as const).map(([id, glyph, key]) => {
    const words = h("span");
    const button = h("button", { type: "button", role: "tab", class: "wb-tab" }, icon(glyph), words);
    button.addEventListener("click", () => {
      filter = id;
      renderAll();
    });
    return { id, key, words, button };
  });
  const tabsRow = segmentsGroup({ name: "tab", class: "tab-segments wb-tabs", fit: true, attributes: { role: "tablist" } });
  tabsRow.append(...tabs.map(tab => tab.button), segmentIndicator());

  function renderTabs(): void {
    for (const { id, key, words, button } of tabs) {
      setText(words, tr(key));
      button.setAttribute("aria-selected", String(filter === id));
    }
  }

  // Full-width search + sort + new folder + grid/list toggle.
  const { field: searchField, input: searchInput } = iconField({
    type: "search",
    label: tr("wbSearchTitles"),
    icon: "search",
    class: "wb-search-field",
  });
  let searchTimer = 0;
  let searchVersion = 0;
  async function updateMatches(): Promise<void> {
    const version = ++searchVersion;
    const rows = searchQuery ? await desktop.searchWhiteboardTitles(searchQuery) : null;
    if (version !== searchVersion) return;
    searchResults = rows;
    renderAll();
  }
  searchInput.addEventListener("input", () => {
    searchQuery = searchInput.value.trim();
    window.clearTimeout(searchTimer);
    ++searchVersion;
    searchTimer = window.setTimeout(() => {
      void updateMatches().catch(handleStorageError);
    }, searchQuery ? 120 : 0);
  });

  const sortWords = h("span");
  const sortBtn: HTMLButtonElement = actionButton({
    icon: "list-filter", label: [sortWords], attributes: { "aria-haspopup": "menu" },
    onClick: () => openMenuAt(sortBtn, {
      label: tr("wbSort"), fail: handleStorageError, refreshIcons: host.refreshIcons,
      choices: (Object.keys(SORTS) as SortMode[]).map(mode => ({
        glyph: mode === sortMode ? "check" : SORTS[mode].glyph, label: tr(SORTS[mode].key),
        run: () => {
          sortMode = mode;
          renderAll();
        },
      })),
    }),
  });
  const newBoardWords = h("span");
  const newBoardBtn = actionButton({
    icon: "file-plus", label: [newBoardWords], tone: "primary",
    // A double click asks for one board, also when the first is made between the two presses.
    onClick: event => { if (event.detail < 2) void createBoard(); },
  });
  const newFolderBtn = iconButton({ icon: "folder-plus", label: tr("wbNewFolder"), class: "wb-toolbar-icon-btn", onClick: () => askNewFolder(newFolderBtn.button) });
  const views = ([["grid", "layout-grid", "wbGridView"], ["list", "list", "wbListView"]] as const).map(([mode, glyph, key]) => ({
    mode, key,
    piece: iconButton({
      icon: glyph, label: tr(key), class: "wb-view-btn",
      onClick() {
        viewMode = mode;
        renderAll();
      },
    }),
  }));

  function renderToolbar(): void {
    setText(sortWords, tr(SORTS[sortMode].key));
    // Recents keep one order: the last opened first.
    hideNow(sortBtn, filter === "recents" && !searchQuery);
    setText(newBoardWords, tr("wbNewBoard"));
    newFolderBtn.setLabel(tr("wbNewFolder"));
    newFolderBtn.disable(folderDepth(activeFolderId) < MAX_FOLDER_DEPTH ? undefined : errorText("whiteboardFolderDepthLimit"));
    for (const { mode, key, piece } of views) {
      piece.setLabel(tr(key));
      piece.button.setAttribute("aria-pressed", String(viewMode === mode));
    }
  }

  const breadcrumbsRow = h("nav", { class: "wb-breadcrumbs" });
  hideNow(breadcrumbsRow, true);
  const errorBannerWrap = h("div", { class: "wb-lib-banner" });
  hideNow(errorBannerWrap, true);
  const gallerySection = h("section", { class: "wb-gallery-section" });

  function renderBreadcrumbs(): void {
    const chain = folderBreadcrumbChain(activeFolderId);
    hideNow(breadcrumbsRow, !chain.length);
    breadcrumbsRow.setAttribute("aria-label", tr("wbFolderPath"));
    const crumb = (words: string, folderId: string | null, current: boolean, glyph?: string): HTMLElement => {
      const button = h("button", { type: "button", class: "wb-crumb-btn", "aria-current": current ? "location" : undefined },
        glyph ? icon(glyph) : undefined, h("span", {}, words));
      if (!current) {
        button.addEventListener("click", () => openFolder(folderId));
        attachDropTarget(button, folderId);
      }
      return button;
    };
    breadcrumbsRow.replaceChildren(...(chain.length ? [crumb(tr("whiteboard"), null, false, "home")] : []), ...chain.flatMap((folder, index) => [
      h("span", { class: "wb-crumb-sep", "aria-hidden": "true" }, icon("chevron-right")),
      crumb(folder.name, folder.id, index === chain.length - 1),
    ]));
  }

  root.replaceChildren(
    importInput,
    tabsRow,
    h("div", { class: "wb-search-row" }, searchField,
      h("div", { class: "wb-toolbar-extra" }, sortBtn, newBoardBtn, newFolderBtn.root, h("div", { class: "wb-view-toggle" }, ...views.map(view => view.piece.root)))),
    breadcrumbsRow,
    errorBannerWrap,
    gallerySection,
  );

  // --- What went wrong ---------------------------------------------------------------------------------------------------

  function handleStorageError(err: unknown): void {
    keyError = errorCode(err);
    renderBanner();
  }

  function errorText(code: string): string {
    return fill(tr(ERROR_WORDS[code] ?? "wbStorageError"), { count: MAX_FOLDER_DEPTH });
  }

  function renderBanner(): void {
    setHidden(errorBannerWrap, !keyError);
    if (!keyError) return;
    // What a new read of the library cannot change is only closed. A library of a newer version offers nothing.
    const action = keyError === "whiteboardNewerVersion" ? undefined
      : REFUSALS.has(keyError) ? actionButton({ icon: "x", label: tr("close"), onClick() { keyError = null; renderBanner(); } })
      : actionButton({ icon: "refresh-cw", label: tr("deviceTryAgain"), onClick: () => void refresh(false) });
    errorBannerWrap.replaceChildren(notice({ text: errorText(keyError), tone: "warning", action, role: "alert" }));
    host.refreshIcons();
  }

  // --- The gallery ---------------------------------------------------------------------------------------------------

  function formatTimestamp(timestamp: number): string {
    const seconds = timestamp / 1000;
    const locale = isEs() ? "es" : "en";
    return new Date(timestamp).getFullYear() === new Date().getFullYear()
      ? formatRecent(seconds, locale, { today: tr("homeToday"), yesterday: tr("homeYesterday") })
      : formatMeetingDate(seconds, locale);
  }

  function sortedBoards(list: WhiteboardBoardSummary[]): WhiteboardBoardSummary[] {
    return [...list].sort(sortMode === "title" ? (a, b) => a.title.localeCompare(b.title, isEs() ? "es" : "en")
      : sortMode === "created" ? (a, b) => b.createdAt - a.createdAt
      : (a, b) => b.updatedAt - a.updatedAt);
  }

  /** The places a board or a folder may move to, as the tree shows them, opened where its More menu was. */
  function openMoveMenu(from: HTMLElement, name: string, current: string | null, allowed: (id: string) => boolean, move: (target: string | null) => Promise<unknown>): void {
    const place = (id: string | null, label: string, glyph: string, depth = 0): MenuChoice =>
      ({ glyph: id === current ? "check" : glyph, label, depth, run: () => (id === current ? undefined : apply(move(id))) });
    const at = from.getBoundingClientRect();
    openContextMenu({
      at: { x: at.left, y: at.bottom + 6 }, from, label: `${tr("wbMoveTo")} ${name}`, fail: handleStorageError, refreshIcons: host.refreshIcons,
      choices: [place(null, tr("wbRoot"), "home"), ...orderedFolderTree()
        .filter(({ folder }) => folder.id === current || allowed(folder.id))
        .map(({ folder, depth }) => place(folder.id, folder.name, "folder", depth))],
    });
  }

  function folderChoices(folder: WhiteboardFolder, tone: FolderTone, from: HTMLElement): MenuChoice[] {
    return [
      { glyph: "folder-open", label: tr("open"), run: () => openFolder(folder.id) },
      ...(folderDepth(folder.id) < MAX_FOLDER_DEPTH
        ? [{ glyph: "folder-plus", label: tr("wbNewSubfolder"), run: () => askNewFolder(from, folder.id) }] : []),
      {
        glyph: "square-pen", label: tr("wbEditFolder"),
        run: () => askName({
          title: tr("wbEditFolder"), label: tr("wbNewFolderPrompt"), value: folder.name, max: 120, yes: tr("save"), tone,
          save: (name, color) => desktop.renameWhiteboardFolder(folder.id, name, color),
        }, from),
      },
      {
        glyph: "folder-input", label: tr("wbMoveTo"),
        run: () => openMoveMenu(from, folder.name, folder.parentId ?? null, id => canDropOnTarget({ kind: "folder", id: folder.id }, id),
          target => desktop.moveWhiteboardFolder(folder.id, target)),
      },
      {
        glyph: "trash-2", label: tr("remove"), rule: true, danger: true, question: tr("wbDeleteFolderAsk"), detail: tr("wbDeleteFolderDetail"),
        run: () => apply(desktop.deleteWhiteboardFolder(folder.id)),
      },
    ];
  }

  const toggleFavorite = (board: WhiteboardBoardSummary) => apply(desktop.updateWhiteboardBoardMeta(board.id, { favorite: !board.favorite }));
  const openBoard = (board: WhiteboardBoardSummary) => desktop.openWhiteboardBoard(false, board.id).then(() => {}, handleStorageError);

  async function duplicateBoard(board: WhiteboardBoardSummary): Promise<void> {
    const name = fill(tr("wbCopyTitle"), { title: board.title });
    const { document } = await desktop.openWhiteboardBoardRecord(board.id);
    const created = await desktop.createWhiteboardBoard(name, board.folderId);
    await desktop.saveWhiteboardBoard(created.summary.id, created.summary.revision, { ...document, name });
  }

  function boardChoices(board: WhiteboardBoardSummary, from: HTMLElement): MenuChoice[] {
    return [
      { glyph: "external-link", label: tr("open"), run: () => openBoard(board) },
      {
        glyph: "square-pen", label: tr("wbRename"),
        run: () => askName({
          title: tr("wbRenameBoard"), label: tr("wbBoardName"), value: board.title, max: 160, yes: tr("save"),
          save: title => desktop.updateWhiteboardBoardMeta(board.id, { title }),
        }, from),
      },
      {
        glyph: "folder-input", label: tr("wbMoveTo"),
        run: () => openMoveMenu(from, board.title, board.folderId ?? null, () => true, folderId => desktop.updateWhiteboardBoardMeta(board.id, { folderId })),
      },
      { glyph: "star", label: tr(board.favorite ? "wbUnfavorite" : "wbFavorite"), run: () => toggleFavorite(board) },
      { glyph: "copy", label: tr("wbDuplicate"), rule: true, run: () => apply(duplicateBoard(board)) },
      {
        glyph: "download", label: tr("wbExportConfirm"), question: tr("wbExportUnencryptedAsk"), detail: tr("wbExportUnencryptedDetail"),
        run: async () => { await desktop.saveWhiteboardExportFile(board.id, `${board.title}.lwboard`); },
      },
      {
        glyph: "trash-2", label: tr("remove"), rule: true, danger: true, question: tr("wbDeleteBoardAsk"),
        run: () => apply(desktop.deleteWhiteboardBoard(board.id)),
      },
    ];
  }

  /** A folder or a board in the gallery: what opens it, its More menu (also its secondary click), and its place to drag from. */
  function buildEntry(entry: {
    kind: "board" | "folder"; id: string; name: string; meta: string; picture: HTMLElement; options: string;
    choices: (from: HTMLElement) => MenuChoice[]; open: () => void; favorite?: HTMLElement;
  }): HTMLElement {
    const list = viewMode === "list";
    const more = moreMenu({
      label: entry.options, class: list ? undefined : "wb-tile-corner-btn", fromStart: !list && entry.kind === "board",
      choices: () => entry.choices(more.button), fail: handleStorageError, refreshIcons: host.refreshIcons,
    });
    const title = h("span", { class: list ? "wb-board-row-title" : "wb-tile-title" }, entry.name);
    const meta = h("span", { class: list ? "wb-board-row-meta" : "wb-tile-sub" }, entry.meta);
    const trigger = h("button", { type: "button", class: list ? "wb-board-open" : "wb-tile-trigger" }, entry.picture,
      ...(list ? [h("span", { class: "wb-board-row-text" }, title, meta)] : [title, meta]));
    trigger.addEventListener("click", entry.open);
    const controls = [entry.favorite, more.root];
    const node = h(list ? "div" : "article", {
      class: list ? "wb-board-row" : `wb-tile wb-tile-${entry.kind}`, [`data-${entry.kind}-id`]: entry.id,
    }, trigger, ...(list ? [h("div", { class: "wb-list-actions" }, ...controls)] : controls));
    withContextMenu(node, { label: () => entry.options, choices: () => entry.choices(more.button), fail: handleStorageError, refreshIcons: host.refreshIcons });
    attachDraggable(node, { kind: entry.kind, id: entry.id }, entry.name);
    return node;
  }

  function folderMeta(folder: WhiteboardFolder): string {
    const boards = snapshot.boards.filter(b => b.folderId === folder.id).length;
    const folders = snapshot.folders.filter(f => (f.parentId ?? null) === folder.id).length;
    const count = (value: number, one: Message, many: Message) => (value === 1 ? tr(one) : fill(tr(many), { count: value }));
    return `${formatTimestamp(folder.updatedAt)} · ${[
      ...(folders ? [count(folders, "wbOneFolder", "wbFolders")] : []),
      ...(boards || !folders ? [count(boards, "wbOneBoard", "wbBoards")] : []),
    ].join(", ")}`;
  }

  function buildFolder(folder: WhiteboardFolder, tone: FolderTone, meta: string): HTMLElement {
    const node = buildEntry({
      kind: "folder", id: folder.id, name: folder.name, meta, options: fill(tr("wbFolderOptions"), { name: folder.name }),
      picture: h("span", { class: viewMode === "list" ? "wb-list-folder-mini" : "wb-tile-visual wb-tile-visual-folder" }, folderGraphicSvg(tone)),
      choices: from => folderChoices(folder, tone, from), open: () => openFolder(folder.id),
    });
    attachDropTarget(node, folder.id);
    return node;
  }

  function buildBoard(board: WhiteboardBoardSummary, meta: string): HTMLElement {
    const list = viewMode === "list";
    const image = h("img", {
      class: "wb-thumb-img",
      ...(native ? { src: `board-asset://preview/${board.id}?v=${board.revision}` } : { hidden: true }),
      alt: "",
      loading: "lazy",
      draggable: "false",
    });
    image.addEventListener("error", () => hideNow(image, true));
    const favorite = iconButton({
      icon: "star", label: tr(board.favorite ? "wbUnfavorite" : "wbFavorite"),
      class: `${list ? "" : "wb-tile-corner-btn "}wb-fav-btn`, attributes: { "aria-pressed": String(board.favorite) },
      onClick: () => void toggleFavorite(board),
    });
    return buildEntry({
      kind: "board", id: board.id, name: board.title, meta, options: fill(tr("wbBoardOptions"), { name: board.title }),
      picture: list ? h("span", { class: "wb-board-thumb-mini" }, image)
        : h("span", { class: "wb-tile-visual wb-tile-visual-board" }, image, h("span", { class: "wb-board-ledge", "aria-hidden": "true" })),
      choices: from => boardChoices(board, from), open: () => void openBoard(board), favorite: favorite.root,
    });
  }

  function visibleBoards(): WhiteboardBoardSummary[] {
    const here = (list: WhiteboardBoardSummary[]) => (activeFolderId ? list.filter(b => b.folderId === activeFolderId) : list);
    if (searchResults) return sortedBoards(here(searchResults));
    if (filter === "recents") return here(snapshot.recents);
    if (filter === "favorites") return sortedBoards(here(snapshot.favorites));
    return sortedBoards(snapshot.boards.filter(b => (b.folderId ?? null) === activeFolderId));
  }

  /** What the gallery shows now, by board or folder, with everything its tile says. A tile that says the same is kept. */
  let tiles = new Map<string, { says: string; node: HTMLElement }>();
  const gallery = h("div");

  function renderGallery(): void {
    // Until the first list arrives nobody knows whether there are boards.
    if (!loaded) return;
    const list = viewMode === "list";
    const next: typeof tiles = new Map();
    const keep = (id: string, content: unknown[], build: () => HTMLElement): void => {
      const says = JSON.stringify([viewMode, isEs(), ...content]);
      const known = tiles.get(id);
      next.set(id, known?.says === says ? known : { says, node: build() });
    };
    for (const board of visibleBoards()) {
      const folder = list && !activeFolderId ? folderById(board.folderId)?.name : undefined;
      const meta = [folder, formatTimestamp(board.updatedAt)].filter(Boolean).join(" · ");
      keep(board.id, [board, meta], () => buildBoard(board, meta));
    }
    if (!searchQuery && filter === "all") {
      snapshot.folders.filter(f => (f.parentId ?? null) === activeFolderId).forEach((folder, index) => {
        const meta = folderMeta(folder);
        const tone = resolveTone(folder.color, index);
        keep(folder.id, [folder, meta, tone], () => buildFolder(folder, tone, meta));
      });
    }

    // The focus stays on the same control of the same tile, or goes to the tile that took its place.
    const controls = (node: HTMLElement) => [...node.querySelectorAll<HTMLElement>("button:not(.menu-item)")];
    const focused = document.activeElement as HTMLElement | null;
    const before = [...tiles].findIndex(([, { node }]) => node.contains(focused));
    const [id, was] = [...tiles][before] ?? [];
    const place = was ? controls(was.node).indexOf(focused!) : -1;
    tiles = next;
    const nodes = [...next.values()].map(tile => tile.node);
    gallery.className = list ? "wb-board-list" : "wb-gallery-grid";
    const shown = new Set<Element>(nodes);
    for (const child of [...gallery.children]) if (!shown.has(child)) child.remove();
    nodes.forEach((node, index) => {
      if (gallery.children[index] !== node) gallery.insertBefore(node, gallery.children[index] ?? null);
    });
    if (nodes.length) {
      if (!gallery.isConnected) gallerySection.replaceChildren(gallery);
    } else {
      const [title, text]: [Message, Message] = searchQuery ? ["wbNoSearchMatches", "wbNoSearchMatchesText"]
        : filter === "favorites" ? ["wbEmptyFavorites", "wbEmptyFavoritesText"] : ["wbEmptyTitle", "wbEmptyText"];
      gallerySection.replaceChildren(emptyState({ icon: "pen-tool", title: tr(title), text: tr(text) }));
    }
    if (!was || document.activeElement === focused) return;
    const same = id ? next.get(id)?.node : undefined;
    const neighbour = nodes[Math.min(before, nodes.length - 1)];
    (same ? controls(same)[place] : neighbour ? controls(neighbour)[0] : newBoardBtn)?.focus({ preventScroll: true });
  }

  function renderAll(): void {
    if (loaded && !folderById(activeFolderId)) activeFolderId = null;
    renderHeader();
    renderTabs();
    renderToolbar();
    renderBreadcrumbs();
    renderBanner();
    renderGallery();
    host.refreshIcons();
  }

  async function refresh(automatic = false): Promise<void> {
    try {
      snapshot = await desktop.listWhiteboardLibrary(automatic);
      loaded = true;
      keyError = null;
      window.clearTimeout(searchTimer);
      await updateMatches();
    } catch (err) {
      handleStorageError(err);
    }
  }

  function retranslate(): void {
    searchInput.placeholder = tr("wbSearchTitles");
    searchInput.setAttribute("aria-label", tr("wbSearchTitles"));
    renderAll();
  }

  renderAll();
  return { refresh, retranslate };
}
