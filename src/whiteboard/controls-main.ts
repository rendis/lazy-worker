import "./host.css";
import {
  ArrowUpRight,
  BrushCleaning,
  Camera,
  Clapperboard,
  Crop,
  Ellipsis,
  Eraser,
  Eye,
  EyeOff,
  GripVertical,
  Highlighter,
  Keyboard,
  Lasso,
  Monitor,
  MousePointer2,
  PaintRoller,
  PenTool,
  Pencil,
  Presentation,
  Redo2,
  Scan,
  Shapes,
  StickyNote,
  SwatchBook,
  Sun,
  Type,
  Undo2,
  X,
  createElement,
} from "lucide";
import { desktop, type WhiteboardSnapshot } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { formatShortcut } from "../ui/shortcut";
import { hideNow } from "../ui/motion";
import { onToolHover, selectionMotion } from "./engine/bar-motion";
import { discardQuestion } from "./finish-dialog";
import { applyWhiteboardLook, installWhiteboardWindowEnv, nudgeScreenControls } from "./window-env";
import { letterKeys, lettersDown, takeLetterKey } from "./keys";
import { tr } from "./words";

type LucideNode = Parameters<typeof createElement>[0];

const LASER_POINTER_ICON: LucideNode = [
  ["path", { d: "M3 17 11 9l4 4-8 8a1.5 1.5 0 0 1-2 0l-2-2a1.5 1.5 0 0 1 0-2ZM9 11l4 4" }],
  ["path", { d: "M13 11l6-6", stroke: "#ff4958", "stroke-width": "2.2" }],
  ["circle", { cx: "20", cy: "4", r: "2.6", fill: "#ff4958", stroke: "none" }],
  ["path", { d: "M13 3h2M21 9v2", stroke: "#ff4958" }],
];

function svgIcon(def: LucideNode): SVGElement {
  const el = createElement(def);
  el.setAttribute("aria-hidden", "true");
  return el;
}

const PILL_HEIGHT = 46;
const stage = document.getElementById("wb-controls-stage")!;
const strip = document.getElementById("wb-controls-strip")!;
const submenu = document.getElementById("wb-controls-submenu")!;
hideNow(submenu, true);

type SubmenuKind = "none" | "more" | "capture" | "cleared" | "confirmFinish";

/** How long the bar offers to undo a Clear. */
const CLEARED_MS = 6000;

let current: WhiteboardSnapshot | null = null;
let openSubmenu: SubmenuKind = "none";
let movingDisplay: string | null = null;
let failedDisplay: string | null = null;
let lastWindowSize: [number, number] = [0, 0];
let lastAnchors = "";
let ctrlHintsActive = false;
let clearedTimer: number | undefined;

const INK_ICONS: Record<string, { icon: LucideNode; name: Message }> = {
  pen: { icon: PenTool, name: "wbToolPen" },
  pencil: { icon: Pencil, name: "wbToolPencil" },
  highlight: { icon: Highlighter, name: "wbToolHighlighter" },
  tape: { icon: PaintRoller, name: "wbToolTape" },
};

const TOOL_SPECS: Record<string, { icon: LucideNode; name: Message }> = {
  select: { icon: Lasso, name: "wbToolSelect" },
  ...INK_ICONS,
  eraser: { icon: Eraser, name: "wbToolEraser" },
  shape: { icon: Shapes, name: "wbToolShapes" },
  arrow: { icon: ArrowUpRight, name: "wbToolArrow" },
  text: { icon: Type, name: "wbToolText" },
  note: { icon: StickyNote, name: "wbToolNote" },
  laser: { icon: LASER_POINTER_ICON, name: "wbToolLaser" },
  focus: { icon: Sun, name: "wbToolFocus" },
};

function isActiveRegion(snapshot: WhiteboardSnapshot | null): boolean {
  return !!snapshot?.plan.activeRegion;
}

function textSpan(className: string, text: string): HTMLSpanElement {
  const span = document.createElement("span");
  span.className = className;
  span.textContent = text;
  return span;
}

