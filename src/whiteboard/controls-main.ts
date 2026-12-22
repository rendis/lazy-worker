import "./host.css";
import {
  ArrowUpRight,
  Camera,
  Check,
  ChevronDown,
  Clapperboard,
  Crop,
  Ellipsis,
  Eraser,
  Eye,
  EyeOff,
  GripVertical,
  Highlighter,
  Image,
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
  Sticker,
  StickyNote,
  Sun,
  Trash2,
  Type,
  Undo2,
  X,
  createElement,
} from "lucide";
import { desktop, type WhiteboardSnapshot } from "../bridge/desktop";
import { messages } from "../i18n/messages";
import { formatShortcut } from "../ui/shortcut";
import { hideNow } from "../ui/motion";
import { onToolHover, selectionMotion } from "./engine/bar-motion";
import { applyWhiteboardLook, installWhiteboardWindowEnv, nudgeScreenControls } from "./window-env";

type LucideNode = Parameters<typeof createElement>[0];
const t = (en: string, es: string): string => (document.documentElement.lang?.startsWith("es") ? es : en);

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

type SubmenuKind = "none" | "scope" | "capture" | "confirmFinish";

let current: WhiteboardSnapshot | null = null;
let openSubmenu: SubmenuKind = "none";
let movingDisplay: string | null = null;
let failedDisplay: string | null = null;
let lastWindowSize: [number, number] = [0, 0];
let ctrlHintsActive = false;

const INK_ICONS: Record<string, { icon: LucideNode; en: string; es: string }> = {
  pen: { icon: PenTool, en: "Pen", es: "Pluma" },
  pencil: { icon: Pencil, en: "Pencil", es: "Lápiz" },
  highlight: { icon: Highlighter, en: "Highlighter", es: "Resaltador" },
  tape: { icon: PaintRoller, en: "Tape", es: "Cinta" },
};

const TOOL_SPECS: Record<string, { icon: LucideNode; en: string; es: string }> = {
  select: { icon: Lasso, en: "Select · Lasso", es: "Seleccionar · Lazo" },
  ...INK_ICONS,
  eraser: { icon: Eraser, en: "Eraser", es: "Borrador" },
  shape: { icon: Shapes, en: "Shapes", es: "Figuras" },
  arrow: { icon: ArrowUpRight, en: "Arrow", es: "Flecha" },
  text: { icon: Type, en: "Text", es: "Texto" },
  note: { icon: StickyNote, en: "Note", es: "Nota" },
  image: { icon: Image, en: "Insert image", es: "Insertar imagen" },
  elements: { icon: Sticker, en: "Elements", es: "Elementos" },
  laser: { icon: LASER_POINTER_ICON, en: "Laser", es: "Láser" },
  focus: { icon: Sun, en: "Focus", es: "Foco" },
};

function isActiveRegion(snapshot: WhiteboardSnapshot | null): boolean {
  return !!snapshot?.plan.activeRegion;
}

