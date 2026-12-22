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
 * - Spacious `<dialog>` modals for creating/editing folders (with 6 folder colors & live preview)
 *   and renaming boards — never cramped inline inputs, zero `window.prompt()`.
 */
import { boardImportMessage, readBoardFile } from "./engine/media";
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
import { h, icon } from "../ui/dom";
import { hideNow, setHidden } from "../ui/motion";
import {
  actionButton,
  confirmCard,
  emptyState,
  iconButton,
  iconField,
  segmentIndicator,
  segmentsGroup,
  notice,
} from "../ui/ui";
import { uint8ToBase64 } from "./engine/capture-preview";

export type LibraryHost = {
  translate: (key: Message) => string;
  refreshIcons: () => void;
  headerActions?: HTMLElement;
  headerEl?: HTMLElement;
};

type FilterTab = "all" | "favorites" | "recents";
type SortMode = "edited" | "title" | "created";
type ViewMode = "grid" | "list";
type FolderTone = "blue" | "green" | "purple" | "teal" | "amber" | "rose";

export type WhiteboardLibraryHandle = {
  refresh(automatic?: boolean): Promise<void>;
  retranslate(): void;
};

const FOLDER_PALETTE: Record<FolderTone, { back: string; front: string; highlight: string; en: string; es: string }> = {
  blue: { back: "#4a97f5", front: "#76b9ff", highlight: "#95cbff", en: "Blue", es: "Azul" },
  green: { back: "#69d858", front: "#9ef48c", highlight: "#bbf8ae", en: "Green", es: "Verde" },
  purple: { back: "#9f6af0", front: "#c796f8", highlight: "#d8b4fb", en: "Purple", es: "Morado" },
  teal: { back: "#30b999", front: "#6be0c2", highlight: "#8fecda", en: "Teal", es: "Turquesa" },
  amber: { back: "#e39b2e", front: "#ffd07b", highlight: "#ffdfa2", en: "Amber", es: "Ámbar" },
  rose: { back: "#e66c8e", front: "#ffa3bc", highlight: "#ffbfd0", en: "Rose", es: "Rosa" },
};

const FOLDER_TONE_ORDER: readonly FolderTone[] = ["blue", "green", "purple", "teal", "amber", "rose"];
const MAX_FOLDER_DEPTH = 5;

