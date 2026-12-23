import "./host.css";
import { mediaHooks } from "./media-hooks";
import "./engine/editor.css";
import { discardQuestion } from "./finish-dialog";
import { Check, Crop, X, createElement } from "lucide";
import { desktop, type WhiteboardSnapshot } from "../bridge/desktop";
import { system } from "../bridge/system";
import { hideNow, setHidden } from "../ui/motion";
import {
  askScreenRecording,
  base64ToUint8,
  dismissCaptureDialog,
  openCapturePreview,
  uint8ToBase64,
} from "./engine/capture-preview";
import { clearOfBars, openSpot } from "./engine/placement";
import { compositeDesktopAndMarks } from "./engine/capture-composite";
import type { BoardObject, Box } from "./engine/types";
import { fitScale } from "./engine/drawing";
import { boxCorners, fitDisplayMarks } from "./engine/selection";
import { mountWhiteboardWorkspace } from "./engine/workspace-ui";
import { applyWhiteboardLook, installWhiteboardWindowEnv, nudgeScreenControls } from "./window-env";
import { lettersDown } from "./keys";
import { tr } from "./words";

type LucideNode = Parameters<typeof createElement>[0];
const OVERLAY_PREFIX = "whiteboard-overlay-";

function svgIcon(def: LucideNode): SVGElement {
  const el = createElement(def);
  el.setAttribute("aria-hidden", "true");
  return el;
}

const label = desktop.currentWindowLabel();
const displayId = label.startsWith(OVERLAY_PREFIX) ? label.slice(OVERLAY_PREFIX.length) : "display-1";

const frame = document.getElementById("wb-overlay-frame")!;
const root = document.getElementById("wb-workspace-root")!;
const regionShade = document.getElementById("wb-region-shade")!;
const focusBadge = document.getElementById("wb-focus-badge")!;

let currentSnapshot: WhiteboardSnapshot | null = null;
let badgeTimer: number | undefined;
let pickingCaptureArea = false;

// Interactive 8-handle region adjustment state (`region.png`).
type RegionRect = { x: number; y: number; width: number; height: number };
type HandleKind = "nw" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w" | "move" | "draw";
let draftRegion: RegionRect | null = null;
let regionDrag: { kind: HandleKind; startX: number; startY: number; initial: RegionRect } | null = null;
let captureOrigin: [number, number] | null = null;
let captureBoxEl: HTMLDivElement | null = null;

function showNoticeBadge(text: string, durationMs = 2600): void {
  focusBadge.textContent = text;
  setHidden(focusBadge, false);
  focusBadge.style.top = "";
  const bar = screenTopAnchor();
  const at = focusBadge.getBoundingClientRect();
  if (bar.left < at.right && bar.right > at.left && bar.top < at.bottom && bar.bottom > at.top) focusBadge.style.top = `${bar.bottom + 8}px`;
  window.clearTimeout(badgeTimer);
  badgeTimer = window.setTimeout(() => setHidden(focusBadge, true), durationMs);
}

/** The strip cannot take the keyboard, so what the keyboard asks from the marks is asked and answered over them. */
function finishScreen(): void {
  if (currentSnapshot?.hasScreenMarks || workspace.editor.objects.length > 0) askDiscard();
  else void desktop.finishWhiteboardScreen();
}

function askDiscard(): void {
  if (document.querySelector("dialog[open]")) return;
  const dialog = document.createElement("dialog");
  dialog.className = "wb-discard-popover wb-liquid-dark";
  const close = (after?: () => void) => dismissCaptureDialog(dialog, () => {
    dialog.remove();
    after?.();
  });
  const question = discardQuestion({
    onDiscard: () => close(() => void desktop.finishWhiteboardScreen()),
    onCancel: () => close(),
  });
  dialog.setAttribute("aria-labelledby", question.heading.id);
  dialog.append(question.heading, question.actions);
  dialog.addEventListener("cancel", event => {
    event.preventDefault();
    close();
  });
  dialog.addEventListener("keydown", event => event.stopPropagation());
  document.body.append(dialog);
  dialog.showModal();
  clearOfBars(dialog);
  if (dialog.style.bottom) dialog.style.top = "auto";
  // As on the strip, the safe answer has the focus.
  question.actions.querySelector<HTMLButtonElement>("button:last-child")?.focus();
}