function keycap(keys: string): HTMLSpanElement {
  const cap = textSpan("wb-kbd", keys);
  cap.setAttribute("aria-hidden", "true");
  return cap;
}

/** The keys that go from drawing to the apps and back, when macOS gave them to Lazy Worker. */
function modeKeys(): string | undefined {
  return current?.shortcutRegistered ? formatShortcut(current.shortcut, tr("launcherSpaceKey")) : undefined;
}

function makeControl(opts: {
  id: string;
  icon: LucideNode;
  title: string;
  ctrlKey: string;
  /** Words beside the icon, for the two modes. */
  label?: string;
  /** The keys that do it from any app, shown on the button. */
  keys?: string;
  active?: boolean;
  pressed?: boolean;
  disabled?: boolean;
  extraClass?: string;
  onClick: () => void;
}): HTMLButtonElement {
  const btn = document.createElement("button");
  btn.type = "button";
  btn.dataset.action = opts.id;
  btn.dataset.ctrlKey = opts.ctrlKey;
  const classes = ["wb-control"];
  if (!opts.label && !opts.keys) classes.push("wb-control-icon");
  if (opts.active) classes.push("active");
  if (opts.extraClass) classes.push(opts.extraClass);
  btn.className = classes.join(" ");
  btn.append(svgIcon(opts.icon));
  if (opts.label) btn.append(textSpan("wb-control-label", opts.label));
  if (opts.keys) btn.append(keycap(opts.keys));
  btn.setAttribute("aria-label", opts.title);
  // Suppress tooltip on currently selected mode or tool.
  if (!opts.active) {
    const mode = opts.id === "draw" || opts.id === "interact" ? modeKeys() : undefined;
    btn.title = `${opts.title} · ${opts.keys ?? mode ?? letterKeys(opts.ctrlKey)}`;
  }
  if (opts.id === "more" || (opts.id === "finish" && current?.hasScreenMarks)) {
    btn.setAttribute("aria-haspopup", opts.id === "finish" ? "dialog" : "menu");
    btn.setAttribute("aria-expanded", String(!!opts.pressed));
    btn.setAttribute("aria-controls", submenu.id);
  } else if (opts.pressed !== undefined) btn.setAttribute("aria-pressed", String(opts.pressed));
  if (opts.disabled) btn.disabled = true;
  if (opts.active && opts.id.startsWith("tool:")) {
    onToolHover(btn, () => {
      if (openSubmenu === "none") void desktop.requestWhiteboardScreenAction("revealActiveTool");
    });
  }
  btn.addEventListener("click", ev => {
    ev.stopPropagation();
    opts.onClick();
  });
  return btn;
}

function makeGrip(): HTMLSpanElement {
  const grip = document.createElement("span");
  grip.className = "wb-controls-grip";
  grip.setAttribute("aria-hidden", "true");
  grip.title = tr("wbMoveBar");
  grip.append(svgIcon(GripVertical));
  grip.addEventListener("pointerdown", ev => {
    if (ev.button !== 0) return;
    ev.preventDefault();
    if (openSubmenu !== "none") {
      openSubmenu = "none";
      render();
    }
    void desktop.requestWhiteboardScreenAction("moveBar");
  });
  return grip;
}

function makeSep(): HTMLSpanElement {
  const sep = document.createElement("span");
  sep.className = "wb-controls-sep";
  sep.setAttribute("aria-hidden", "true");
  return sep;
}

function makeSubmenuRow(opts: {
  icon: LucideNode;
  label: string;
  ctrlKey: string;
  onClick: () => void;
}): HTMLButtonElement {
  const btn = document.createElement("button");
  btn.type = "button";
  btn.setAttribute("role", "menuitem");
  btn.dataset.ctrlKey = opts.ctrlKey;
  btn.className = "wb-sub-item";
  btn.append(svgIcon(opts.icon));
  btn.append(textSpan("wb-sub-label", opts.label));
  btn.addEventListener("click", ev => {
    ev.stopPropagation();
    opts.onClick();
  });
  return btn;
}

