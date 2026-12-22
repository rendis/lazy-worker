import "./host.css";
import { hidePanel, revealOptions } from "./engine/bar-motion";
import { defaultBoardPaper } from "./engine/preferences";
import { mediaHooks } from "./media-hooks";
import { discardQuestion } from "./finish-dialog";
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
import type { Message } from "../i18n/messages";
import { applyWhiteboardLook, installWhiteboardWindowEnv } from "./window-env";
import { tr } from "./words";

type LucideNode = Parameters<typeof createElement>[0];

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
let activeTitle = tr("wbUntitled");
let loadingBoardId: string | null = null;
let committedRevision: number | null = null;
let saveTimer = 0;
let previewTimer = 0;
let storageBlocked = false;
let editingTitle = false;
let popover: HTMLElement | null = null;
let closePopover: (() => void) | null = null;
let errorDialog: HTMLDialogElement | null = null;

type Failure = "save" | "open" | "export" | "leave";
const FAILURES: Record<Failure, { title: Message; text: Message }> = {
  save: { title: "wbErrorSave", text: "wbErrorSaveText" },
  open: { title: "wbErrorOpen", text: "wbStorageError" },
  export: { title: "wbErrorExport", text: "wbErrorExportText" },
  leave: { title: "wbErrorLeave", text: "wbErrorLeaveText" },
};
const KNOWN_ERRORS: Record<string, Message> = {
  whiteboardKeyMissing: "wbErrorKeyMissing",
  whiteboardKeyDenied: "wbErrorKeyDenied",
  whiteboardDecryptFailed: "wbErrorDecrypt",
  whiteboardNewerVersion: "wbNewerVersion",
  whiteboardBoardTooLarge: "wbBoardTooLarge",
};

