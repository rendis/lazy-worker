import "./host.css";
import { hidePanel, revealOptions } from "./engine/bar-motion";
import { defaultBoardPaper } from "./engine/preferences";
import { mediaHooks } from "./media-hooks";
import { openFinishConfirmDialog } from "./finish-dialog";
import { Autosave } from "./autosave";
import "./engine/editor.css";
import {
  AlertTriangle,
  Camera,
  ChevronLeft,
  Download,
  FileDown,
  Folder,
  GripVertical,
  Maximize2,
  Monitor,
  PenTool,
  PictureInPicture2,
  RefreshCw,
  X,
  createElement,
} from "lucide";
import { desktop, type WhiteboardSnapshot } from "../bridge/desktop";
import { hideNow } from "../ui/motion";
import { openCapturePreview, uint8ToBase64 } from "./engine/capture-preview";
import type { BoardDocument } from "./engine/types";
import { mountWhiteboardWorkspace } from "./engine/workspace-ui";
import { applyWhiteboardLook, installWhiteboardWindowEnv } from "./window-env";

type LucideNode = Parameters<typeof createElement>[0];
const t = (en: string, es: string): string => (document.documentElement.lang?.startsWith("es") ? es : en);

function svgIcon(def: LucideNode): SVGElement {
  const el = createElement(def);
  el.setAttribute("aria-hidden", "true");
  return el;
}

const shell = document.getElementById("wb-board-shell")!;
const floatingHeader = document.getElementById("wb-floating-header")!;
const topDocPill = document.getElementById("wb-top-doc")!;
const topSurfacePill = document.getElementById("wb-top-surface")!;
const root = document.getElementById("wb-workspace-root")!;
const topHistorySlot = document.createElement("div");
topHistorySlot.className = "wb-pill-history-slot";

// The canvas cannot accept edits until it has a durable destination.
root.inert = true;
let expanded = true;
let toolbarHidden = false;
let contentHidden = false;
let activeBoardId: string | null = null;
let activeTitle = t("Untitled", "Sin título");
let loadingBoardId: string | null = null;
let committedRevision: number | null = null;
let saveTimer = 0;
let previewTimer = 0;
let storageBlocked = false;
let editingTitle = false;
let exportPopover: HTMLElement | null = null;
let closeExportPopover: (() => void) | null = null;
let errorDialog: HTMLDialogElement | null = null;

function describeStorageError(err: unknown): string {
  const code = typeof err === "string" ? err : err instanceof Error ? err.message : "";
  if (code === "whiteboardKeyMissing") {
    return t(
      "Could not find the Boards key in Keychain. Keep this board open to preserve your pending edits; existing encrypted files were left untouched.",
      "No se encontró la clave de Pizarras en el Llavero. Mantén abierta la pizarra para conservar los cambios pendientes; los archivos cifrados siguen intactos.",
    );
  }
  if (code === "whiteboardKeyDenied") {
    return t(
      "Keychain access was denied. Allow access and try again. Keep this board open to preserve pending changes.",
      "Se denegó el acceso al Llavero. Permite el acceso y vuelve a intentarlo. Mantén abierta la pizarra para conservar los cambios pendientes.",
    );
  }
  if (code === "whiteboardDecryptFailed") {
    return t(
      "Could not decrypt this board with the current key. Existing files were preserved untouched.",
      "No se pudo descifrar esta pizarra con la clave actual. Los archivos existentes se conservaron intactos.",
    );
  }
  return t(
    "Could not save changes to local encrypted storage. Free up space or check permissions and try again. Keep this board open to preserve pending changes.",
    "No se pudieron guardar los cambios en el almacenamiento cifrado local. Comprueba espacio o permisos y vuelve a intentarlo. Mantén abierta la pizarra para conservar los cambios pendientes.",
  );
}