function closeSubmenu(): void {
  if (openSubmenu === "none") return;
  window.clearTimeout(clearedTimer);
  openSubmenu = "none";
  render();
}

function toggleSubmenu(kind: SubmenuKind): void {
  openSubmenu = openSubmenu === kind ? "none" : kind;
  render();
}

/** Marks went away without a question, so the bar offers to bring them back for a moment. */
function offerUndo(): void {
  window.clearTimeout(clearedTimer);
  openSubmenu = "cleared";
  clearedTimer = window.setTimeout(() => {
    if (openSubmenu === "cleared") closeSubmenu();
  }, CLEARED_MS);
  render();
}

/** What acts on the drawing page needs it to take the pointer, so it draws first. */
function inDraw(action: "more" | "narrate" | "keys"): void {
  closeSubmenu();
  void (async () => {
    if (current?.plan.controls.screenMode !== "draw") await desktop.setWhiteboardScreenMode("draw");
    await desktop.requestWhiteboardScreenAction(action);
  })();
}

/** The rows of More, which also have a letter. */
function moreRows(): { icon: LucideNode; label: string; ctrlKey: string; onClick: () => void }[] {
  const region = isActiveRegion(current);
  const rows = [
    {
      icon: Presentation, label: tr("wbOpenBoard"), ctrlKey: "B",
      onClick() {
        closeSubmenu();
        void desktop.switchWhiteboardSurface("board");
      },
    },
    {
      icon: Crop, label: tr(region ? "wbSelectOtherArea" : "wbDrawInArea"), ctrlKey: "S",
      onClick() {
        closeSubmenu();
        void desktop.beginWhiteboardRegion();
      },
    },
  ];
  if (region) {
    rows.push({
      icon: Monitor, label: tr("wbWholeScreen"), ctrlKey: "W",
      onClick() {
        closeSubmenu();
        void desktop.setWhiteboardScopeFull();
      },
    });
  }
  rows.push(
    {
      icon: Camera, label: tr("wbCapture"), ctrlKey: "C",
      onClick() {
        openSubmenu = "capture";
        render();
      },
    },
    { icon: Clapperboard, label: tr("wbNarration"), ctrlKey: "N", onClick: () => inDraw("narrate") },
    { icon: SwatchBook, label: tr("wbMoreTools"), ctrlKey: "T", onClick: () => inDraw("more") },
    { icon: Keyboard, label: tr("wbActionsShortcuts"), ctrlKey: "K", onClick: () => inDraw("keys") },
  );
  return rows;
}

let reported: Promise<unknown> = Promise.resolve();

function reportSize(width: number, height: number): void {
  const left = strip.getBoundingClientRect().left;
  const anchors: Record<string, number> = {};
  for (const button of strip.querySelectorAll<HTMLElement>("[data-action]")) {
    const rect = button.getBoundingClientRect();
    const center = Math.round(rect.left - left + rect.width / 2);
    anchors[button.dataset.action!] = center;
    if (button.classList.contains("wb-tool-btn") && button.classList.contains("active")) anchors["tool:active"] = center;
  }
  const words = JSON.stringify(anchors);
  if (width === lastWindowSize[0] && height === lastWindowSize[1] && words === lastAnchors) return;
  lastWindowSize = [width, height];
  lastAnchors = words;
  // One at a time: the app may finish them in another order, and an old size would stay.
  reported = reported.then(() => desktop.resizeWhiteboardControls(width, height, undefined, anchors)).catch(() => undefined);
}