function makeControl(opts: {
  id: string;
  icon: LucideNode;
  trailIcon?: LucideNode;
  title: string;
  ctrlKey: string;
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
  const classes = ["wb-control", "wb-control-icon"];
  if (opts.trailIcon) classes.push("wb-control-chevron");
  if (opts.active) classes.push("active");
  if (opts.extraClass) classes.push(opts.extraClass);
  btn.className = classes.join(" ");
  btn.append(svgIcon(opts.icon));
  if (opts.trailIcon) {
    const chevron = svgIcon(opts.trailIcon);
    chevron.classList.add("wb-chevron-svg");
    btn.append(chevron);
  }
  btn.setAttribute("aria-label", opts.title);
  // Suppress tooltip on currently selected mode or tool.
  if (!opts.active) {
    const toggle = current?.shortcutRegistered && (opts.id === "draw" || opts.id === "interact");
    const keys = toggle && current
      ? formatShortcut(current.shortcut, t(messages.en.launcherSpaceKey, messages.es.launcherSpaceKey))
      : "⌃" + opts.ctrlKey;
    btn.title = `${opts.title} · ${keys}`;
  }
  if (opts.id === "scope" || opts.id === "capture" || (opts.id === "finish" && current?.hasScreenMarks)) {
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
  grip.title = t("Move bar · Shift + arrows", "Mover barra · Mayús + flechas");
  grip.append(svgIcon(GripVertical));
  grip.addEventListener("pointerdown", ev => {
    if (ev.button !== 0) return;
    ev.preventDefault();
    if (openSubmenu !== "none") {
      openSubmenu = "none";
      render();
    }
    void desktop.startWindowDrag();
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
  selected?: boolean;
  danger?: boolean;
  onClick: () => void;
}): HTMLButtonElement {
  const btn = document.createElement("button");
  btn.type = "button";
  btn.setAttribute("role", opts.selected === undefined ? "menuitem" : "menuitemradio");
  if (opts.selected !== undefined) btn.setAttribute("aria-checked", String(opts.selected));
  btn.dataset.ctrlKey = opts.ctrlKey;
  btn.className = opts.danger
    ? "wb-sub-item wb-sub-danger"
    : opts.selected
      ? "wb-sub-item wb-sub-selected"
      : "wb-sub-item";
  btn.append(svgIcon(opts.icon));
  const text = document.createElement("span");
  text.className = "wb-sub-label";
  text.textContent = opts.label;
  btn.append(text);
  if (opts.selected) {
    const check = svgIcon(Check);
    check.classList.add("wb-sub-check");
    btn.append(check);
  }
  btn.addEventListener("click", ev => {
    ev.stopPropagation();
    opts.onClick();
  });
  return btn;
}

function closeSubmenu(): void {
  if (openSubmenu === "none") return;
  openSubmenu = "none";
  render();
}

function toggleSubmenu(kind: SubmenuKind): void {
  openSubmenu = openSubmenu === kind ? "none" : kind;
  render();
}

function syncWindowBounds(): void {
  requestAnimationFrame(() => {
    const pillWidth = Math.ceil(strip.getBoundingClientRect().width);
    if (openSubmenu === "none" || submenu.hidden) {
      const w = Math.max(240, pillWidth);
      const h = ctrlHintsActive ? PILL_HEIGHT + 26 : PILL_HEIGHT;
      if (w !== lastWindowSize[0] || h !== lastWindowSize[1]) {
        lastWindowSize = [w, h];
        void desktop.resizeWhiteboardControls(w, h);
      }
      return;
    }

    const anchorKey = openSubmenu === "scope" ? "scope" : openSubmenu === "capture" ? "capture" : "finish";
    const anchor = strip.querySelector<HTMLElement>(`[data-action="${anchorKey}"]`);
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
    if (targetWidth !== lastWindowSize[0] || h !== lastWindowSize[1]) {
      lastWindowSize = [targetWidth, h];
      void desktop.resizeWhiteboardControls(targetWidth, h);
    }
  });
}

function renderSubmenu(): void {
  const entering = submenu.dataset.kind !== openSubmenu;
  submenu.dataset.kind = openSubmenu;
  submenu.setAttribute("role", openSubmenu === "confirmFinish" ? "dialog" : "menu");
  submenu.removeAttribute("aria-labelledby");
  stage.dataset.submenuOpen = openSubmenu !== "none" ? "true" : "false";
  if (openSubmenu === "none") {
    submenu.replaceChildren();
    hideNow(submenu, true);
    return;
  }

  const isRegion = isActiveRegion(current);
  if (entering) submenu.classList.remove("wb-sub-enter");

  if (openSubmenu === "scope") {
    submenu.replaceChildren(
      makeSubmenuRow({
        icon: Monitor,
        label: t("Whole screen", "Toda la pantalla"),
        ctrlKey: "1",
        selected: !isRegion,
        onClick() {
          closeSubmenu();
          void desktop.setWhiteboardScopeFull();
        },
      }),
      makeSubmenuRow({
        icon: Crop,
        label: t("Select area…", "Seleccionar área…"),
        ctrlKey: "2",
        selected: isRegion,
        onClick() {
          closeSubmenu();
          void desktop.beginWhiteboardRegion();
        },
      }),
    );
    const target = current?.plan.activeDisplay;
    if (target) {
      current?.disconnectedDisplays.forEach(([source, name], index) => {
        const label = movingDisplay === source
          ? t("Moving marks…", "Moviendo marcas…")
          : failedDisplay === source
            ? t("Try again", "Reintentar")
            : t("Move marks here", "Mover marcas aquí");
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
        label: t("Whole screen", "Toda la pantalla"),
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
          label: t("Current area", "Área actual"),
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
        label: t("Select another area…", "Seleccionar otra área…"),
        ctrlKey: isRegion ? "3" : "2",
        onClick() {
          closeSubmenu();
          void desktop.requestWhiteboardScreenCapture("select");
        },
      }),
    );
    submenu.replaceChildren(...rows);
  } else if (openSubmenu === "confirmFinish") {
    const title = document.createElement("p");
    title.className = "wb-sub-heading";
    title.id = "wb-finish-question";
    submenu.setAttribute("aria-labelledby", title.id);
    const words = messages[document.documentElement.lang.startsWith("es") ? "es" : "en"];
    title.textContent = words.wbDiscardQuestion;
    const actions = document.createElement("div");
    actions.className = "wb-sub-actions";

    const doneBtn = document.createElement("button");
    doneBtn.type = "button";
    doneBtn.className = "wb-sub-pill wb-sub-pill-danger";
    doneBtn.append(svgIcon(Trash2), document.createTextNode(words.wbDiscard));
    doneBtn.onclick = () => {
      closeSubmenu();
      void desktop.finishWhiteboardScreen();
    };

    const cancelBtn = document.createElement("button");
    cancelBtn.type = "button";
    cancelBtn.className = "wb-sub-pill";
    cancelBtn.setAttribute("aria-label", t("Cancel", "Cancelar"));
    cancelBtn.append(svgIcon(X));
    cancelBtn.onclick = closeSubmenu;
    cancelBtn.title = words.cancel;
    actions.append(doneBtn, cancelBtn);
    submenu.replaceChildren(title, actions);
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
  const screenMode = snapshot?.plan.controls.screenMode ?? "draw";
  const activeId = snapshot?.plan.activeDisplay;
  const overlay = activeId ? snapshot?.plan.overlays[activeId] : undefined;
  const isRegion = isActiveRegion(snapshot);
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

  // Single unified Screen bar:
  // - Draw mode: Modes | Drawing tools | Undo/Redo/Narration/Shortcuts | Scope/Eye/Capture/Done
  // - Interact mode: compact Modes | Scope | Eye/Capture/Done
  const items: HTMLElement[] = [
    makeGrip(),
    makeControl({
      id: "board",
      icon: Presentation,
      title: t("Board", "Pizarra"),
      ctrlKey: "B",
      active: surface === "board",
      pressed: surface === "board",
      extraClass: "wb-mode-btn",
      onClick() {
        closeSubmenu();
        void desktop.switchWhiteboardSurface("board");
      },
    }),
    makeControl({
      id: "draw",
      icon: Pencil,
      title: t("Draw on screen", "Dibujar en pantalla"),
      ctrlKey: "D",
      active: isDraw,
      pressed: isDraw,
      extraClass: "wb-mode-btn",
      onClick() {
        closeSubmenu();
        if (current?.plan.activeSurface !== "screen") void desktop.switchWhiteboardSurface("screen");
        else void desktop.setWhiteboardScreenMode("draw");
      },
    }),
    makeControl({
      id: "interact",
      icon: MousePointer2,
      title: t("Interact with apps", "Interactuar con apps"),
      ctrlKey: "A",
      active: isInteract,
      pressed: isInteract,
      extraClass: "wb-mode-btn",
      onClick() {
        closeSubmenu();
        void desktop.setWhiteboardScreenMode("interact");
      },
    }),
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
      "elements",
      "image",
      ui.activeTool === "focus" ? "focus" : "laser",
    ];
    items.push(makeSep());
    toolOrder.forEach((toolKey, idx) => {
      if (toolKey === "shape" || toolKey === "text" || toolKey === "laser" || toolKey === "focus") items.push(makeSep());
      const spec = TOOL_SPECS[toolKey] ?? TOOL_SPECS.pen;
      const isSelected = ui.activeTool === toolKey || (toolKey === inkKey && ui.activeTool in INK_ICONS);
      items.push(
        makeControl({
          id: `tool:${toolKey}`,
          icon: spec.icon,
          title: t(spec.en, spec.es),
          ctrlKey: String((idx + 1) % 10),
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
      makeControl({
        id: "more",
        icon: Ellipsis,
        title: t("More tools", "Más herramientas"),
        ctrlKey: "M",
        onClick() {
          closeSubmenu();
          void desktop.requestWhiteboardScreenAction("more");
        },
      }),
      makeSep(),
      makeControl({
        id: "undo",
        icon: Undo2,
        title: t("Undo", "Deshacer"),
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
        title: t("Redo", "Rehacer"),
        ctrlKey: "Y",
        disabled: !ui.canRedo,
        onClick() {
          closeSubmenu();
          void desktop.requestWhiteboardScreenAction("redo");
        },
      }),
      makeControl({
        id: "narrate",
        icon: Clapperboard,
        title: t("Narration", "Narración"),
        ctrlKey: "N",
        active: ui.narrationActive,
        pressed: ui.narrationActive,
        extraClass: "wb-tool-btn",
        onClick() {
          closeSubmenu();
          void desktop.requestWhiteboardScreenAction("narrate");
        },
      }),
      makeControl({
        id: "keys",
        icon: Keyboard,
        title: t("Actions & shortcuts", "Acciones y atajos"),
        ctrlKey: "K",
        onClick() {
          closeSubmenu();
          void desktop.requestWhiteboardScreenAction("keys");
        },
      }),
    );
  }

  items.push(
    makeSep(),
    makeControl({
      id: "scope",
      icon: isRegion ? Crop : Monitor,
      trailIcon: ChevronDown,
      title: isRegion ? t("Area scope", "Alcance: área") : t("Whole screen scope", "Alcance: toda la pantalla"),
      ctrlKey: "S",
      pressed: openSubmenu === "scope",
      extraClass: openSubmenu === "scope" ? "wb-open-trigger" : undefined,
      onClick: () => toggleSubmenu("scope"),
    }),
    makeControl({
      id: "hide",
      icon: hidden ? EyeOff : Eye,
      title: hidden ? t("Show annotations", "Mostrar anotaciones") : t("Hide annotations", "Ocultar anotaciones"),
      ctrlKey: "I",
      active: hidden,
      pressed: hidden,
      onClick() {
        closeSubmenu();
        void desktop.toggleWhiteboardContentHidden();
      },
    }),
    makeControl({
      id: "capture",
      icon: Camera,
      title: t("Capture", "Capturar"),
      ctrlKey: "C",
      pressed: openSubmenu === "capture",
      extraClass: openSubmenu === "capture" ? "wb-open-trigger" : undefined,
      onClick: () => toggleSubmenu("capture"),
    }),
    makeControl({
      id: "finish",
      icon: X,
      title: messages[document.documentElement.lang.startsWith("es") ? "es" : "en"].wbFinishScreen,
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
  if (openSubmenu !== "none" && previous !== openSubmenu) {
    submenu.querySelector<HTMLButtonElement>(openSubmenu === "confirmFinish" ? "button:last-child" : "button")?.focus();
  } else if (openSubmenu !== "none" && menuIndex >= 0) {
    submenu.querySelectorAll("button")[menuIndex]?.focus();
  } else if (action || menuIndex >= 0) {
    const id = action ?? (previous === "confirmFinish" ? "finish" : previous);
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
  if (ev.key === "Control" && !ev.metaKey && !ev.altKey) {
    setCtrlHints(true, true);
    return;
  }
  if (ev.ctrlKey && !ev.metaKey && !ev.altKey) {
    setCtrlHints(true, true);
    if (ev.repeat) return;
    const key = ev.key.toUpperCase();
    if (!/^[A-Z0-9]$/.test(key)) return;
    const scopeRoot = openSubmenu !== "none" ? submenu : strip;
    const target =
      scopeRoot.querySelector<HTMLButtonElement>(`button[data-ctrl-key="${key}"]:not(:disabled)`) ||
      strip.querySelector<HTMLButtonElement>(`button[data-ctrl-key="${key}"]:not(:disabled)`);
    if (target) {
      ev.preventDefault();
      target.click();
    }
  }
});

document.addEventListener("keyup", ev => {
  if (ev.key === "Control") setCtrlHints(false, true);
});

window.addEventListener("blur", () => {
  setCtrlHints(false, true);
  if (openSubmenu !== "none") closeSubmenu();
});

function applySnapshot(snapshot: WhiteboardSnapshot): void {
  current = snapshot;
  stage.dataset.above = String(snapshot.controlsAbove);
  applyWhiteboardLook(snapshot.look);
  if (snapshot.plan.workspaceState !== "active" || (openSubmenu === "confirmFinish" && !snapshot.hasScreenMarks)) {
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
  } else if (action === "toggleScopeMenu") toggleSubmenu("scope");
  else if (action === "toggleCaptureMenu") toggleSubmenu("capture");
});
void desktop.onWhiteboardCtrlHints(({ active }) => setCtrlHints(active, false));
void desktop.getWhiteboardState().then(applySnapshot);
void desktop.windowReady();