/** Centered save-error dialog matching `docs/design/whiteboard/design/error.png`. */
function showStorageErrorModal(err: unknown, retry: () => Promise<void>): void {
  storageBlocked = true;
  errorDialog?.close();
  errorDialog?.remove();

  const dialog = document.createElement("dialog");
  dialog.className = "wb-error-dialog";
  errorDialog = dialog;

  const head = document.createElement("div");
  head.className = "wb-error-head";
  const heading = document.createElement("h2");
  heading.append(svgIcon(AlertTriangle), document.createTextNode(t("Could not save changes", "No se pudieron guardar los cambios")));
  const closeX = document.createElement("button");
  closeX.type = "button";
  closeX.className = "wb-capture-icon-btn";
  closeX.setAttribute("aria-label", t("Close", "Cerrar"));
  closeX.append(svgIcon(X));
  closeX.onclick = () => dialog.close();
  head.append(heading, closeX);

  const body = document.createElement("p");
  body.className = "wb-error-body";
  body.textContent = describeStorageError(err);

  const footer = document.createElement("div");
  footer.className = "wb-error-footer";
  const backBtn = document.createElement("button");
  backBtn.type = "button";
  backBtn.className = "wb-capture-btn";
  backBtn.append(svgIcon(ChevronLeft), document.createTextNode(t("Back", "Volver")));
  backBtn.onclick = () => dialog.close();

  const retryBtn = document.createElement("button");
  retryBtn.type = "button";
  retryBtn.className = "wb-capture-btn wb-capture-primary";
  retryBtn.append(svgIcon(RefreshCw), document.createTextNode(t("Try again", "Reintentar")));
  retryBtn.onclick = async () => {
    retryBtn.disabled = true;
    await retry();
    retryBtn.disabled = false;
    if (!storageBlocked) dialog.close();
  };

  footer.append(backBtn, retryBtn);
  dialog.append(head, body, footer);
  dialog.addEventListener("close", () => {
    dialog.remove();
    if (errorDialog === dialog) {
      errorDialog = null;
      storageBlocked = false;
      if (!activeBoardId && !loadingBoardId) void leaveBoard();
    }
  });
  dialog.addEventListener("keydown", ev => ev.stopPropagation());
  dialog.tabIndex = -1;
  document.body.append(dialog);
  dialog.showModal();
  dialog.focus({ preventScroll: true });
}

function clearStorageError(): void {
  storageBlocked = false;
  errorDialog?.close();
  errorDialog?.remove();
  errorDialog = null;
}

function dismissExportPopover(): void {
  closeExportPopover?.();
  closeExportPopover = null;
  const pop = exportPopover;
  exportPopover = null;
  if (!pop) return;
  hidePanel(pop);
  const exit = pop.getAnimations().find(animation => animation.id === "panel-out");
  if (exit) void exit.finished.then(() => pop.remove(), () => pop.remove());
  else pop.remove();
}

/** Export popover matching `docs/design/whiteboard/design/export.png`. */
function openExportPopover(anchor: HTMLElement): void {
  if (exportPopover) {
    dismissExportPopover();
    return;
  }
  const pop = document.createElement("div");
  pop.className = "wb-glass wb-export-popover";
  pop.setAttribute("role", "menu");

  const lwBtn = document.createElement("button");
  lwBtn.type = "button";
  lwBtn.className = "wb-export-item";
  lwBtn.append(svgIcon(FileDown), document.createTextNode(t("Editable board (.lwboard)", "Pizarra editable (.lwboard)")));
  lwBtn.onclick = async () => {
    dismissExportPopover();
    if (!(await flushAutosave())) return;
    if (activeBoardId) {
      await desktop.saveWhiteboardExportFile(activeBoardId, `${activeTitle || "board"}.lwboard`).catch(err => {
        showStorageErrorModal(err, async () => {
          if (activeBoardId) {
            await desktop.saveWhiteboardExportFile(activeBoardId, `${activeTitle || "board"}.lwboard`);
            clearStorageError();
          }
        });
      });
    }
  };

  const pngBtn = document.createElement("button");
  pngBtn.type = "button";
  pngBtn.className = "wb-export-item";
  pngBtn.append(svgIcon(Camera), document.createTextNode(t("Image (.png)", "Imagen (.png)")));
  pngBtn.onclick = () => {
    dismissExportPopover();
    workspace.triggerExportPng(anchor);
  };

  const hr = document.createElement("hr");
  hr.className = "wb-export-sep";

  const note = document.createElement("p");
  note.className = "wb-export-note";
  note.textContent = t(
    "The copy is exported unencrypted. The original stays encrypted.",
    "La copia se exporta sin cifrar. El original sigue cifrado.",
  );

  pop.append(lwBtn, pngBtn, hr, note);
  document.body.append(pop);
  exportPopover = pop;

  const rect = anchor.getBoundingClientRect();
  pop.style.left = `${Math.max(12, Math.min(window.innerWidth - pop.offsetWidth - 12, rect.left - 80))}px`;
  pop.style.top = `${Math.round(rect.bottom + 8)}px`;
  revealOptions(pop);

  const onDown = (ev: PointerEvent) => {
    const target = ev.target as Node | null;
    if (!target || pop.contains(target) || anchor.contains(target)) return;
    dismissExportPopover();
  };
  const onKey = (ev: KeyboardEvent) => {
    if (ev.key === "Escape") {
      ev.preventDefault();
      dismissExportPopover();
    }
  };
  document.addEventListener("pointerdown", onDown, true);
  window.addEventListener("keydown", onKey, true);
  closeExportPopover = () => {
    document.removeEventListener("pointerdown", onDown, true);
    window.removeEventListener("keydown", onKey, true);
  };
}