function syncWindowBounds(): void {
  requestAnimationFrame(() => {
    const pillWidth = Math.ceil(strip.getBoundingClientRect().width);
    if (openSubmenu === "none" || submenu.hidden) {
      const w = Math.max(240, pillWidth);
      const h = ctrlHintsActive ? PILL_HEIGHT + 26 : PILL_HEIGHT;
      reportSize(w, h);
      return;
    }

    // The offer to undo belongs to the whole bar. The rest opens at its button.
    const anchor = openSubmenu === "cleared" ? strip
      : strip.querySelector<HTMLElement>(`[data-action="${openSubmenu === "confirmFinish" ? "finish" : "more"}"]`);
    // Measure the unscaled menu. Its entry animation briefly shrinks the visual bounds.
    const menuWidth = submenu.offsetWidth + 1;
    const stripRect = strip.getBoundingClientRect();
    const targetWidth = Math.max(240, Math.ceil(Math.max(pillWidth, menuWidth + 8)));
    let left = 0;
    if (anchor) {
      const aRect = anchor.getBoundingClientRect();
      left = Math.round(aRect.left - stripRect.left + aRect.width / 2 - menuWidth / 2);
      left = Math.max(0, Math.min(targetWidth - menuWidth, left));
    }
    submenu.style.left = `${left}px`;

    const h = PILL_HEIGHT + submenu.offsetHeight + 14;
    reportSize(targetWidth, h);
  });
}

function renderSubmenu(): void {
  const entering = submenu.dataset.kind !== openSubmenu;
  submenu.dataset.kind = openSubmenu;
  submenu.setAttribute("role", openSubmenu === "confirmFinish" ? "dialog" : openSubmenu === "cleared" ? "status" : "menu");
  submenu.removeAttribute("aria-labelledby");
  stage.dataset.submenuOpen = openSubmenu !== "none" ? "true" : "false";
  if (openSubmenu === "none") {
    submenu.replaceChildren();
    hideNow(submenu, true);
    return;
  }

  const isRegion = isActiveRegion(current);
  if (entering) submenu.classList.remove("wb-sub-enter");

  if (openSubmenu === "more") {
    submenu.replaceChildren(...moreRows().map(makeSubmenuRow));
    const target = current?.plan.activeDisplay;
    if (target) {
      current?.disconnectedDisplays.forEach(([source, name], index) => {
        const label = movingDisplay === source
          ? tr("wbMovingMarks")
          : failedDisplay === source
            ? tr("wbTryAgain")
            : tr("wbMoveMarksHere");
        const button = makeSubmenuRow({
          icon: Monitor,
          label: `${label} · ${name || source}`,
          ctrlKey: String(index + 3),
          async onClick() {
            if (movingDisplay) return;
            movingDisplay = source;
            failedDisplay = null;
            render();
            try {
              await desktop.reassignWhiteboardDisplay(source, target);
              closeSubmenu();
            } catch {
              failedDisplay = source;
            } finally {
              movingDisplay = null;
              render();
            }
          },
        });
        button.disabled = movingDisplay !== null;
        submenu.append(button);
      });
    }
  } else if (openSubmenu === "capture") {
    const rows: HTMLElement[] = [
      makeSubmenuRow({
        icon: Monitor,
        label: tr("wbWholeScreen"),
        ctrlKey: "1",
        onClick() {
          closeSubmenu();
          void desktop.requestWhiteboardScreenCapture("whole");
        },
      }),
    ];
    if (isRegion) {
      rows.push(
        makeSubmenuRow({
          icon: Crop,
          label: tr("wbCurrentArea"),
          ctrlKey: "2",
          onClick() {
            closeSubmenu();
            void desktop.requestWhiteboardScreenCapture("current");
          },
        }),
      );
    }
    rows.push(
      makeSubmenuRow({
        icon: Scan,
        label: tr("wbSelectOtherArea"),
        ctrlKey: isRegion ? "3" : "2",
        onClick() {
          closeSubmenu();
          void desktop.requestWhiteboardScreenCapture("select");
        },
      }),
    );
    submenu.replaceChildren(...rows);
  } else if (openSubmenu === "cleared") {
    const undo = document.createElement("button");
    undo.type = "button";
    undo.className = "wb-sub-pill";
    undo.append(svgIcon(Undo2), tr("wbUndo"));
    undo.addEventListener("click", () => {
      closeSubmenu();
      void desktop.requestWhiteboardScreenAction("undo");
    });
    const done = document.createElement("p");
    done.className = "wb-sub-heading wb-sub-done";
    done.append(svgIcon(BrushCleaning), tr("wbCleared"));
    submenu.replaceChildren(done, undo);
  } else if (openSubmenu === "confirmFinish") {
    const question = discardQuestion({
      onDiscard() {
        closeSubmenu();
        void desktop.finishWhiteboardScreen();
      },
      onCancel: closeSubmenu,
    });
    submenu.setAttribute("aria-labelledby", question.heading.id);
    submenu.replaceChildren(question.heading, question.actions);
  }

  hideNow(submenu, false);
  if (entering) {
    void submenu.offsetWidth;
    submenu.classList.add("wb-sub-enter");
  }
}