/** Starts the question of macOS, or System Settings when it was answered before. Both need the clicks of the person. */
async function requestScreenRecording(): Promise<void> {
  await desktop.setWhiteboardScreenMode("interact");
  const { supported } = await desktop.requestAppMirrorAccess("screenRecording");
  if (!supported) await desktop.openMeetingPrivacySettings("screenRecording");
}

let camera: AbortController | null = null;
let finishCrop: ((box: Box | null) => void) | null = null;

function endCrop(box: Box | null): void {
  pickingCaptureArea = false;
  captureOrigin = null;
  captureBoxEl?.remove();
  captureBoxEl = null;
  finishCrop?.(box);
  finishCrop = null;
  renderRegionEditor();
}

type CaptureBox = Box & { angle?: number };

function captureBounds(box: CaptureBox) {
  const corners = boxCorners(box);
  const xs = corners.map(([x]) => x);
  const ys = corners.map(([, y]) => y);
  const x = Math.min(...xs);
  const y = Math.min(...ys);
  return { x, y, width: Math.max(...xs) - x, height: Math.max(...ys) - y };
}

async function captureAndPreview(scope: "whole" | "current" | "select" | CaptureBox): Promise<void> {
  const plan = currentSnapshot?.plan;
  const display = currentSnapshot?.displays.find(d => d.id === displayId);
  if (camera || !display || !plan || plan.activeDisplay !== displayId) return;
  const area = plan.activeRegion;
  const overlay = plan.overlays[displayId];
  if (!overlay || (scope === "current" && !area)) return;
  const controller = new AbortController();
  camera = controller;
  const { signal } = controller;
  const selection = typeof scope !== "string";
  let started = false;
  let requestAccess = false;
  root.inert = true;
  try {
    await desktop.requestWhiteboardScreenAction(`captureStart:${displayId}`);
    started = true;
    await desktop.requestWhiteboardScreenAction("captureAccess");
    if (signal.aborted) return;
    let box: CaptureBox | null;
    if (selection) {
      box = scope;
    } else if (scope === "whole") {
      box = { x: 0, y: 0, w: display.frame.width, h: display.frame.height };
    } else if (scope === "current" && area) {
      box = { x: area.x, y: area.y, w: area.width, h: area.height };
    } else {
      box = await new Promise<Box | null>(resolve => {
        finishCrop = resolve;
        pickingCaptureArea = true;
        renderRegionEditor();
      });
    }
    if (!box || signal.aborted) return;
    const captured = await desktop.captureWhiteboardScreen(captureBounds(box));
    if (signal.aborted) return;
    const { x, y, width, height } = captured.rect;
    const source = { x, y, w: width, h: height };
    const marks = overlay.mode === "hidden" ? null :
      await workspace.renderMarksPng(source, fitScale(source, Math.min(2, window.devicePixelRatio || 2)));
    const pngBytes = await compositeDesktopAndMarks(base64ToUint8(captured.pngBase64), marks, source, box, area);
    if (signal.aborted) return;
    await openCapturePreview({
      signal,
      pngBytes,
      title: selection ? tr("wbSelectionCapture") : scope === "whole"
        ? tr("wbScreenCapture") : tr("wbAreaCapture"),
      suggestedName: selection ? "screen-selection.png" : scope === "whole" ? "screen-capture.png" : "screen-area.png",
      async onCopy(bytes) {
        await desktop.copyWhiteboardImage(uint8ToBase64(bytes));
      },
      async onSave(bytes, name) {
        const res = await desktop.saveWhiteboardPng(uint8ToBase64(bytes), name);
        return res.saved;
      },
    });
  } catch (err) {
    if (!signal.aborted) {
      const code = err instanceof Error ? err.message : err;
      if (code === "screenRecordingDenied") requestAccess = await askScreenRecording(signal);
      else showNoticeBadge(tr("wbCaptureFailed"), 3800);
    }
  } finally {
    try {
      if (started && !signal.aborted) await desktop.requestWhiteboardScreenAction(`captureEnd:${displayId}`);
    } finally {
      root.inert = !!draftRegion;
      camera = null;
    }
  }
  if (requestAccess) await requestScreenRecording().catch(() => showNoticeBadge(tr("wbCaptureFailed"), 3800));
}