function schedulePreviewSave(boardId: string): void {
  window.clearTimeout(previewTimer);
  previewTimer = window.setTimeout(() => {
    if (activeBoardId !== boardId) return;
    void workspace.renderPreviewPng().catch(() => null).then(png => {
      if (!png || activeBoardId !== boardId) return;
      return desktop.saveWhiteboardPreview(boardId, uint8ToBase64(png)).catch(() => {});
    });
  }, 550);
}

const documents = new Autosave<BoardDocument>(async doc => {
  const id = activeBoardId;
  if (!id) throw new Error("Missing board");
  const saved = await desktop.saveWhiteboardBoard(id, committedRevision, doc as unknown as Record<string, unknown>);
  committedRevision = saved.revision;
  schedulePreviewSave(id);
});

const titles = new Autosave<string>(async title => {
  if (!activeBoardId) throw new Error("Missing board");
  await desktop.updateWhiteboardBoardMeta(activeBoardId, { title });
});

async function flushAutosave(): Promise<boolean> {
  workspace.editor.flushViewport();
  window.clearTimeout(saveTimer);
  saveTimer = 0;
  try {
    await Autosave.drain(documents, titles);
    return true;
  } catch (err) {
    if (!errorDialog) showStorageErrorModal(err, async () => {
      clearStorageError();
      await flushAutosave();
    });
    return false;
  }
}

function scheduleAutosave(): void {
  if (saveTimer || storageBlocked) return;
  saveTimer = window.setTimeout(() => void flushAutosave(), 220);
}

function finishEdits(): void {
  if (editingTitle && document.activeElement instanceof HTMLInputElement) document.activeElement.blur();
  workspace.editor.up();
  workspace.finishWriting();
}

let leaving = false;
async function leaveBoard(screen = false): Promise<void> {
  if (leaving) return;
  leaving = true;
  try {
    finishEdits();
    if (!(await flushAutosave())) return;
    if (screen) await desktop.switchWhiteboardSurface("screen");
    else if ((await desktop.getWhiteboardState()).hasScreenMarks) openFinishConfirmDialog(true);
    else await desktop.finishWhiteboardAll();
  } finally {
    leaving = false;
  }
}

function commitTitleRename(nextTitle: string): void {
  const clean = nextTitle.trim();
  editingTitle = false;
  if (clean && clean !== activeTitle && activeBoardId) {
    activeTitle = clean;
    workspace.editor.name = clean;
    titles.queue(clean);
    void flushAutosave();
  }
  renderChrome();
}

function makeInlineTitleInput(): HTMLInputElement {
  const input = document.createElement("input");
  input.type = "text";
  input.className = "wb-name-input";
  input.value = activeTitle;
  input.maxLength = 160;
  input.setAttribute("aria-label", t("Board name", "Nombre de la pizarra"));
  let done = false;
  const finish = (save: boolean) => {
    if (done) return;
    done = true;
    commitTitleRename(save ? input.value : activeTitle);
  };
  input.addEventListener("keydown", ev => {
    ev.stopPropagation();
    if (ev.key === "Enter") {
      ev.preventDefault();
      finish(true);
    } else if (ev.key === "Escape") {
      ev.preventDefault();
      finish(false);
    }
  });
  input.addEventListener("blur", () => finish(true));
  queueMicrotask(() => {
    input.focus();
    input.select();
  });
  return input;
}