/** Centered dialog of what a board could not do, matching `docs/design/whiteboard/design/error.png`. */
function showError(failure: Failure, err: unknown, retry: () => Promise<unknown>): void {
  const code = typeof err === "string" ? err : err instanceof Error ? err.message : "";
  storageBlocked = true;
  errorDialog?.close();
  errorDialog?.remove();

  const dialog = document.createElement("dialog");
  dialog.className = "wb-error-dialog";
  errorDialog = dialog;

  const head = document.createElement("div");
  head.className = "wb-error-head";
  const heading = document.createElement("h2");
  heading.append(svgIcon(AlertTriangle), document.createTextNode(tr(FAILURES[failure].title)));
  const closeX = document.createElement("button");
  closeX.type = "button";
  closeX.className = "wb-capture-icon-btn";
  closeX.setAttribute("aria-label", tr("close"));
  closeX.append(svgIcon(X));
  closeX.onclick = () => dialog.close();
  head.append(heading, closeX);

  const body = document.createElement("p");
  body.className = "wb-error-body";
  body.textContent = tr(KNOWN_ERRORS[code] ?? FAILURES[failure].text);

  const footer = document.createElement("div");
  footer.className = "wb-error-footer";
  const backBtn = document.createElement("button");
  backBtn.type = "button";
  backBtn.className = "wb-capture-btn";
  backBtn.append(svgIcon(ChevronLeft), document.createTextNode(tr("back")));
  backBtn.onclick = () => dialog.close();

  footer.append(backBtn);
  // Nothing may write to a library that a newer version of the app saved.
  if (code !== "whiteboardNewerVersion") {
    const retryBtn = document.createElement("button");
    retryBtn.type = "button";
    retryBtn.className = "wb-capture-btn wb-capture-primary";
    retryBtn.append(svgIcon(RefreshCw), document.createTextNode(tr("deviceTryAgain")));
    retryBtn.onclick = () => {
      clearStorageError();
      void retry();
    };
    footer.append(retryBtn);
  }
  dialog.append(head, body, footer);
  dialog.addEventListener("close", () => {
    dialog.remove();
    if (errorDialog === dialog) {
      errorDialog = null;
      storageBlocked = false;
      // The window has nothing to show in place of the board that did not open.
      if (failedBoardId || (!activeBoardId && !loadingBoardId)) void leaveBoard();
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

function dismissPopover(): void {
  closePopover?.();
  closePopover = null;
  const pop = popover;
  popover = null;
  if (!pop) return;
  hidePanel(pop);
  const exit = pop.getAnimations().find(animation => animation.id === "panel-out");
  if (exit) void exit.finished.then(() => pop.remove(), () => pop.remove());
  else pop.remove();
}

/** Opens a small panel under the button that asked for it. A press outside and Escape close it, and the focus goes back. */
function openPopover(anchor: HTMLElement, pop: HTMLElement): void {
  dismissPopover();
  document.body.append(pop);
  popover = pop;

  const rect = anchor.getBoundingClientRect();
  pop.style.left = `${Math.max(12, Math.min(window.innerWidth - pop.offsetWidth - 12, rect.left - 80))}px`;
  pop.style.top = `${Math.round(rect.bottom + 8)}px`;
  revealOptions(pop);
  pop.querySelector("button")?.focus({ preventScroll: true });

  const onDown = (ev: PointerEvent) => {
    const target = ev.target as Node | null;
    if (!target || pop.contains(target) || anchor.contains(target)) return;
    dismissPopover();
  };
  const onKey = (ev: KeyboardEvent) => {
    const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[ev.key];
    if (ev.key !== "Escape" && !step) return;
    ev.preventDefault();
    ev.stopPropagation();
    if (!step) return dismissPopover();
    const buttons = [...pop.querySelectorAll("button")];
    buttons[(buttons.indexOf(document.activeElement as HTMLButtonElement) + step + buttons.length) % buttons.length]?.focus();
  };
  document.addEventListener("pointerdown", onDown, true);
  window.addEventListener("keydown", onKey, true);
  closePopover = () => {
    document.removeEventListener("pointerdown", onDown, true);
    window.removeEventListener("keydown", onKey, true);
    if (pop.contains(document.activeElement)) anchor.focus({ preventScroll: true });
  };
}

async function exportBoard(): Promise<void> {
  if (!(await flushAutosave()) || !activeBoardId) return;
  await desktop.saveWhiteboardExportFile(activeBoardId, `${activeTitle || "board"}.lwboard`)
    .catch(err => showError("export", err, exportBoard));
}

/** Export popover matching `docs/design/whiteboard/design/export.png`. */
function openExportPopover(anchor: HTMLElement): void {
  if (popover) {
    dismissPopover();
    return;
  }
  const pop = document.createElement("div");
  pop.className = "wb-glass wb-export-popover";
  pop.setAttribute("role", "menu");
  pop.setAttribute("aria-label", tr("wbExportConfirm"));

  const item = (glyph: LucideNode, words: string, onClick: () => void): HTMLButtonElement => {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "wb-export-item";
    button.setAttribute("role", "menuitem");
    button.append(svgIcon(glyph), document.createTextNode(words));
    button.onclick = () => {
      dismissPopover();
      onClick();
    };
    return button;
  };

  const hr = document.createElement("hr");
  hr.className = "wb-export-sep";

  const note = document.createElement("p");
  note.className = "wb-export-note";
  note.textContent = tr("wbExportNote");

  pop.append(
    item(FileDown, tr("wbExportEditable"), () => void exportBoard()),
    item(Camera, tr("wbExportImage"), () => workspace.triggerExportPng(anchor)),
    hr,
    note,
  );
  openPopover(anchor, pop);
}

/** The board closes over marks that are still on the screen: its Back asks before they go. */
function askDiscard(): void {
  const { heading, actions } = discardQuestion({
    onDiscard() {
      dismissPopover();
      void desktop.finishWhiteboardAll().catch(err => showError("leave", err, leaveBoard));
    },
    onCancel: dismissPopover,
    onScreen() {
      dismissPopover();
      void leaveBoard(true);
    },
  });
  const card = document.createElement("div");
  card.className = "wb-discard-popover wb-liquid-dark";
  card.setAttribute("role", "alertdialog");
  card.setAttribute("aria-labelledby", heading.id);
  card.append(heading, actions);
  openPopover((expanded ? topDocPill : floatingHeader).querySelector<HTMLElement>('[data-ctrl-key="W"]') ?? shell, card);
}

/** The board whose picture in the library is older than its drawing. */
let previewDue: string | null = null;
let previewSaving: Promise<void> = Promise.resolve();

function schedulePreviewSave(boardId: string): void {
  previewDue = boardId;
  window.clearTimeout(previewTimer);
  previewTimer = window.setTimeout(() => void flushPreview(), 550);
}

/** Saves the picture that is due, while its board is still the one on the canvas. */
function flushPreview(): Promise<void> {
  window.clearTimeout(previewTimer);
  const id = previewDue;
  previewDue = null;
  if (id && id === activeBoardId) {
    previewSaving = workspace.renderPreviewPng()
      .then(png => (png ? desktop.saveWhiteboardPreview(id, uint8ToBase64(png)) : undefined))
      .then(() => {}, () => {});
  }
  // A picture never keeps the person at the door.
  return Promise.race([previewSaving, new Promise<void>(resolve => window.setTimeout(resolve, 1000))]);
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
    // A write of a board that was deleted meanwhile failed: there is nothing left to save.
    if (!activeBoardId) {
      documents.discard();
      titles.discard();
      return true;
    }
    if (!errorDialog) showError("save", err, flushAutosave);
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
    if (screen) {
      await desktop.switchWhiteboardSurface("screen");
      return;
    }
    // The library reads the pictures again as soon as the board closes.
    await flushPreview();
    if ((await desktop.getWhiteboardState()).hasScreenMarks) askDiscard();
    else await desktop.finishWhiteboardAll();
  } catch (err) {
    showError("leave", err, () => leaveBoard(screen));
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
  const opened = activeTitle;
  input.value = opened;
  input.maxLength = 160;
  input.setAttribute("aria-label", tr("wbBoardName"));
  let done = false;
  const finish = (save: boolean) => {
    if (done) return;
    done = true;
    // A name nobody touched never undoes a rename that arrived from the library meanwhile.
    commitTitleRename(save && input.value !== opened ? input.value : activeTitle);
  };
  const finishWithKey = (save: boolean) => {
    finish(save);
    shell.querySelector<HTMLElement>(".wb-pill-title-btn, .wb-float-title")?.focus();
  };
  input.addEventListener("keydown", ev => {
    ev.stopPropagation();
    if (ev.key === "Enter") {
      ev.preventDefault();
      finishWithKey(true);
    } else if (ev.key === "Escape") {
      ev.preventDefault();
      finishWithKey(false);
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
  exportBtn.setAttribute("aria-label", tr("wbExportConfirm"));
  exportBtn.title = tr("wbExportConfirm");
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
    backBtn.setAttribute("aria-label", tr("wbBackToBoards"));
    backBtn.title = tr("wbBackToBoards");
    backBtn.append(svgIcon(ChevronLeft));
    backBtn.onclick = () => void leaveBoard();

    const titleNode: HTMLElement = editingTitle
      ? makeInlineTitleInput()
      : (() => {
          const b = document.createElement("button");
          b.type = "button";
          b.className = "wb-pill-title-btn";
          b.title = tr("wbRenameBoard");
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
    boardActiveBtn.append(svgIcon(PenTool), document.createTextNode(tr("wbSurfaceBoard")));

    const screenSwitchBtn = document.createElement("button");
    screenSwitchBtn.type = "button";
    screenSwitchBtn.className = "wb-surface-btn";
    screenSwitchBtn.dataset.ctrlKey = "S";
    screenSwitchBtn.append(svgIcon(Monitor), document.createTextNode(tr("wbSurfaceScreen")));
    screenSwitchBtn.onclick = () =>
      void leaveBoard(true);

    const sep2 = document.createElement("span");
    sep2.className = "wb-divider";

    const floatBtn = document.createElement("button");
    floatBtn.type = "button";
    floatBtn.className = "wb-pill-icon-btn";
    floatBtn.dataset.ctrlKey = "F";
    floatBtn.setAttribute("aria-label", tr("wbFloatingWindow"));
    floatBtn.title = tr("wbFloatingWindow");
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
    dismissPopover();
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
          b.title = tr("wbRenameBoard");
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
    screenBtn.append(svgIcon(Monitor), document.createTextNode(tr("wbSurfaceScreen")));
    screenBtn.onclick = () =>
      void leaveBoard(true);

    const sep = document.createElement("span");
    sep.className = "wb-divider";

    const expandBtn = document.createElement("button");
    expandBtn.type = "button";
    expandBtn.className = "wb-float-icon-btn";
    expandBtn.dataset.ctrlKey = "F";
    expandBtn.setAttribute("aria-label", tr("wbExpand"));
    expandBtn.title = tr("wbExpand");
    expandBtn.append(svgIcon(Maximize2));
    expandBtn.onclick = () => void desktop.toggleWhiteboardBoardExpanded();

    const closeBtn = document.createElement("button");
    closeBtn.type = "button";
    closeBtn.className = "wb-float-icon-btn";
    closeBtn.dataset.ctrlKey = "W";
    closeBtn.setAttribute("aria-label", tr("wbBackToBoards"));
    closeBtn.title = tr("wbBackToBoards");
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
      title: tr("wbSelectionCapture"),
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
      title: tr("wbBoardExport"),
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
/** The board that did not open: a later state of the host must not ask for it again by itself. */
let failedBoardId: string | null = null;
/** The board on this window was deleted, and the host closes the window next: no other board takes its place. */
let closing = false;
let boardVisible = false;
async function loadBoardRecord(requestedId: string | null): Promise<void> {
  const target = requestedId ?? "__initial__";
  if (target === loadingBoardId) return;
  const request = ++loadVersion;
  loadingBoardId = target;
  failedBoardId = null;
  try {
    if (target === activeBoardId) return;
    finishEdits();
    if (!(await flushAutosave()) || request !== loadVersion) return;
    await flushPreview();
    if (request !== loadVersion) return;
    let record;
    if (requestedId) {
      record = await desktop.openWhiteboardBoardRecord(requestedId);
    } else {
      const lib = await desktop.listWhiteboardLibrary(false);
      const recent = lib.recents[0];
      record = recent
        ? await desktop.openWhiteboardBoardRecord(recent.id)
        : await desktop.createWhiteboardBoard(tr("wbUntitled"), null, defaultBoardPaper());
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
    if (request !== loadVersion) return;
    failedBoardId = target;
    showError("open", err, () => loadBoardRecord(requestedId));
  } finally {
    if (request === loadVersion) loadingBoardId = null;
  }
}

function applySnapshot(snapshot: WhiteboardSnapshot): void {
  applyWhiteboardLook(snapshot.look);
  const board = snapshot.plan.board;
  boardVisible = board.kind === "visible";
  if (!boardVisible) failedBoardId = null;
  if (!boardVisible || snapshot.activeBoardId) closing = false;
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
  if (closing || (failedBoardId && failedBoardId === (snapshot.activeBoardId ?? "__initial__"))) return;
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
// Also a parked board, opened from Screen without an explicit host ID. The event and the state of the closed window
// arrive in any order.
void desktop.onWhiteboardDeleted(id => {
  if (loadingBoardId === id) {
    ++loadVersion;
    loadingBoardId = null;
  } else if (activeBoardId !== id) return;
  if (activeBoardId === id) {
    activeBoardId = null;
    finishEdits();
    documents.discard();
    titles.discard();
    window.clearTimeout(saveTimer);
    saveTimer = 0;
    window.clearTimeout(previewTimer);
    previewDue = null;
    clearStorageError();
    dismissPopover();
    root.inert = true;
    workspace.loadDocument({});
  }
  closing = boardVisible && !loadingBoardId;
});
void desktop.onWhiteboardRenamed(({ id, title }) => {
  if (id !== activeBoardId || title === activeTitle) return;
  activeTitle = title;
  workspace.editor.name = title;
  if (!editingTitle) renderChrome();
});
void desktop.onWhiteboardBoardCloseRequest(() => void leaveBoard());
void desktop.onWhiteboardBeforeQuit(async () => {
  if (!activeBoardId) return true;
  finishEdits();
  shell.inert = true;
  try {
    if (!(await flushAutosave())) return false;
    await flushPreview();
    return true;
  } finally {
    shell.inert = false;
  }
});
void desktop.onWhiteboardState(applySnapshot);
void desktop.getWhiteboardState().then(applySnapshot);
void desktop.windowReady();