function positionRegion(box: HTMLElement, bar: HTMLElement, r: RegionRect): void {
  box.style.left = `${r.x}px`;
  box.style.top = `${r.y}px`;
  box.style.width = `${r.width}px`;
  box.style.height = `${r.height}px`;
  const screenBar = screenTopAnchor();
  const panel = { x: r.x + r.width / 2 - 190, width: 380, height: 46 };
  const top = openSpot(r, panel, window.innerHeight, [screenBar], { down: true })?.y
    ?? (screenBar.bottom > window.innerHeight - 66 ? screenBar.top - 54 : window.innerHeight - 58);
  bar.style.top = `${top}px`;
  bar.style.left = `clamp(190px, ${r.x + r.width / 2}px, calc(100% - 190px))`;
}

function renderRegionEditor(): void {
  const overlay = currentSnapshot?.plan.overlays[displayId];
  const selecting = overlay?.mode === "interactive" && overlay.selectingRegion;
  root.inert = !!camera || !!selecting;
  if (!selecting && !pickingCaptureArea) {
    draftRegion = null;
    regionDrag = null;
    regionShade.replaceChildren();
    regionShade.removeAttribute("data-dim");
    hideNow(regionShade, true);
    return;
  }

  hideNow(regionShade, false);
  if (pickingCaptureArea) {
    regionShade.dataset.dim = "full";
    if (!captureBoxEl) regionShade.replaceChildren();
    return;
  }

  // Initialize a generous centered default rectangle when entering `region.png` mode so handles & pill show immediately.
  if (!draftRegion) {
    const w = Math.max(240, Math.round(window.innerWidth * 0.62));
    const h = Math.max(180, Math.round(window.innerHeight * 0.56));
    draftRegion = {
      x: Math.round((window.innerWidth - w) / 2),
      y: Math.round((window.innerHeight - h) / 2),
      width: w,
      height: h,
    };
  }
  regionShade.removeAttribute("data-dim");

  const r = draftRegion;
  const box = document.createElement("div");
  box.className = "wb-region-box";
  box.dataset.handle = "move";

  const handles: [HandleKind, string, string, string][] = [
    ["nw", "0%", "0%", "nwse-resize"],
    ["n", "50%", "0%", "ns-resize"],
    ["ne", "100%", "0%", "nesw-resize"],
    ["e", "100%", "50%", "ew-resize"],
    ["se", "100%", "100%", "nwse-resize"],
    ["s", "50%", "100%", "ns-resize"],
    ["sw", "0%", "100%", "nesw-resize"],
    ["w", "0%", "50%", "ew-resize"],
  ];
  for (const [kind, lx, ty, cursor] of handles) {
    const hEl = document.createElement("span");
    hEl.className = "wb-region-handle";
    hEl.dataset.handle = kind;
    hEl.style.left = lx;
    hEl.style.top = ty;
    hEl.style.cursor = cursor;
    box.append(hEl);
  }

  // Bottom floating confirmation bar (`region.png`): [Crop] Ajustar área | [X] Cancelar | [✓] Listo
  const bar = document.createElement("div");
  bar.className = "wb-region-bar";
  positionRegion(box, bar, r);

  const lbl = document.createElement("span");
  lbl.className = "wb-region-label";
  lbl.append(svgIcon(Crop), document.createTextNode(tr("wbAdjustArea")));

  const sep = document.createElement("span");
  sep.className = "wb-controls-sep";

  const cancelBtn = document.createElement("button");
  cancelBtn.type = "button";
  cancelBtn.className = "wb-control";
  cancelBtn.append(svgIcon(X), document.createTextNode(tr("cancel")));
  cancelBtn.onclick = ev => {
    ev.stopPropagation();
    draftRegion = null;
    void desktop.cancelWhiteboardRegion();
  };

  const doneBtn = document.createElement("button");
  doneBtn.type = "button";
  doneBtn.className = "wb-control wb-control-mint";
  doneBtn.append(svgIcon(Check), document.createTextNode(tr("wbDone")));
  doneBtn.onclick = ev => {
    ev.stopPropagation();
    if (draftRegion && draftRegion.width >= 48 && draftRegion.height >= 48) {
      const confirmed = { ...draftRegion };
      draftRegion = null;
      void desktop.confirmWhiteboardRegion(confirmed);
    }
  };

  bar.append(lbl, sep, cancelBtn, doneBtn);
  regionShade.replaceChildren(box, bar);
}