function renderChrome(): void {
  shell.dataset.mode = expanded ? "expanded" : "floating";

  const exportBtn = document.createElement("button");
  exportBtn.type = "button";
  exportBtn.className = "wb-pill-icon-btn";
  exportBtn.dataset.ctrlKey = "E";
  exportBtn.setAttribute("aria-label", t("Export", "Exportar"));
  exportBtn.title = t("Export", "Exportar");
  exportBtn.append(svgIcon(Download));
  exportBtn.onclick = () => openExportPopover(exportBtn);
  if (expanded) {
    hideNow(floatingHeader, true);
    hideNow(topDocPill, toolbarHidden);
    hideNow(topSurfacePill, toolbarHidden);

    // Top-left pill (`create.png` / `board.png`): [< Back] | [Folder] Title | [Download Export]
    const backBtn = document.createElement("button");
    backBtn.type = "button";
    backBtn.className = "wb-pill-icon-btn";
    backBtn.dataset.ctrlKey = "W";
    backBtn.setAttribute("aria-label", t("Back to Boards", "Volver a Pizarras"));
    backBtn.title = t("Back to Boards", "Volver a Pizarras");
    backBtn.append(svgIcon(ChevronLeft));
    backBtn.onclick = () => void leaveBoard();

    const titleNode: HTMLElement = editingTitle
      ? makeInlineTitleInput()
      : (() => {
          const b = document.createElement("button");
          b.type = "button";
          b.className = "wb-pill-title-btn";
          b.title = t("Rename board", "Renombrar pizarra");
          const label = document.createElement("span");
          label.textContent = activeTitle;
          b.append(svgIcon(Folder), label);
          b.onclick = () => {
            editingTitle = true;
            renderChrome();
          };
          return b;
        })();

    const sep = document.createElement("span");
    sep.className = "wb-divider";

    topDocPill.replaceChildren(backBtn, titleNode, sep, exportBtn);

    // Top-center pill (`create.png` / `board.png`): [Board (active teal)] [Screen] | [Float]
    const boardActiveBtn = document.createElement("button");
    boardActiveBtn.type = "button";
    boardActiveBtn.className = "wb-surface-btn wb-surface-active";
    boardActiveBtn.setAttribute("aria-pressed", "true");
    boardActiveBtn.append(svgIcon(PenTool), document.createTextNode(t("Board", "Pizarra")));

    const screenSwitchBtn = document.createElement("button");
    screenSwitchBtn.type = "button";
    screenSwitchBtn.className = "wb-surface-btn";
    screenSwitchBtn.dataset.ctrlKey = "S";
    screenSwitchBtn.append(svgIcon(Monitor), document.createTextNode(t("Screen", "Pantalla")));
    screenSwitchBtn.onclick = () =>
      void leaveBoard(true);

    const sep2 = document.createElement("span");
    sep2.className = "wb-divider";

    const floatBtn = document.createElement("button");
    floatBtn.type = "button";
    floatBtn.className = "wb-pill-icon-btn";
    floatBtn.dataset.ctrlKey = "F";
    floatBtn.setAttribute("aria-label", t("Floating window", "Ventana flotante"));
    floatBtn.title = t("Floating window", "Ventana flotante");
    floatBtn.append(svgIcon(PictureInPicture2));
    floatBtn.onclick = () => void desktop.toggleWhiteboardBoardExpanded();

    const sep3 = document.createElement("span");
    sep3.className = "wb-divider";

    const surfaces = document.createElement("div");
    surfaces.className = "wb-glass wb-surface-group";
    surfaces.append(boardActiveBtn, screenSwitchBtn, sep2, floatBtn);
    topSurfacePill.replaceChildren(surfaces, sep3, topHistorySlot);
  } else {
    // Keep the same history controls and export anchor when floating.
    dismissExportPopover();
    hideNow(topDocPill, true);
    hideNow(topSurfacePill, true);
    hideNow(floatingHeader, false);

    const leftGroup = document.createElement("div");
    leftGroup.className = "wb-float-head-left";
    const grip = document.createElement("span");
    grip.className = "wb-float-grip";
    grip.setAttribute("aria-hidden", "true");
    grip.append(svgIcon(GripVertical));

    const titleNode: HTMLElement = editingTitle
      ? makeInlineTitleInput()
      : (() => {
          const b = document.createElement("button");
          b.type = "button";
          b.className = "wb-float-title";
          b.textContent = activeTitle;
          b.title = t("Rename board", "Renombrar pizarra");
          b.onclick = () => {
            editingTitle = true;
            renderChrome();
          };
          return b;
        })();
    leftGroup.append(grip, titleNode);

    const rightGroup = document.createElement("div");
    rightGroup.className = "wb-float-head-right";

    const screenBtn = document.createElement("button");
    screenBtn.type = "button";
    screenBtn.className = "wb-float-text-btn";
    screenBtn.dataset.ctrlKey = "S";
    screenBtn.append(svgIcon(Monitor), document.createTextNode(t("Screen", "Pantalla")));
    screenBtn.onclick = () =>
      void leaveBoard(true);

    const sep = document.createElement("span");
    sep.className = "wb-divider";

    const expandBtn = document.createElement("button");
    expandBtn.type = "button";
    expandBtn.className = "wb-float-icon-btn";
    expandBtn.dataset.ctrlKey = "F";
    expandBtn.setAttribute("aria-label", t("Expand", "Expandir"));
    expandBtn.title = t("Expand", "Expandir");
    expandBtn.append(svgIcon(Maximize2));
    expandBtn.onclick = () => void desktop.toggleWhiteboardBoardExpanded();

    const closeBtn = document.createElement("button");
    closeBtn.type = "button";
    closeBtn.className = "wb-float-icon-btn";
    closeBtn.dataset.ctrlKey = "W";
    closeBtn.setAttribute("aria-label", t("Back to Boards", "Volver a Pizarras"));
    closeBtn.title = t("Back to Boards", "Volver a Pizarras");
    closeBtn.append(svgIcon(X));
    closeBtn.onclick = () => void leaveBoard();

    rightGroup.append(topHistorySlot, exportBtn, screenBtn, sep, expandBtn, closeBtn);
    floatingHeader.replaceChildren(leftGroup, rightGroup);
  }
}