type DragPayload = { kind: "board" | "folder"; id: string };
type MenuAnchor = HTMLElement | { x: number; y: number; fallbackEl: HTMLElement };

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
  const t = (en: string, es: string) => (isEs() ? es : en);

  let snapshot: WhiteboardLibrarySnapshot = { folders: [], boards: [], recents: [], favorites: [] };
  let filter: FilterTab = "all";
  let sortMode: SortMode = "edited";
  let viewMode: ViewMode = "grid";
  let activeFolderId: string | null = null;
  let searchQuery = "";
  let searchResults: WhiteboardBoardSummary[] | null = null;
  let keyError: string | null = null;
  let activeMenu: HTMLElement | null = null;
  let closeActiveMenu: (() => void) | null = null;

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
    if (payload.kind === "board") {
      void desktop
        .updateWhiteboardBoardMeta(payload.id, { folderId: targetFolderId })
        .then(() => refresh(false))
        .catch(err => handleStorageError(err));
    } else {
      void desktop
        .moveWhiteboardFolder(payload.id, targetFolderId)
        .then(() => refresh(false))
        .catch(err => handleStorageError(err));
    }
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
    const targetName = targetFolderId ? folderById(targetFolderId)?.name : tr("whiteboard");
    el.dataset.wbDropTarget = targetFolderId ?? "__root__";
    el.dataset.dropLabel = targetName
      ? t(`Move into ${targetName}`, `Mover a ${targetName}`)
      : t("Move here", "Mover aquí");
  }

  function attachDraggable(el: HTMLElement, payload: DragPayload, label: string): void {
    el.setAttribute("draggable", "false");
    el.addEventListener("dragstart", ev => ev.preventDefault());

    el.addEventListener("pointerdown", down => {
      if (down.button !== 0 || down.ctrlKey || down.metaKey) return;
      const origin = down.target as HTMLElement | null;
      if (origin?.closest(".wb-tile-corner-btn, .wb-list-actions, input, select")) return;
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
          dismissMenu();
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

  const importInput = h("input", { type: "file", accept: ".lwboard,application/json" });
  hideNow(importInput, true);
  importInput.addEventListener("change", async () => {
    const file = importInput.files?.[0];
    importInput.value = "";
    if (!file) return;
    try {
      const folderId = activeFolderId;
      await desktop.importWhiteboardFile(uint8ToBase64(await readBoardFile(file)), folderId);
      await refresh(false);
    } catch (err) {
      handleStorageError(err);
    }
  });

  const fallbackHeaderActions = h("div", { class: "wb-header-actions" });
  const headerActionsSlot = host.headerActions ?? fallbackHeaderActions;

  const folderBackBtn = h("button", { type: "button", class: "wb-folder-back" }, icon("chevron-left"));
  hideNow(folderBackBtn, true);
  folderBackBtn.addEventListener("click", () => {
    const cur = folderById(activeFolderId);
    activeFolderId = cur?.parentId ?? null;
    renderAll();
  });
  const headerHeading = host.headerEl?.querySelector<HTMLElement>("h1") ?? null;
  if (headerHeading) {
    headerHeading.before(folderBackBtn);
  }

  function dismissMenu(): void {
    closeActiveMenu?.();
    closeActiveMenu = null;
    activeMenu?.remove();
    activeMenu = null;
  }

  function anchorElementOf(anchor: MenuAnchor): HTMLElement {
    return anchor instanceof HTMLElement ? anchor : anchor.fallbackEl;
  }

  function openAnchoredMenu(anchor: MenuAnchor, build: (menu: HTMLElement) => void): void {
    const isPoint = !(anchor instanceof HTMLElement);
    const sameAnchor =
      !isPoint && activeMenu?.dataset.anchorId && activeMenu.dataset.anchorId === anchor.dataset.menuAnchorId;
    dismissMenu();
    if (sameAnchor) return;

    const anchorEl = anchorElementOf(anchor);
    const anchorId = anchorEl.dataset.menuAnchorId || `wb-m-${Math.random().toString(36).slice(2, 8)}`;
    anchorEl.dataset.menuAnchorId = anchorId;

    const menu = h("div", { class: "wb-float-menu", role: "menu" });
    menu.dataset.anchorId = anchorId;
    build(menu);
    document.body.append(menu);
    activeMenu = menu;
    host.refreshIcons();

    const mw = menu.offsetWidth || 210;
    const mh = menu.offsetHeight || 180;
    let left: number;
    let top: number;
    if (isPoint) {
      left = Math.max(10, Math.min(window.innerWidth - mw - 10, anchor.x));
      top = anchor.y + mh <= window.innerHeight - 10 ? anchor.y : Math.max(10, anchor.y - mh);
    } else {
      const rect = anchor.getBoundingClientRect();
      left = Math.max(10, Math.min(window.innerWidth - mw - 10, rect.right - mw));
      const below = rect.bottom + 6;
      top = below + mh <= window.innerHeight - 10 ? below : Math.max(10, rect.top - mh - 6);
    }
    menu.style.left = `${Math.round(left)}px`;
    menu.style.top = `${Math.round(top)}px`;

    const onDown = (ev: PointerEvent) => {
      const target = ev.target as Node | null;
      if (!target || menu.contains(target) || (!isPoint && anchor.contains(target))) return;
      dismissMenu();
    };
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") {
        ev.preventDefault();
        dismissMenu();
      }
    };
    document.addEventListener("pointerdown", onDown, true);
    window.addEventListener("keydown", onKey, true);
    closeActiveMenu = () => {
      document.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("keydown", onKey, true);
    };
  }

  function menuRow(glyph: string, label: string, onClick: () => void, danger = false): HTMLButtonElement {
    const btn = h(
      "button",
      {
        type: "button",
        role: "menuitem",
        class: danger ? "wb-menu-item wb-menu-danger" : "wb-menu-item",
      },
      icon(glyph),
      h("span", {}, label),
    ) as HTMLButtonElement;
    btn.addEventListener("click", () => {
      dismissMenu();
      onClick();
    });
    return btn;
  }

  /** Spacious centered modal for creating or editing a folder (with live folder preview & color swatches). */
  function openFolderDialog(
    existing?: WhiteboardFolder,
    indexForDefault = 0,
    parentIdOverride?: string | null,
  ): void {
    dismissMenu();
    const targetParentId = existing
      ? existing.parentId ?? null
      : parentIdOverride !== undefined
        ? parentIdOverride
        : activeFolderId;
    if (!existing && targetParentId && folderDepth(targetParentId) >= MAX_FOLDER_DEPTH) {
      handleStorageError("whiteboardFolderDepthLimit");
      return;
    }
    const prev = document.querySelector<HTMLDialogElement>("dialog.wb-modal-dialog");
    prev?.close();
    prev?.remove();

    let chosenTone: FolderTone = existing
      ? resolveTone(existing.color, indexForDefault)
      : FOLDER_TONE_ORDER[snapshot.folders.length % FOLDER_TONE_ORDER.length];

    const dialog = document.createElement("dialog");
    dialog.className = "wb-modal-dialog";

    const head = h(
      "div",
      { class: "wb-modal-head" },
      h(
        "h2",
        {},
        existing ? t("Edit folder", "Editar carpeta") : tr("wbNewFolder"),
      ),
    );
    const closeBtn = iconButton({
      icon: "x",
      label: t("Close", "Cerrar"),
      onClick: () => dialog.close(),
    });
    head.append(closeBtn.root);

    const previewWrap = h("div", { class: "wb-modal-folder-preview" });
    const renderPreview = () => {
      previewWrap.replaceChildren(folderGraphicSvg(chosenTone));
    };
    renderPreview();

    const nameInput = h("input", {
      type: "text",
      class: "wb-modal-input",
      value: existing?.name ?? "",
      placeholder: tr("wbNewFolderPrompt"),
      maxlength: "120",
      "aria-label": tr("wbNewFolderPrompt"),
    }) as HTMLInputElement;

    const swatches = h("div", { class: "wb-modal-swatches", role: "radiogroup", "aria-label": t("Folder color", "Color de carpeta") });
    const renderSwatches = () => {
      const buttons = FOLDER_TONE_ORDER.map(tone => {
        const meta = FOLDER_PALETTE[tone];
        const b = h("button", {
          type: "button",
          class: tone === chosenTone ? "wb-color-dot wb-color-dot-on" : "wb-color-dot",
          "aria-label": t(meta.en, meta.es),
          "aria-pressed": String(tone === chosenTone),
        }) as HTMLButtonElement;
        b.style.background = meta.front;
        b.style.borderColor = meta.back;
        b.addEventListener("click", () => {
          chosenTone = tone;
          renderPreview();
          renderSwatches();
        });
        return b;
      });
      swatches.replaceChildren(...buttons);
    };
    renderSwatches();

    const submit = async () => {
      const name = nameInput.value.trim();
      if (!name) {
        nameInput.focus();
        return;
      }
      saveBtn.disabled = true;
      try {
        if (existing) {
          await desktop.renameWhiteboardFolder(existing.id, name, chosenTone);
        } else {
          await desktop.createWhiteboardFolder(name, chosenTone, targetParentId);
        }
        dialog.close();
        await refresh(false);
      } catch (err) {
        saveBtn.disabled = false;
        handleStorageError(err);
      }
    };

    const form = h("form", { class: "wb-modal-form" }, previewWrap, nameInput, swatches);
    const cancelBtn = actionButton({
      label: t("Cancel", "Cancelar"),
      tone: "secondary",
      onClick: () => dialog.close(),
    });
    const saveBtn = actionButton({
      label: existing ? t("Save", "Guardar") : t("Create folder", "Crear carpeta"),
      tone: "primary",
      onClick: () => void submit(),
    });
    form.addEventListener("submit", ev => {
      ev.preventDefault();
      void submit();
    });

    const footer = h("div", { class: "wb-modal-footer" }, cancelBtn, saveBtn);
    dialog.append(head, form, footer);
    dialog.addEventListener("close", () => dialog.remove());
    document.body.append(dialog);
    host.refreshIcons();
    dialog.showModal();
    nameInput.focus();
    nameInput.select();
  }

  /** Spacious centered modal for renaming a board without cramped card clipping. */
  function openRenameBoardDialog(board: WhiteboardBoardSummary): void {
    dismissMenu();
    const prev = document.querySelector<HTMLDialogElement>("dialog.wb-modal-dialog");
    prev?.close();
    prev?.remove();

    const dialog = document.createElement("dialog");
    dialog.className = "wb-modal-dialog";

    const head = h("div", { class: "wb-modal-head" }, h("h2", {}, t("Rename board", "Cambiar nombre")));
    const closeBtn = iconButton({
      icon: "x",
      label: t("Close", "Cerrar"),
      onClick: () => dialog.close(),
    });
    head.append(closeBtn.root);

    const nameInput = h("input", {
      type: "text",
      class: "wb-modal-input",
      value: board.title,
      placeholder: t("Board name", "Nombre de la pizarra"),
      maxlength: "160",
      "aria-label": t("Board name", "Nombre de la pizarra"),
    }) as HTMLInputElement;

    const submit = async () => {
      const next = nameInput.value.trim();
      if (!next) {
        nameInput.focus();
        return;
      }
      saveBtn.disabled = true;
      try {
        await desktop.updateWhiteboardBoardMeta(board.id, { title: next });
        dialog.close();
        await refresh(false);
      } catch (err) {
        saveBtn.disabled = false;
        handleStorageError(err);
      }
    };

    const form = h("form", { class: "wb-modal-form" }, nameInput);
    const cancelBtn = actionButton({
      label: t("Cancel", "Cancelar"),
      tone: "secondary",
      onClick: () => dialog.close(),
    });
    const saveBtn = actionButton({
      label: t("Save", "Guardar"),
      tone: "primary",
      onClick: () => void submit(),
    });
    form.addEventListener("submit", ev => {
      ev.preventDefault();
      void submit();
    });

    const footer = h("div", { class: "wb-modal-footer" }, cancelBtn, saveBtn);
    dialog.append(head, form, footer);
    dialog.addEventListener("close", () => dialog.remove());
    document.body.append(dialog);
    host.refreshIcons();
    dialog.showModal();
    nameInput.focus();
    nameInput.select();
  }

  function createBoard(): void {
    void desktop
      .createWhiteboardBoard(tr("wbUntitled"), activeFolderId, defaultBoardPaper())
      .then(async created => {
        await refresh(false);
        await desktop.openWhiteboardBoard(false, created.summary.id);
      })
      .catch(err => handleStorageError(err));
  }

  function renderHeader(): void {
    const activeFolder = activeFolderId ? snapshot.folders.find(f => f.id === activeFolderId) ?? null : null;
    if (headerHeading) {
      if (activeFolder) {
        hideNow(folderBackBtn, false);
        folderBackBtn.setAttribute("aria-label", t("Back to Boards", "Volver a Pizarras"));
        headerHeading.textContent = activeFolder.name;
      } else {
        hideNow(folderBackBtn, true);
        headerHeading.textContent = tr("whiteboard");
      }
    }

    const annotateBtn = actionButton({
      icon: "monitor",
      label: tr("wbAnnotateScreen"),
      tone: "secondary",
      onClick: () => void desktop.startWhiteboardScreen().catch(err => handleStorageError(err)),
    });
    const canCreateSubfolder = folderDepth(activeFolderId) < MAX_FOLDER_DEPTH;
    const moreBtn = iconButton({
      icon: "ellipsis",
      label: t("More options", "Más opciones"),
      onClick() {
        openAnchoredMenu(moreBtn.button, menu => {
          if (canCreateSubfolder) {
            menu.append(menuRow("folder-plus", tr("wbNewFolder"), () => openFolderDialog()));
          }
          menu.append(
            menuRow("upload", t("Import .lwboard…", "Importar .lwboard…"), () => importInput.click()),
          );
        });
      },
    });
    headerActionsSlot.replaceChildren(annotateBtn, moreBtn.root);
  }

  // Underline filter tabs with icons (`All`, `Favorites`, `Recents`).
  const tabsRow = segmentsGroup({
    name: "tab",
    class: "tab-segments wb-tabs",
    fit: true,
    attributes: { role: "tablist" },
  });
  const underline = segmentIndicator();
  function renderTabs(): void {
    const specs: { id: FilterTab; glyph: string; label: string }[] = [
      { id: "all", glyph: "layout-grid", label: tr("wbFilterAll") },
      { id: "favorites", glyph: "star", label: tr("wbFilterFavorites") },
      { id: "recents", glyph: "clock", label: tr("wbFilterRecents") },
    ];
    const buttons = specs.map(spec => {
      const active = filter === spec.id;
      const btn = h(
        "button",
        {
          type: "button",
          role: "tab",
          class: "wb-tab",
          "aria-selected": String(active),
        },
        icon(spec.glyph),
        h("span", {}, spec.label),
      );
      btn.addEventListener("click", () => {
        filter = spec.id;
        renderAll();
      });
      return btn;
    });
    tabsRow.replaceChildren(...buttons, underline);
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

  const toolbarExtra = h("div", { class: "wb-toolbar-extra" });
  function renderToolbarExtra(): void {
    const sortLabel =
      sortMode === "edited"
        ? t("Last edited", "Última edición")
        : sortMode === "title"
          ? t("Title A–Z", "Título A–Z")
          : t("Newest", "Más recientes");
    const sortBtn = actionButton({
      icon: "list-filter",
      label: sortLabel,
      tone: "secondary",
      onClick() {
        openAnchoredMenu(sortBtn, menu => {
          menu.append(
            menuRow("clock", t("Last edited", "Última edición"), () => {
              sortMode = "edited";
              renderAll();
            }),
            menuRow("list-filter", t("Title A–Z", "Título A–Z"), () => {
              sortMode = "title";
              renderAll();
            }),
            menuRow("star", t("Newest", "Más recientes"), () => {
              sortMode = "created";
              renderAll();
            }),
          );
        });
      },
    });
    const canCreateSubfolder = folderDepth(activeFolderId) < MAX_FOLDER_DEPTH;
    const newBoardBtn = actionButton({
      icon: "file-plus",
      label: tr("wbNewBoard"),
      tone: "primary",
      onClick: createBoard,
    });
    const newFolderBtn = iconButton({
      icon: "folder-plus",
      label: canCreateSubfolder
        ? tr("wbNewFolder")
        : t(`Maximum folder depth (${MAX_FOLDER_DEPTH}) reached`, `Profundidad máxima de carpetas (${MAX_FOLDER_DEPTH}) alcanzada`),
      class: "wb-toolbar-icon-btn",
      onClick: () => openFolderDialog(),
    });
    newFolderBtn.button.disabled = !canCreateSubfolder;
    const gridBtn = iconButton({
      icon: "layout-grid",
      label: t("Grid view", "Vista en cuadrícula"),
      class: viewMode === "grid" ? "wb-view-btn wb-view-active" : "wb-view-btn",
      onClick() {
        viewMode = "grid";
        renderAll();
      },
    });
    const listBtn = iconButton({
      icon: "list",
      label: t("List view", "Vista en lista"),
      class: viewMode === "list" ? "wb-view-btn wb-view-active" : "wb-view-btn",
      onClick() {
        viewMode = "list";
        renderAll();
      },
    });
    const viewSwitch = h("div", { class: "wb-view-toggle" }, gridBtn.root, listBtn.root);
    toolbarExtra.replaceChildren(sortBtn, newBoardBtn, newFolderBtn.root, viewSwitch);
  }

  const searchBarRow = h("div", { class: "wb-search-row" }, searchField, toolbarExtra);
  const breadcrumbsRow = h("nav", {
    class: "wb-breadcrumbs",
    "aria-label": t("Folder path", "Ruta de carpetas"),
  });
  hideNow(breadcrumbsRow, true);
  const errorBannerWrap = h("div", { class: "wb-lib-banner" });
  hideNow(errorBannerWrap, true);
  const gallerySection = h("section", { class: "wb-gallery-section" });

  function renderBreadcrumbs(): void {
    if (!activeFolderId) {
      breadcrumbsRow.replaceChildren();
      hideNow(breadcrumbsRow, true);
      return;
    }
    const chain = folderBreadcrumbChain(activeFolderId);
    if (!chain.length) {
      activeFolderId = null;
      breadcrumbsRow.replaceChildren();
      hideNow(breadcrumbsRow, true);
      return;
    }
    const nodes: HTMLElement[] = [];
    const rootCrumb = h("button", { type: "button", class: "wb-crumb-btn" }, icon("home"), h("span", {}, tr("whiteboard")));
    rootCrumb.addEventListener("click", () => {
      activeFolderId = null;
      renderAll();
    });
    attachDropTarget(rootCrumb, null);
    nodes.push(rootCrumb);

    chain.forEach((folder, index) => {
      nodes.push(h("span", { class: "wb-crumb-sep", "aria-hidden": "true" }, icon("chevron-right")));
      const isCurrent = index === chain.length - 1;
      const btn = h(
        "button",
        {
          type: "button",
          class: isCurrent ? "wb-crumb-btn wb-crumb-current" : "wb-crumb-btn",
          ...(isCurrent ? { "aria-current": "location" } : {}),
        },
        h("span", {}, folder.name),
      );
      if (!isCurrent) {
        btn.addEventListener("click", () => {
          activeFolderId = folder.id;
          renderAll();
        });
        attachDropTarget(btn, folder.id);
      }
      nodes.push(btn);
    });

    breadcrumbsRow.replaceChildren(...nodes);
    hideNow(breadcrumbsRow, false);
  }

  let pendingDeleteBoard: WhiteboardBoardSummary | null = null;
  let pendingDeleteFolder: WhiteboardFolder | null = null;
  let pendingExportBoard: WhiteboardBoardSummary | null = null;
  let deleteBoardConfirm = buildDeleteBoardConfirm();
  let deleteFolderConfirm = buildDeleteFolderConfirm();
  let exportConfirm = buildExportConfirm();

  function buildDeleteBoardConfirm() {
    return confirmCard({
      tone: "danger",
      question: tr("wbDeleteBoardAsk"),
      yes: t("Delete", "Eliminar"),
      yesIcon: "trash-2",
      onYes() {
        const target = pendingDeleteBoard;
        pendingDeleteBoard = null;
        if (!target) return;
        void desktop
          .deleteWhiteboardBoard(target.id)
          .then(next => {
            snapshot = next;
            renderAll();
          })
          .catch(err => handleStorageError(err));
      },
      onNo() {
        pendingDeleteBoard = null;
      },
    });
  }

  function buildDeleteFolderConfirm() {
    return confirmCard({
      tone: "warning",
      question: tr("wbDeleteFolderAsk"),
      detail: tr("wbDeleteFolderDetail"),
      yes: t("Delete", "Eliminar"),
      yesIcon: "trash-2",
      onYes() {
        const target = pendingDeleteFolder;
        pendingDeleteFolder = null;
        if (!target) return;
        void desktop
          .deleteWhiteboardFolder(target.id)
          .then(next => {
            snapshot = next;
            if (activeFolderId === target.id) activeFolderId = target.parentId ?? null;
            renderAll();
          })
          .catch(err => handleStorageError(err));
      },
      onNo() {
        pendingDeleteFolder = null;
      },
    });
  }

  function buildExportConfirm() {
    return confirmCard({
      tone: "warning",
      question: tr("wbExportUnencryptedAsk"),
      detail: tr("wbExportUnencryptedDetail"),
      yes: tr("wbExportConfirm"),
      yesIcon: "download",
      onYes() {
        const target = pendingExportBoard;
        pendingExportBoard = null;
        if (!target) return;
        void desktop
          .saveWhiteboardExportFile(target.id, `${target.title}.lwboard`)
          .catch(err => handleStorageError(err));
      },
      onNo() {
        pendingExportBoard = null;
      },
    });
  }

  root.replaceChildren(
    ...(host.headerActions ? [] : [fallbackHeaderActions]),
    importInput,
    tabsRow,
    searchBarRow,
    breadcrumbsRow,
    errorBannerWrap,
    gallerySection,
  );

  function handleStorageError(err: unknown): void {
    const code = typeof err === "string" ? err : err instanceof Error ? err.message : "whiteboardStorageFailed";
    keyError = code;
    renderBanner();
  }

  function renderBanner(): void {
    if (!keyError) {
      setHidden(errorBannerWrap, true);
      return;
    }
    const directMessage =
      keyError === "whiteboardFolderDepthLimit"
        ? t(
            `Folders can be nested up to ${MAX_FOLDER_DEPTH} levels deep.`,
            `Las carpetas pueden anidarse hasta ${MAX_FOLDER_DEPTH} niveles de profundidad.`,
          )
        : keyError === "whiteboardInvalidFolderMove"
          ? t("A folder cannot be moved into itself or one of its subfolders.", "No se puede mover una carpeta dentro de sí misma ni de una subcarpeta suya.")
          : keyError === "whiteboardInvalidImport"
            ? boardImportMessage(t)
            : null;
    if (directMessage) {
      const dismissBtn = actionButton({
        icon: "x",
        label: t("Dismiss", "Cerrar"),
        tone: "secondary",
        onClick() {
          keyError = null;
          renderBanner();
        },
      });
      errorBannerWrap.replaceChildren(
        notice({
          text: directMessage,
          tone: "warning",
          action: dismissBtn,
          role: "alert",
        }),
      );
      setHidden(errorBannerWrap, false);
      host.refreshIcons();
      return;
    }
    const textKey: Message =
      keyError === "whiteboardKeyMissing"
        ? "wbKeyMissing"
        : keyError === "whiteboardDecryptFailed"
          ? "wbDecryptFailed"
          : keyError === "whiteboardKeyDenied"
            ? "wbKeyDenied"
            : "wbStorageError";
    const retry = actionButton({
      icon: "refresh-cw",
      label: t("Try again", "Reintentar"),
      tone: "secondary",
      onClick: () => void refresh(false),
    });
    errorBannerWrap.replaceChildren(
      notice({
        text: tr(textKey),
        tone: "warning",
        action: retry,
        role: "alert",
      }),
    );
    setHidden(errorBannerWrap, false);
    host.refreshIcons();
  }

  function formatTimestamp(timestamp: number): string {
    const d = new Date(timestamp);
    const now = new Date();
    const locale = isEs() ? "es" : "en";
    const hhmm = d.toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" });
    if (d.toDateString() === now.toDateString()) {
      return isEs() ? `Hoy, ${hhmm}` : `Today at ${hhmm}`;
    }
    const yest = new Date(now);
    yest.setDate(now.getDate() - 1);
    if (d.toDateString() === yest.toDateString()) {
      return isEs() ? `Ayer, ${hhmm}` : `Yesterday at ${hhmm}`;
    }
    return d.toLocaleDateString(locale, { day: "2-digit", month: "short", year: "numeric" });
  }

  function sortedBoards(list: WhiteboardBoardSummary[]): WhiteboardBoardSummary[] {
    const copy = [...list];
    if (sortMode === "title") {
      copy.sort((a, b) => a.title.localeCompare(b.title, isEs() ? "es" : "en"));
    } else if (sortMode === "created") {
      copy.sort((a, b) => b.createdAt - a.createdAt);
    } else {
      copy.sort((a, b) => b.updatedAt - a.updatedAt);
    }
    return copy;
  }

  function indentedMenuRow(glyph: string, label: string, depth: number, onClick: () => void): HTMLButtonElement {
    const btn = menuRow(glyph, label, onClick);
    if (depth > 0) {
      btn.classList.add("wb-menu-indent");
      btn.style.paddingLeft = `${10 + depth * 14}px`;
    }
    return btn;
  }

  function openMoveMenu(anchor: MenuAnchor, board: WhiteboardBoardSummary): void {
    openAnchoredMenu(anchor, menu => {
      menu.append(
        menuRow(board.folderId === null ? "check" : "home", t("Boards (root)", "Pizarras (raíz)"), () => {
          void desktop
            .updateWhiteboardBoardMeta(board.id, { folderId: null })
            .then(() => refresh(false))
            .catch(err => handleStorageError(err));
        }),
      );
      for (const { folder: f, depth } of orderedFolderTree()) {
        menu.append(
          indentedMenuRow(f.id === board.folderId ? "check" : "folder", f.name, depth, () => {
            void desktop
              .updateWhiteboardBoardMeta(board.id, { folderId: f.id })
              .then(() => refresh(false))
              .catch(err => handleStorageError(err));
          }),
        );
      }
    });
  }

  function openMoveFolderMenu(anchor: MenuAnchor, folder: WhiteboardFolder): void {
    const currentParent = folder.parentId ?? null;
    openAnchoredMenu(anchor, menu => {
      menu.append(
        menuRow(currentParent === null ? "check" : "home", t("Boards (root)", "Pizarras (raíz)"), () => {
          if (currentParent === null) return;
          void desktop
            .moveWhiteboardFolder(folder.id, null)
            .then(() => refresh(false))
            .catch(err => handleStorageError(err));
        }),
      );
      for (const { folder: target, depth } of orderedFolderTree()) {
        const isCurrentParent = target.id === currentParent;
        const allowed = isCurrentParent || canDropOnTarget({ kind: "folder", id: folder.id }, target.id);
        if (!allowed) continue;
        menu.append(
          indentedMenuRow(isCurrentParent ? "check" : "folder", target.name, depth, () => {
            if (isCurrentParent) return;
            void desktop
              .moveWhiteboardFolder(folder.id, target.id)
              .then(() => refresh(false))
              .catch(err => handleStorageError(err));
          }),
        );
      }
    });
  }

  function openFolderCardMenu(anchor: MenuAnchor, folder: WhiteboardFolder, idx: number): void {
    const confirmAnchor = anchorElementOf(anchor);
    const canNestInside = folderDepth(folder.id) < MAX_FOLDER_DEPTH;
    openAnchoredMenu(anchor, menu => {
      menu.append(
        menuRow("folder-open", t("Open", "Abrir"), () => {
          activeFolderId = folder.id;
          renderAll();
        }),
      );
      if (canNestInside) {
        menu.append(
          menuRow("folder-plus", t("New subfolder…", "Nueva subcarpeta…"), () =>
            openFolderDialog(undefined, idx, folder.id),
          ),
        );
      }
      menu.append(
        menuRow("square-pen", t("Edit folder…", "Editar carpeta…"), () => openFolderDialog(folder, idx)),
        menuRow("folder-input", t("Move to…", "Mover a…"), () => openMoveFolderMenu(anchor, folder)),
        h("hr", { class: "wb-menu-sep" }),
        menuRow(
          "trash-2",
          t("Delete", "Eliminar"),
          () => {
            pendingDeleteFolder = folder;
            deleteFolderConfirm.open(confirmAnchor);
          },
          true,
        ),
      );
    });
  }

  function openBoardCardMenu(anchor: MenuAnchor, board: WhiteboardBoardSummary): void {
    const confirmAnchor = anchorElementOf(anchor);
    openAnchoredMenu(anchor, menu => {
      menu.append(
        menuRow("external-link", t("Open", "Abrir"), () => {
          void desktop.openWhiteboardBoard(false, board.id).catch(err => handleStorageError(err));
        }),
        menuRow("square-pen", t("Rename", "Cambiar nombre"), () => openRenameBoardDialog(board)),
        menuRow("folder-input", t("Move to…", "Mover a…"), () => openMoveMenu(anchor, board)),
        menuRow(
          "star",
          board.favorite
            ? t("Remove from favorites", "Quitar de favoritas")
            : t("Add to favorites", "Añadir a favoritas"),
          () => {
            void desktop
              .updateWhiteboardBoardMeta(board.id, { favorite: !board.favorite })
              .then(() => refresh(false))
              .catch(err => handleStorageError(err));
          },
        ),
        h("hr", { class: "wb-menu-sep" }),
        menuRow("copy", t("Duplicate", "Duplicar"), () => {
          void desktop
            .openWhiteboardBoardRecord(board.id)
            .then(async rec => {
              const copyTitle = `${board.title} (${t("copy", "copia")})`;
              const created = await desktop.createWhiteboardBoard(copyTitle, board.folderId);
              await desktop.saveWhiteboardBoard(created.summary.id, created.summary.revision, {
                ...rec.document,
                name: copyTitle,
              });
              await refresh(false);
            })
            .catch(err => handleStorageError(err));
        }),
        menuRow("download", t("Export…", "Exportar…"), () => {
          pendingExportBoard = board;
          exportConfirm.open(confirmAnchor);
        }),
        h("hr", { class: "wb-menu-sep" }),
        menuRow(
          "trash-2",
          t("Delete", "Eliminar"),
          () => {
            pendingDeleteBoard = board;
            deleteBoardConfirm.open(confirmAnchor);
          },
          true,
        ),
      );
    });
  }

  function buildFolderTile(folder: WhiteboardFolder, idx: number): HTMLElement {
    const tone = resolveTone(folder.color, idx);
    const boardCount = snapshot.boards.filter(b => b.folderId === folder.id).length;
    const subCount = snapshot.folders.filter(f => (f.parentId ?? null) === folder.id).length;
    const parts: string[] = [];
    if (subCount > 0) {
      parts.push(subCount === 1 ? t("1 folder", "1 carpeta") : t(`${subCount} folders`, `${subCount} carpetas`));
    }
    if (boardCount > 0 || subCount === 0) {
      parts.push(boardCount === 1 ? t("1 board", "1 pizarra") : t(`${boardCount} boards`, `${boardCount} pizarras`));
    }
    const subLabel = `${formatTimestamp(folder.updatedAt)} · ${parts.join(", ")}`;

    if (viewMode === "list") {
      const row = h("div", { class: "wb-board-row", "data-folder-id": folder.id });
      const openBtn = h(
        "button",
        { type: "button", class: "wb-board-open" },
        h("span", { class: "wb-list-folder-mini" }, folderGraphicSvg(tone)),
        h(
          "span",
          { class: "wb-board-row-text" },
          h("span", { class: "wb-board-row-title" }, folder.name),
          h("span", { class: "wb-board-row-meta" }, subLabel),
        ),
      );
      openBtn.addEventListener("click", () => {
        activeFolderId = folder.id;
        renderAll();
      });
      const moreIcon = iconButton({
        icon: "ellipsis",
        label: t(`Folder options for ${folder.name}`, `Opciones de carpeta ${folder.name}`),
        onClick: () => openFolderCardMenu(moreIcon.button, folder, idx),
      });
      row.append(openBtn, moreIcon.root);
      row.addEventListener("contextmenu", ev => {
        ev.preventDefault();
        openFolderCardMenu({ x: ev.clientX, y: ev.clientY, fallbackEl: moreIcon.button }, folder, idx);
      });
      attachDraggable(row, { kind: "folder", id: folder.id }, folder.name);
      attachDropTarget(row, folder.id);
      return row;
    }

    const menuBtn = h(
      "button",
      {
        type: "button",
        class: "wb-tile-corner-btn wb-tile-more-btn",
        "aria-label": t(`Folder options for ${folder.name}`, `Opciones de carpeta ${folder.name}`),
      },
      icon("ellipsis"),
    );
    menuBtn.addEventListener("click", ev => {
      ev.stopPropagation();
      openFolderCardMenu(menuBtn, folder, idx);
    });

    const tile = h("article", { class: "wb-tile wb-tile-folder", "data-folder-id": folder.id });
    const surfaceBtn = h(
      "button",
      { type: "button", class: "wb-tile-trigger" },
      h("div", { class: "wb-tile-visual wb-tile-visual-folder" }, folderGraphicSvg(tone)),
      h("span", { class: "wb-tile-title" }, folder.name),
      h("span", { class: "wb-tile-sub" }, subLabel),
    );
    surfaceBtn.addEventListener("click", () => {
      activeFolderId = folder.id;
      renderAll();
    });
    tile.append(surfaceBtn, menuBtn);
    tile.addEventListener("contextmenu", ev => {
      ev.preventDefault();
      openFolderCardMenu({ x: ev.clientX, y: ev.clientY, fallbackEl: menuBtn }, folder, idx);
    });
    attachDraggable(tile, { kind: "folder", id: folder.id }, folder.name);
    attachDropTarget(tile, folder.id);
    return tile;
  }

  function buildBoardTile(board: WhiteboardBoardSummary): HTMLElement {
    const folderName = board.folderId ? snapshot.folders.find(f => f.id === board.folderId)?.name : null;
    const dateStr = formatTimestamp(board.updatedAt);
    const subLabel = !activeFolderId && folderName ? `${folderName} · ${dateStr}` : dateStr;

    const previewImg = h("img", {
      class: "wb-thumb-img",
      ...(native ? { src: `board-asset://preview/${board.id}?v=${board.revision}` } : { hidden: true }),
      alt: "",
      loading: "lazy",
      draggable: "false",
    }) as HTMLImageElement;
    previewImg.addEventListener("error", () => hideNow(previewImg, true));

    const openBoard = () => {
      void desktop.openWhiteboardBoard(false, board.id).catch(err => handleStorageError(err));
    };

    if (viewMode === "list") {
      const row = h("div", { class: "wb-board-row", "data-board-id": board.id });
      const thumbMini = h("div", { class: "wb-board-thumb-mini" }, previewImg);
      const openBtn = h(
        "button",
        { type: "button", class: "wb-board-open" },
        thumbMini,
        h(
          "span",
          { class: "wb-board-row-text" },
          h("span", { class: "wb-board-row-title" }, board.title),
          h("span", { class: "wb-board-row-meta" }, subLabel),
        ),
      );
      openBtn.addEventListener("click", openBoard);

      const favIcon = iconButton({
        icon: "star",
        label: board.favorite ? tr("wbUnfavorite") : tr("wbFavorite"),
        class: board.favorite ? "wb-list-fav-on" : undefined,
        onClick() {
          void desktop
            .updateWhiteboardBoardMeta(board.id, { favorite: !board.favorite })
            .then(() => refresh(false))
            .catch(err => handleStorageError(err));
        },
      });
      const moreIcon = iconButton({
        icon: "ellipsis",
        label: t(`Board options for ${board.title}`, `Opciones de ${board.title}`),
        onClick: () => openBoardCardMenu(moreIcon.button, board),
      });
      row.append(openBtn, h("div", { class: "wb-list-actions" }, favIcon.root, moreIcon.root));
      row.addEventListener("contextmenu", ev => {
        ev.preventDefault();
        openBoardCardMenu({ x: ev.clientX, y: ev.clientY, fallbackEl: moreIcon.button }, board);
      });
      attachDraggable(row, { kind: "board", id: board.id }, board.title);
      return row;
    }

    const tile = h("article", { class: "wb-tile wb-tile-board", "data-board-id": board.id });

    // Framed whiteboard card with subtle bottom ledge (`Image 2`).
    const visual = h(
      "div",
      { class: "wb-tile-visual wb-tile-visual-board" },
      previewImg,
      h("span", { class: "wb-board-ledge", "aria-hidden": "true" }),
    );

    const surfaceBtn = h(
      "button",
      { type: "button", class: "wb-tile-trigger" },
      visual,
      h("span", { class: "wb-tile-title" }, board.title),
      h("span", { class: "wb-tile-sub" }, dateStr),
    );
    surfaceBtn.addEventListener("click", openBoard);

    const favBtn = h(
      "button",
      {
        type: "button",
        class: board.favorite ? "wb-tile-corner-btn wb-tile-fav-btn wb-tile-fav-on" : "wb-tile-corner-btn wb-tile-fav-btn",
        "aria-label": board.favorite ? tr("wbUnfavorite") : tr("wbFavorite"),
        "aria-pressed": String(board.favorite),
      },
      icon("star"),
    );
    favBtn.addEventListener("click", ev => {
      ev.stopPropagation();
      void desktop
        .updateWhiteboardBoardMeta(board.id, { favorite: !board.favorite })
        .then(() => refresh(false))
        .catch(err => handleStorageError(err));
    });

    const moreBtn = h(
      "button",
      {
        type: "button",
        class: "wb-tile-corner-btn wb-tile-more-left",
        "aria-label": t(`Board options for ${board.title}`, `Opciones de ${board.title}`),
      },
      icon("ellipsis"),
    );
    moreBtn.addEventListener("click", ev => {
      ev.stopPropagation();
      openBoardCardMenu(moreBtn, board);
    });

    tile.append(surfaceBtn, favBtn, moreBtn);
    tile.addEventListener("contextmenu", ev => {
      ev.preventDefault();
      openBoardCardMenu({ x: ev.clientX, y: ev.clientY, fallbackEl: moreBtn }, board);
    });
    attachDraggable(tile, { kind: "board", id: board.id }, board.title);
    return tile;
  }

  function renderGallery(): void {
    const showFolders = !searchQuery && filter === "all";
    const folders = showFolders
      ? snapshot.folders.filter(f => (f.parentId ?? null) === activeFolderId)
      : [];

    let boards: WhiteboardBoardSummary[];
    if (searchResults !== null) {
      boards = sortedBoards(activeFolderId ? searchResults.filter(b => b.folderId === activeFolderId) : searchResults);
    } else if (activeFolderId) {
      const base =
        filter === "favorites"
          ? snapshot.favorites
          : filter === "recents"
            ? snapshot.recents
            : snapshot.boards;
      boards = sortedBoards(base.filter(b => b.folderId === activeFolderId));
    } else if (filter === "favorites") {
      boards = sortedBoards(snapshot.favorites);
    } else if (filter === "recents") {
      boards = sortedBoards(snapshot.recents);
    } else {
      // Root "All" view: unfiled boards + top-level folders side-by-side in one clean gallery.
      boards = sortedBoards(snapshot.boards.filter(b => !b.folderId));
    }

    if (!folders.length && !boards.length) {
      gallerySection.replaceChildren(
        emptyState({
          icon: "pen-tool",
          title: searchQuery ? tr("wbNoSearchMatches") : tr("wbEmptyTitle"),
          text: searchQuery ? tr("wbNoSearchMatchesText") : tr("wbEmptyText"),
        }),
      );
      return;
    }

    const container = h("div", { class: viewMode === "grid" ? "wb-gallery-grid" : "wb-board-list" });
    // Boards + subfolders side-by-side in one uniform, spacious gallery.
    for (const board of boards) {
      container.append(buildBoardTile(board));
    }
    folders.forEach((folder, idx) => {
      container.append(buildFolderTile(folder, idx));
    });

    gallerySection.replaceChildren(container);
  }

  function renderAll(): void {
    dismissMenu();
    renderHeader();
    renderTabs();
    renderToolbarExtra();
    renderBreadcrumbs();
    renderBanner();
    renderGallery();
    host.refreshIcons();
  }

  async function refresh(automatic = false): Promise<void> {
    try {
      snapshot = await desktop.listWhiteboardLibrary(automatic);
      keyError = null;
      window.clearTimeout(searchTimer);
      await updateMatches();
      return;
    } catch (err) {
      handleStorageError(err);
    }
    renderAll();
  }

  function retranslate(): void {
    searchInput.placeholder = tr("wbSearchTitles");
    searchInput.setAttribute("aria-label", tr("wbSearchTitles"));
    deleteBoardConfirm = buildDeleteBoardConfirm();
    deleteFolderConfirm = buildDeleteFolderConfirm();
    exportConfirm = buildExportConfirm();
    renderAll();
  }

  renderAll();
  return { refresh, retranslate };
}