const workspace = mountWhiteboardWorkspace(root, {
  transparent: true,
  ...mediaHooks(true),
  onDocumentChanged(doc) {
    void desktop.setWhiteboardDisplayMarks(displayId, doc.objects.length > 0);
  },
  onStrokeActive(active) {
    void desktop.setWhiteboardStrokeActive(active ? { surface: "screen", displayId } : null);
  },
  onToggleContentHidden() {
    void desktop.toggleWhiteboardContentHidden();
  },
  onToggleToolbarHidden() {
    void desktop.toggleWhiteboardToolbarHidden();
  },
  onFinish: finishScreen,
  onEscape() {
    void desktop.setWhiteboardScreenMode("interact");
  },
  onClear() {
    // Through the host, which tells the bar to offer the undo. The browser preview has no host.
    if (desktop.currentWindowLabel() === "preview") workspace.clear();
    else void desktop.requestWhiteboardScreenAction("clear");
  },
  onScreenCapture() {
    void desktop.requestWhiteboardScreenAction("toggleCaptureMenu");
  },
  onCaptureSelection(_marksPng, box) {
    void captureAndPreview(box);
  },
  onUiStateChanged(state) {
    if (currentSnapshot?.plan.activeDisplay !== displayId) return;
    void desktop.setWhiteboardOverlayUi(
      state.canUndo,
      state.canRedo,
      state.narrationActive,
      state.activeTool,
      state.lastInk,
    );
  },
  onCtrlHintsChanged(active) {
    void desktop.setWhiteboardCtrlHints(active);
  },
  screenTopAnchor,
});

/** Where the Screen bar, or one of its buttons, is on this page. The bar is another window. */
function screenTopAnchor(target?: string): DOMRect {
  const overlay = currentSnapshot?.plan.overlays[displayId];
  const display = currentSnapshot?.displays.find(d => d.id === displayId);
  const ox = overlay?.mode === "interactive" ? overlay.frame.x : (display?.frame.x ?? 0);
  const oy = overlay?.mode === "interactive" ? overlay.frame.y : (display?.frame.y ?? 0);
  const cf = currentSnapshot?.controlsFrame;
  if (cf) {
    const localY = Math.round(cf.y - oy);
    if (!target) return new DOMRect(cf.x - ox, localY, cf.width, cf.height);
    const anchors = currentSnapshot?.controlsAnchors ?? {};
    // What the bar has no button for opens at More, where it is chosen.
    const center = anchors[target] ?? (target === `tool:${currentSnapshot?.overlayUi.activeTool}` ? anchors["tool:active"] : undefined) ?? anchors.more ?? cf.width / 2;
    return new DOMRect(Math.round(cf.x - ox + center - 17), localY, 34, 46);
  }
  const topInset = display ? Math.max(0, display.visibleFrame.y - display.frame.y) : 37;
  return new DOMRect(Math.round(window.innerWidth / 2) - 17, topInset + 14, 34, 46);
}

/** The room that the bars of the desktop take at each edge, where the desktop keeps them over this window (Linux). */
function barsOf(display: WhiteboardSnapshot["displays"][number] | undefined): string {
  if (system.name !== "linux" || !display) return "0";
  const { frame: all, visibleFrame: free } = display;
  const edges = [free.y - all.y, all.x + all.width - free.x - free.width, all.y + all.height - free.y - free.height, free.x - all.x];
  return edges.map(edge => `${Math.max(0, edge)}px`).join(" ");
}