function render(): void {
  const focused = document.activeElement;
  const action = focused instanceof HTMLElement ? focused.dataset.action : undefined;
  const menuIndex = Array.from(submenu.querySelectorAll("button")).findIndex(button => button === focused);
  const previous = submenu.dataset.kind;
  const snapshot = current;
  const surface = snapshot?.plan.controls.surface ?? "screen";
  const screenMode = snapshot?.plan.controls.screenMode ?? "interact";
  const activeId = snapshot?.plan.activeDisplay;
  const overlay = activeId ? snapshot?.plan.overlays[activeId] : undefined;
  const hidden = surface === "screen" && overlay?.mode === "hidden";
  const isDraw = surface === "screen" && screenMode === "draw";
  const isInteract = surface === "screen" && screenMode === "interact";
  const ui = snapshot?.overlayUi ?? {
    canUndo: false,
    canRedo: false,
    narrationActive: false,
    activeTool: "pen",
    lastInk: "pen",
  };
  const inkKey = ui.lastInk in INK_ICONS ? ui.lastInk : "pen";

  const slideMode = selectionMotion(strip, ":scope > button.wb-mode-btn.active");
  const slideTool = selectionMotion(strip, ":scope > button.wb-tool-btn.active");

  // One bar in one place for both modes: what is needed at any moment is always on it (draw or use the apps, hide, clear,
  // finish), the tools join it while drawing, and the rest waits in More.
  const keys = modeKeys();
  const items: HTMLElement[] = [
    makeGrip(),
    makeControl({
      id: "draw",
      icon: Pencil,
      title: tr("wbDrawOnScreen"),
      label: tr("wbDrawAction"),
      ctrlKey: "D",
      active: isDraw,
      pressed: isDraw,
      extraClass: "wb-mode-btn",
      onClick() {
        closeSubmenu();
        void desktop.setWhiteboardScreenMode("draw");
      },
    }),
    makeControl({
      id: "interact",
      icon: MousePointer2,
      title: tr("wbInteract"),
      label: tr("wbInteractAction"),
      ctrlKey: "A",
      active: isInteract,
      pressed: isInteract,
      extraClass: "wb-mode-btn",
      onClick() {
        closeSubmenu();
        void desktop.setWhiteboardScreenMode("interact");
      },
    }),
    ...(keys ? [keycap(keys)] : []),
  ];

  if (isDraw) {
    const toolOrder: string[] = [
      "select",
      inkKey,
      "eraser",
      "shape",
      "arrow",
      "text",
      "note",
      ui.activeTool === "focus" ? "focus" : "laser",
    ];
    items.push(makeSep());
    toolOrder.forEach((toolKey, idx) => {
      const spec = TOOL_SPECS[toolKey] ?? TOOL_SPECS.pen;
      const isSelected = ui.activeTool === toolKey || (toolKey === inkKey && ui.activeTool in INK_ICONS);
      items.push(
        makeControl({
          id: `tool:${toolKey}`,
          icon: spec.icon,
          title: tr(spec.name),
          ctrlKey: String(idx + 1),
          active: isSelected,
          pressed: isSelected,
          extraClass: "wb-tool-btn",
          onClick() {
            closeSubmenu();
            void desktop.requestWhiteboardScreenAction(`tool:${toolKey}` as Parameters<typeof desktop.requestWhiteboardScreenAction>[0]);
          },
        }),
      );
    });
    items.push(
      makeSep(),
      makeControl({
        id: "undo",
        icon: Undo2,
        title: tr("wbUndo"),
        ctrlKey: "Z",
        disabled: !ui.canUndo,
        onClick() {
          closeSubmenu();
          void desktop.requestWhiteboardScreenAction("undo");
        },
      }),
      makeControl({
        id: "redo",
        icon: Redo2,
        title: tr("wbRedo"),
        ctrlKey: "Y",
        disabled: !ui.canRedo,
        onClick() {
          closeSubmenu();
          void desktop.requestWhiteboardScreenAction("redo");
        },
      }),
    );
  }

  items.push(
    makeSep(),
    makeControl({
      id: "hide",
      icon: hidden ? EyeOff : Eye,
      title: hidden ? tr("wbShowMarks") : tr("wbHideMarks"),
      ctrlKey: "I",
      keys: snapshot?.hideShortcut ? formatShortcut(snapshot.hideShortcut) : undefined,
      active: hidden,
      pressed: hidden,
      onClick() {
        closeSubmenu();
        void desktop.toggleWhiteboardContentHidden();
      },
    }),
    makeControl({
      id: "clear",
      icon: BrushCleaning,
      title: tr("wbClearMarks"),
      ctrlKey: "L",
      keys: snapshot?.clearShortcut ? formatShortcut(snapshot.clearShortcut) : undefined,
      disabled: !snapshot?.hasActiveMarks,
      onClick: () => void desktop.requestWhiteboardScreenAction("clear"),
    }),
    makeSep(),
    makeControl({
      id: "more",
      icon: Ellipsis,
      title: tr("wbMore"),
      ctrlKey: "M",
      active: isDraw && ui.narrationActive,
      pressed: openSubmenu === "more" || openSubmenu === "capture",
      extraClass: openSubmenu === "more" || openSubmenu === "capture" ? "wb-open-trigger" : undefined,
      onClick: () => toggleSubmenu(openSubmenu === "capture" ? "capture" : "more"),
    }),
    makeControl({
      id: "finish",
      icon: X,
      title: tr("wbFinishScreen"),
      ctrlKey: "X",
      pressed: openSubmenu === "confirmFinish",
      extraClass: openSubmenu === "confirmFinish" ? "wb-control-danger" : undefined,
      onClick() {
        if (current?.hasScreenMarks) {
          toggleSubmenu("confirmFinish");
        } else {
          closeSubmenu();
          void desktop.finishWhiteboardScreen();
        }
      },
    }),
  );

  strip.replaceChildren(...items);
  slideMode?.();
  slideTool?.();
  renderSubmenu();
  if (openSubmenu !== "none" && openSubmenu !== "cleared" && previous !== openSubmenu) {
    submenu.querySelector<HTMLButtonElement>(openSubmenu === "confirmFinish" ? "button:last-child" : "button")?.focus();
  } else if (openSubmenu !== "none" && menuIndex >= 0) {
    submenu.querySelectorAll("button")[menuIndex]?.focus();
  } else if (action || menuIndex >= 0) {
    const id = action ?? (previous === "confirmFinish" ? "finish" : "more");
    strip.querySelector<HTMLButtonElement>(`[data-action="${id}"]`)?.focus();
  }
  syncWindowBounds();
}