const workspace = mountWhiteboardWorkspace(root, {
  transparent: false,
  externalDocChrome: true,
  historySlot: topHistorySlot,
  isExpanded: () => expanded,
  onDocumentChanged(doc) {
    if (!activeBoardId) return;
    documents.queue(doc);
    if (!storageBlocked) scheduleAutosave();
  },
  onStrokeActive(active) {
    void desktop.setWhiteboardStrokeActive(active ? { surface: "board" } : null);
  },
  onToggleExpand() {
    void desktop.toggleWhiteboardBoardExpanded();
  },
  onToggleContentHidden() {
    void desktop.toggleWhiteboardContentHidden();
  },
  onToggleToolbarHidden() {
    void desktop.toggleWhiteboardToolbarHidden();
  },
  onFinish() {
    void leaveBoard();
  },
  onRename(name) {
    commitTitleRename(name);
  },
  galleryStore: {
    read: () => desktop.readWhiteboardGallery(),
    write: json => desktop.writeWhiteboardGallery(json),
    migrateLegacy: desktop.currentWindowLabel() === "whiteboard-board",
  },
  ...mediaHooks(false),
  async onImportLwboardBytes(bytes) {
    const imported = await desktop.importWhiteboardFile(uint8ToBase64(bytes), null);
    await loadBoardRecord(imported.summary.id);
    if (activeBoardId !== imported.summary.id) return;
    await desktop.openWhiteboardBoard(false, imported.summary.id);
  },
  onCaptureSelection(png) {
    void openCapturePreview({
      pngBytes: png,
      title: t("Selection capture", "Captura de selección"),
      suggestedName: `${activeTitle || "board"}-selection.png`,
      async onCopy(bytes) {
        await desktop.copyWhiteboardImage(uint8ToBase64(bytes));
      },
      async onSave(bytes, name) {
        const res = await desktop.saveWhiteboardPng(uint8ToBase64(bytes), name);
        return res.saved;
      },
    });
  },
  onExportPng(png) {
    void openCapturePreview({
      pngBytes: png,
      title: t("Board export", "Exportar pizarra"),
      suggestedName: `${activeTitle || "board"}.png`,
      async onCopy(bytes) {
        await desktop.copyWhiteboardImage(uint8ToBase64(bytes));
      },
      async onSave(bytes, name) {
        const res = await desktop.saveWhiteboardPng(uint8ToBase64(bytes), name);
        return res.saved;
      },
    });
  },
});