function applySnapshot(snapshot: WhiteboardSnapshot): void {
  const previousOverlay = currentSnapshot?.plan.overlays[displayId];
  const overlay = snapshot.plan.overlays[displayId];
  // The native plan holds the previous scope privately while the area is being edited.
  if (
    overlay?.mode === "interactive" && overlay.selectingRegion &&
    currentSnapshot?.plan.activeDisplay === displayId && currentSnapshot.plan.activeRegion
  ) {
    draftRegion = { ...currentSnapshot.plan.activeRegion };
  }
  const becameActive = currentSnapshot?.plan.activeDisplay !== displayId || previousOverlay?.mode !== "interactive";
  const barMoved = JSON.stringify([currentSnapshot?.controlsFrame, currentSnapshot?.controlsAnchors]) !== JSON.stringify([snapshot.controlsFrame, snapshot.controlsAnchors]);
  const wasCapturing = currentSnapshot?.plan.capturing;
  currentSnapshot = snapshot;
  applyWhiteboardLook(snapshot.look);
  const isActiveDisplay = snapshot.plan.activeDisplay === displayId;
  frame.style.setProperty("--wb-bars", barsOf(snapshot.displays.find(display => display.id === displayId)));
  if (isActiveDisplay && snapshot.plan.capturing) {
    frame.dataset.border = "false";
    workspace.setToolbarHidden(true);
    workspace.setHidden(!overlay || overlay.mode === "hidden");
    workspace.setLocalOffset(0, 0);
    const area = snapshot.plan.activeRegion;
    root.style.clipPath = area ? `inset(${area.y}px calc(100% - ${area.x + area.width}px) calc(100% - ${area.y + area.height}px) ${area.x}px)` : "";
    return;
  }
  root.style.clipPath = "";
  if (wasCapturing && camera) {
    camera.abort();
    endCrop(null);
  }
  if (!overlay || overlay.mode === "hidden") {
    pickingCaptureArea = false;
    frame.dataset.border = "false";
    renderRegionEditor();
    workspace.setHidden(true);
    workspace.setToolbarHidden(true);
    return;
  }

  workspace.setHidden(false);
  if (overlay.mode === "passThrough") {
    pickingCaptureArea = false;
    frame.dataset.border = "false";
    renderRegionEditor();
    const display = snapshot.displays.find(d => d.id === displayId);
    if (display) workspace.setLocalOffset(overlay.frame.x - display.frame.x, overlay.frame.y - display.frame.y);
    workspace.setToolbarHidden(true);
    return;
  }

  frame.dataset.border = overlay.showBorder ? "true" : "false";
  renderRegionEditor();
  const offset = overlay.localOffset ?? { x: 0, y: 0 };
  workspace.setLocalOffset(offset.x, offset.y);
  workspace.setToolbarHidden(
    !isActiveDisplay || overlay.selectingRegion || pickingCaptureArea || snapshot.plan.controls.toolbarHidden,
  );
  if (becameActive) workspace.syncControls();
  else if (barMoved) workspace.followBars();

  if (snapshot.plan.focusTransferredTo === displayId) {
    const info = snapshot.displays.find(d => d.id === displayId);
    if (info) showNoticeBadge(info.name, 1200);
  }
}

// Window-level editor shortcuts still receive key events when the drawing root is inert.
window.addEventListener("keydown", event => {
  if (document.querySelector("dialog[open]")) return;
  if (!camera && draftRegion) {
    // Keep workspace shortcuts from editing marks behind the area picker.
    event.stopImmediatePropagation();
    if (event.isComposing || event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.key === "Escape") {
      event.preventDefault();
      void desktop.cancelWhiteboardRegion();
    } else if (event.key === "Enter" && !regionShade.contains(event.target as Node)) {
      event.preventDefault();
      regionShade.querySelector<HTMLButtonElement>(".wb-control-mint")?.click();
    }
    return;
  }
  if (!camera) return;
  event.stopImmediatePropagation();
  if (event.key === "Escape" && pickingCaptureArea) endCrop(null);
}, true);

regionShade.addEventListener("pointercancel", () => {
  if (pickingCaptureArea) endCrop(null);
  else if (regionDrag) {
    draftRegion = regionDrag.initial;
    regionDrag = null;
    renderRegionEditor();
  }
});