function setCtrlHints(active: boolean, notify = false): void {
  if (ctrlHintsActive === active) return;
  ctrlHintsActive = active;
  document.body.dataset.ctrlHints = active ? "true" : "false";
  syncWindowBounds();
  if (notify) void desktop.setWhiteboardCtrlHints(active);
}

document.addEventListener("pointerdown", ev => {
  const target = ev.target as Node | null;
  if (openSubmenu !== "none" && target && !submenu.contains(target) && !strip.contains(target)) {
    closeSubmenu();
  }
});

document.addEventListener("keydown", ev => {
  if (openSubmenu === "none" && nudgeScreenControls(ev, current)) return;
  if (ev.key.startsWith("Arrow") && !ev.metaKey && !ev.ctrlKey && !ev.altKey) {
    const scope = openSubmenu === "none" ? strip : submenu;
    const buttons = Array.from(scope.querySelectorAll<HTMLButtonElement>("button:not(:disabled)"));
    if (!buttons.length) return;
    ev.preventDefault();
    const index = buttons.findIndex(button => button === ev.target);
    const step = ev.key === "ArrowLeft" || ev.key === "ArrowUp" ? -1 : 1;
    const next = index < 0 ? (step === 1 ? 0 : buttons.length - 1) : (index + step + buttons.length) % buttons.length;
    buttons[next].focus();
    return;
  }
  if (ev.key === "i" && !ev.metaKey && !ev.ctrlKey && !ev.altKey && !ev.repeat && openSubmenu === "none") {
    ev.preventDefault();
    void desktop.toggleWhiteboardContentHidden();
    return;
  }
  if (ev.key === "Escape" && openSubmenu !== "none") {
    ev.preventDefault();
    closeSubmenu();
    return;
  }
  if (ev.key === "Escape" && current?.plan.controls.screenMode === "draw") {
    ev.preventDefault();
    void desktop.setWhiteboardScreenMode("interact");
    return;
  }
  if (lettersDown(ev)) {
    setCtrlHints(true, true);
    if (takeLetterKey(ev) || ev.repeat) return;
    const key = ev.key.toUpperCase();
    if (!/^[A-Z0-9]$/.test(key)) return;
    const scopeRoot = openSubmenu !== "none" ? submenu : strip;
    const target =
      scopeRoot.querySelector<HTMLButtonElement>(`button[data-ctrl-key="${key}"]:not(:disabled)`) ||
      strip.querySelector<HTMLButtonElement>(`button[data-ctrl-key="${key}"]:not(:disabled)`);
    if (target) {
      ev.preventDefault();
      target.click();
      return;
    }
    const row = moreRows().find(item => item.ctrlKey === key);
    if (row) {
      ev.preventDefault();
      row.onClick();
    }
  }
});