let loadVersion = 0;
async function loadBoardRecord(requestedId: string | null): Promise<void> {
  const target = requestedId ?? "__initial__";
  if (target === loadingBoardId) return;
  const request = ++loadVersion;
  loadingBoardId = target;
  try {
    if (target === activeBoardId) return;
    finishEdits();
    if (!(await flushAutosave()) || request !== loadVersion) return;
    let record;
    if (requestedId) {
      record = await desktop.openWhiteboardBoardRecord(requestedId);
    } else {
      const lib = await desktop.listWhiteboardLibrary(false);
      const recent = lib.recents[0];
      record = recent
        ? await desktop.openWhiteboardBoardRecord(recent.id)
        : await desktop.createWhiteboardBoard(t("Untitled", "Sin título"), null, defaultBoardPaper());
    }
    if (request !== loadVersion) return;
    finishEdits();
    if (!(await flushAutosave()) || request !== loadVersion) return;
    activeBoardId = record.summary.id;
    committedRevision = record.summary.revision;
    activeTitle = record.summary.title;
    clearStorageError();
    workspace.loadDocument(record.document as Partial<BoardDocument>);
    workspace.setHidden(contentHidden);
    root.inert = false;
    renderChrome();
    schedulePreviewSave(record.summary.id);
  } catch (err) {
    if (request === loadVersion) showStorageErrorModal(err, () => loadBoardRecord(requestedId));
  } finally {
    if (request === loadVersion) loadingBoardId = null;
  }
}

function applySnapshot(snapshot: WhiteboardSnapshot): void {
  applyWhiteboardLook(snapshot.look);
  const board = snapshot.plan.board;
  if (board.kind === "visible") {
    const resized = expanded !== board.expanded || toolbarHidden !== snapshot.plan.controls.toolbarHidden;
    expanded = board.expanded;
    contentHidden = board.contentHidden;
    toolbarHidden = snapshot.plan.controls.toolbarHidden;
    workspace.setHidden(contentHidden);
    workspace.setToolbarHidden(toolbarHidden);
    if (resized) {
      renderChrome();
      workspace.syncControls();
    }
  }
  if (snapshot.activeBoardId && (snapshot.activeBoardId !== activeBoardId || loadingBoardId)) {
    void loadBoardRecord(snapshot.activeBoardId);
  } else if (!activeBoardId && !loadingBoardId && (board.kind === "visible" || desktop.currentWindowLabel() === "preview")) {
    const params = new URLSearchParams(window.location.search);
    void loadBoardRecord(params.get("board"));
  }
}

floatingHeader.addEventListener("pointerdown", event => {
  if ((event.target as HTMLElement).closest("button,input")) return;
  void desktop.startWindowDrag();
});

document.addEventListener("keydown", event => {
  if (
    event.defaultPrevented ||
    event.isComposing ||
    event.altKey ||
    event.metaKey ||
    event.ctrlKey ||
    event.shiftKey ||
    workspace.editor.editing ||
    editingTitle ||
    document.querySelector("dialog[open]")
  ) {
    return;
  }
  if (event.target instanceof HTMLElement && event.target.closest("input,textarea,select,[contenteditable=true]")) {
    return;
  }
  if (event.key.toLowerCase() === "b") {
    void leaveBoard(true);
  }
});

window.addEventListener("pagehide", () => {
  if (activeBoardId) void flushAutosave();
});

installWhiteboardWindowEnv(() => {
  renderChrome();
  workspace.syncControls();
});
renderChrome();
// Also invalidate a parked board opened from Screen without an explicit host ID.
void desktop.onWhiteboardDeleted(id => {
  if (activeBoardId !== id && loadingBoardId !== id) return;
  if (loadingBoardId && loadingBoardId !== id) return;
  root.inert = true;
  activeBoardId = null;
  window.clearTimeout(saveTimer);
  window.clearTimeout(previewTimer);
  window.location.reload();
});
void desktop.onWhiteboardBoardCloseRequest(() => void leaveBoard());
void desktop.onWhiteboardBeforeQuit(async () => {
  if (!activeBoardId) return true;
  finishEdits();
  shell.inert = true;
  try {
    return await flushAutosave();
  } finally {
    shell.inert = false;
  }
});
void desktop.onWhiteboardState(applySnapshot);
void desktop.getWhiteboardState().then(applySnapshot);
void desktop.windowReady();