regionShade.addEventListener("pointerdown", event => {
  if (event.button !== 0) return;
  if ((event.target as HTMLElement).closest(".wb-region-bar")) return;
  event.preventDefault();

  if (pickingCaptureArea) {
    captureOrigin = [event.clientX, event.clientY];
    captureBoxEl?.remove();
    captureBoxEl = document.createElement("div");
    captureBoxEl.className = "wb-region-box";
    regionShade.removeAttribute("data-dim");
    regionShade.replaceChildren(captureBoxEl);
    regionShade.setPointerCapture(event.pointerId);
    return;
  }

  const handleAttr = (event.target as HTMLElement).dataset.handle as HandleKind | undefined;
  if (!draftRegion) return;
  regionDrag = { kind: handleAttr ?? "draw", startX: event.clientX, startY: event.clientY, initial: { ...draftRegion } };
  regionShade.setPointerCapture(event.pointerId);
});

regionShade.addEventListener("pointermove", event => {
  if (pickingCaptureArea && captureOrigin && captureBoxEl) {
    const x = Math.min(captureOrigin[0], event.clientX);
    const y = Math.min(captureOrigin[1], event.clientY);
    const w = Math.abs(event.clientX - captureOrigin[0]);
    const h = Math.abs(event.clientY - captureOrigin[1]);
    captureBoxEl.style.left = `${x}px`;
    captureBoxEl.style.top = `${y}px`;
    captureBoxEl.style.width = `${w}px`;
    captureBoxEl.style.height = `${h}px`;
    return;
  }

  if (!regionDrag || !draftRegion) return;
  const dx = event.clientX - regionDrag.startX;
  const dy = event.clientY - regionDrag.startY;
  const init = regionDrag.initial;
  const minSize = 48;
  const maxW = window.innerWidth;
  const maxH = window.innerHeight;

  let { x, y, width, height } = init;
  switch (regionDrag.kind) {
    case "draw":
      x = Math.max(0, Math.min(maxW - minSize, regionDrag.startX, event.clientX));
      y = Math.max(0, Math.min(maxH - minSize, regionDrag.startY, event.clientY));
      width = Math.min(maxW - x, Math.max(minSize, Math.max(regionDrag.startX, event.clientX) - x));
      height = Math.min(maxH - y, Math.max(minSize, Math.max(regionDrag.startY, event.clientY) - y));
      break;
    case "move":
      x = Math.max(0, Math.min(maxW - width, init.x + dx));
      y = Math.max(0, Math.min(maxH - height, init.y + dy));
      break;
    default: {
      if (regionDrag.kind.includes("w")) {
        const right = init.x + init.width;
        x = Math.max(0, Math.min(right - minSize, init.x + dx));
        width = right - x;
      }
      if (regionDrag.kind.includes("e")) {
        width = Math.max(minSize, Math.min(maxW - init.x, init.width + dx));
      }
      if (regionDrag.kind.includes("n")) {
        const bottom = init.y + init.height;
        y = Math.max(0, Math.min(bottom - minSize, init.y + dy));
        height = bottom - y;
      }
      if (regionDrag.kind.includes("s")) {
        height = Math.max(minSize, Math.min(maxH - init.y, init.height + dy));
      }
      break;
    }
  }
  draftRegion = { x, y, width, height };
  const box = regionShade.querySelector<HTMLElement>(".wb-region-box");
  const bar = regionShade.querySelector<HTMLElement>(".wb-region-bar");
  if (box && bar) positionRegion(box, bar, draftRegion);
});

regionShade.addEventListener("pointerup", event => {
  if (pickingCaptureArea && captureOrigin) {
    const x = Math.min(captureOrigin[0], event.clientX);
    const y = Math.min(captureOrigin[1], event.clientY);
    const width = Math.abs(event.clientX - captureOrigin[0]);
    const height = Math.abs(event.clientY - captureOrigin[1]);
    endCrop(width >= 16 && height >= 16 ? { x, y, w: width, h: height } : null);
    return;
  }
  regionDrag = null;
});