document.addEventListener("keyup", ev => {
  if (takeLetterKey(ev)) setCtrlHints(false, true);
});

window.addEventListener("blur", () => {
  setCtrlHints(false, true);
  if (openSubmenu !== "none" && openSubmenu !== "cleared") closeSubmenu();
});

function applySnapshot(snapshot: WhiteboardSnapshot): void {
  // Marks after the Clear, drawn or brought back, end the offer to undo it.
  const offered = current?.hasActiveMarks === false;
  current = snapshot;
  stage.dataset.above = String(snapshot.controlsAbove);
  applyWhiteboardLook(snapshot.look);
  if (snapshot.plan.workspaceState !== "active" || (openSubmenu === "confirmFinish" && !snapshot.hasScreenMarks) || (openSubmenu === "cleared" && offered && snapshot.hasActiveMarks)) {
    openSubmenu = "none";
  }
  render();
}

installWhiteboardWindowEnv(() => render());
render();
void desktop.onWhiteboardState(applySnapshot);
void desktop.onWhiteboardScreenAction(({ action }) => {
  if (action === "confirmFinish") {
    openSubmenu = "confirmFinish";
    render();
  } else if (action === "clear") offerUndo();
  else if (action === "toggleMoreMenu") toggleSubmenu("more");
  else if (action === "toggleCaptureMenu") toggleSubmenu("capture");
});
void desktop.onWhiteboardCtrlHints(({ active }) => setCtrlHints(active, false));
void desktop.getWhiteboardState().then(applySnapshot);
void desktop.windowReady();