document.addEventListener("keydown", event => {
  if (
    event.defaultPrevented ||
    event.isComposing ||
    (event.altKey && !lettersDown(event)) ||
    event.metaKey ||
    workspace.editor.editing ||
    document.querySelector("dialog[open]")
  ) {
    return;
  }
  if (event.target instanceof HTMLElement && event.target.closest("input,textarea,select,[contenteditable=true]")) {
    return;
  }

  // The letters of the Screen bar work even when focus is on the Screen overlay canvas.
  if (lettersDown(event) && !event.shiftKey && !event.repeat) {
    const k = event.key.toLowerCase();
    const inkKey = currentSnapshot?.overlayUi?.lastInk || "pen";
    const topActions: Record<string, () => void> = {
      b: () => void desktop.switchWhiteboardSurface("board"),
      d: () => void desktop.setWhiteboardScreenMode("draw"),
      a: () => void desktop.setWhiteboardScreenMode("interact"),
      "1": () => workspace.runCommand("select"),
      "2": () => workspace.runCommand(inkKey),
      "3": () => workspace.runCommand("eraser"),
      "4": () => workspace.runCommand("shape"),
      "5": () => workspace.runCommand("arrow"),
      "6": () => workspace.runCommand("text"),
      "7": () => workspace.runCommand("note"),
      "8": () => workspace.runCommand(workspace.editor.tool === "focus" ? "focus" : "laser"),
      m: () => void desktop.requestWhiteboardScreenAction("toggleMoreMenu"),
      t: () => workspace.runCommand("more"),
      s: () => void desktop.beginWhiteboardRegion(),
      l: () => void desktop.requestWhiteboardScreenAction("clear"),
      z: () => workspace.runCommand("undo"),
      y: () => workspace.runCommand("redo"),
      n: () => workspace.runCommand("narrate"),
      k: () => workspace.runCommand("keys"),
      i: () => void desktop.toggleWhiteboardContentHidden(),
      c: () => void desktop.requestWhiteboardScreenAction("toggleCaptureMenu"),
      x: finishScreen,
    };
    if (topActions[k]) {
      event.preventDefault();
      event.stopPropagation();
      topActions[k]();
      return;
    }
    return;
  }

  if (nudgeScreenControls(event, currentSnapshot)) return;
  if (event.ctrlKey || event.shiftKey) return;
  if (event.key.toLowerCase() === "b") {
    void desktop.switchWhiteboardSurface("board");
  }
});

installWhiteboardWindowEnv(() => {
  workspace.syncControls();
  renderRegionEditor();
});
void desktop.onWhiteboardMove(async ({ transfer, move, marks }) => {
  const { fromDisplay, toDisplay, transform } = move;
  const editor = workspace.editor;
  if (marks === null && fromDisplay === displayId) {
    workspace.finishWriting();
    if (editor.objects.length) {
      await desktop.reassignWhiteboardDisplay(fromDisplay, toDisplay, transfer, JSON.stringify(editor.objects));
    }
  } else if (marks !== null && toDisplay === displayId && currentSnapshot?.plan.activeDisplay === displayId) {
    const objects: BoardObject[] = JSON.parse(marks);
    if (!Array.isArray(objects) || !objects.length || editor.drag || editor.editing) return;
    // If the acknowledgment timed out, retrying must never duplicate committed UUIDs.
    const existing = new Set(editor.objects.map(o => o.id));
    const missing = objects.filter(o => !existing.has(o.id));
    if (missing.length) {
      const fitted = fitDisplayMarks(missing, transform, () => editor.allocSeq());
      editor.commit([...editor.objects, ...fitted]);
    }
    await desktop.reassignWhiteboardDisplay(fromDisplay, toDisplay, transfer);
  }
});
void desktop.onWhiteboardState(applySnapshot);
void desktop.onWhiteboardScreenCaptureRequest(({ scope }) => void captureAndPreview(scope));
void desktop.onWhiteboardScreenAction(({ action }) => {
  if (action === "revealActiveTool") {
    workspace.revealActiveTool();
  } else if (action.startsWith("tool:")) {
    workspace.runCommand(action.slice(5));
  } else if (action === "undo" || action === "redo" || action === "narrate" || action === "keys" || action === "more") {
    workspace.runCommand(action);
  } else if (action === "clear") {
    workspace.clear();
  } else if (action === "confirmFinish") {
    askDiscard();
  }
});
void desktop.onWhiteboardCtrlHints(({ active }) => {
  workspace.setCtrlHints(active);
});
void desktop.getWhiteboardState().then(applySnapshot);
void desktop.windowReady();
