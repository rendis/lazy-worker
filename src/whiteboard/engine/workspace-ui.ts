/**
 * Faithful TypeScript port of `docs/design/whiteboard/demo/board.js` adapted to
 * Lazy Worker's architecture, strict CSP, `src/ui/` rules, encrypted autosave,
 * Screen annotation mode, and Stage 6 Narration.
 *
 * Shares the demo’s iconography, contextual strips,
 * custom SVG stroke/tip/width previews, sliding pill transitions, hover hints,
 * Elements gallery, Image import modal, interactive Canvas Ruler, and shortcuts panel.
 */
import {
  BoxSelect,
  BrushCleaning,
  Check,
  Circle,
  createIcons,
  Slash as DiagonalLine,
  DraftingCompass,
  Ellipsis,
  Eraser,
  Eye,
  EyeOff,
  Grid2X2,
  Grid3X3,
  GripVertical,
  Hand,
  Lasso,
  LockOpen,
  Minus,
  MousePointerClick,
  PaintBucket,
  Palette,
  Pencil,
  PencilLine,
  Plus,
  RefreshCcw,
  Scissors,
  Search,
  Spline,
  Square,
  TextCursorInput,
  Timer,
  Trash2,
  TriangleAlert,
  WandSparkles,
  X,
} from "lucide";
import { setIconRenderer } from "../../ui/dom";
import { hideNow } from "../../ui/motion";
import { confirmCard, type ConfirmCard, iconField } from "../../ui/ui";
import { tr } from "../words";
import { barMotion, glideFit, hidePanel, onToolHover, panelMotion, revealOptions, segment, selectionMotion, showPanel } from "./bar-motion";
import { recognize } from "./brush";
import { boardClipboard } from "./clipboard";
import {
  ACTION_SET,
  cmdLabel,
  COMMANDS,
  LASER_POINTER_ICON,
  type LucideNode,
  PAPER_COLORS,
  presetsFor,
  QUICK_COLORS,
  SHAPE_SPECS,
  strokeLabel,
  WRITING_TOOLS,
} from "./commands";
import { hasHandwritingInk, renderContextMenu } from "./context-menu";
import { textPaper } from "./contrast";
import { creationCursors } from "./cursors";
import { client, world } from "./drawing";
import { Editor, uid } from "./editor";
import { boardExport } from "./export-panel";
import { bindDrop, cleanupExtras, createGallery, type ExtrasApi, type GalleryStore, runExtra, snapRuler } from "./extras";
import { clamp } from "./geometry";
import type { RecognizeInk } from "./handwriting";
import { bindInput } from "./input";
import { readBoardFile } from "./media";
import { NarrationSession } from "./narration";
import { narrationControls } from "./narration-bar";
import { button, divider, el, makeIcon, openQuestionDialog } from "./panel-parts";
import { addPanelGrip, bars, clearOfBars, obstacles, openSpot, placeBar, position, type RectLike, resetPanel, setScreenBar } from "./placement";
import { mergeControlChanges, PREFS_STORAGE_KEY, readPreferences, restoreControls, type SavedControlPreferences, savePreferences } from "./preferences";
import { bounds, groupCommand, transform } from "./selection";
import { stylePickers } from "./style-pickers";
import { sizeRange } from "./tool-size";
import { transcribe } from "./transcribe";
import type { BoardDocument, BoardObject, Box, EditorTool, NoteObject, PaperPattern, Point2, ShapeObject, TextObject } from "./types";
import { editTextObject, fitText, growText } from "./writing";

/** The glyphs that the shared question names (`confirmCard`). */
setIconRenderer(() => createIcons({ icons: { Trash2, TriangleAlert, X } }));

export type WhiteboardWorkspaceHooks = {
  transparent: boolean;
  onDocumentChanged?: (doc: BoardDocument) => void;
  onStrokeActive?: (active: boolean) => void;
  onToggleExpand?: () => void;
  onToggleContentHidden?: () => void;
  onToggleToolbarHidden?: () => void;
  onFinish?: () => void;
  onScreenCapture?: () => void;
  onCaptureSelection?: (png: Uint8Array, box: Box) => void;
  onExportPng?: (png: Uint8Array) => void;
  onRename?: (name: string) => void;
  galleryStore?: GalleryStore;
  onRecognizeInk?: RecognizeInk;
  onFetchImage?: (url: string) => Promise<Blob>;
  onStoreImageBytes?: (bytes: Uint8Array, mime: string) => Promise<{ uri: string; id: string; mime: string } | null>;
  onImportLwboardBytes?: (bytes: Uint8Array) => Promise<void>;
  onUiStateChanged?: (state: {
    canUndo: boolean;
    canRedo: boolean;
    narrationActive: boolean;
    activeTool: string;
    lastInk: string;
  }) => void;
  onCtrlHintsChanged?: (active: boolean) => void;
  isExpanded?: () => boolean;
  showToolbar?: boolean;
  externalDocChrome?: boolean;
  /** Optional container inside the unified top Board pill so History/Paper/Keys/Narration/Hide merge into 1 bar. */
  historySlot?: HTMLElement;
  /** Screen control bounds, or a single button anchor when a target is supplied. */
  screenTopAnchor?: (target?: string) => DOMRect;
  /** Escape with nothing left to close: Screen goes back to the apps. */
  onEscape?: () => void;
  /** Screen clears without a question: its bar offers to undo it. */
  onClear?: () => void;
};

export type WhiteboardWorkspaceHandle = {
  editor: Editor;
  setLocalOffset(x: number, y: number): void;
  setHidden(hidden: boolean): void;
  setToolbarHidden(hidden: boolean): void;
  setCtrlHints(active: boolean): void;
  runCommand(id: string): void;
  revealActiveTool(): void;
  finishWriting(): void;
  /** Removes every mark, as one step to undo. */
  clear(): void;
  loadDocument(doc: Partial<BoardDocument>): void;
  renderMarksPng(box: Box, scale?: number): Promise<Uint8Array>;
  renderPreviewPng(): Promise<Uint8Array | null>;
  triggerExportPng(anchor: HTMLElement): void;
  syncControls(): void;
  /** The Screen bar moved: what hangs from it goes along. */
  followBars(): void;
  destroy(): void;
};

export function mountWhiteboardWorkspace(
  container: HTMLElement,
  hooks: WhiteboardWorkspaceHooks,
): WhiteboardWorkspaceHandle {
  const transparent = hooks.transparent;

  const surface = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  surface.id = "surface";
  surface.tabIndex = 0;
  surface.setAttribute("role", "application");
  surface.setAttribute(
    "aria-label",
    transparent ? tr("wbScreenAnnotation") : tr("wbInfiniteBoard"),
  );

  const spotlight = el("div");
  spotlight.id = "spotlight";

  const docBar = el("header", null, "wb-glass");
  docBar.id = "document";
  hideNow(docBar, transparent || Boolean(hooks.externalDocChrome));

  const historyBar = el("div", null, "wb-glass");
  historyBar.id = "history";

  const zoomBar = el("div", null, "wb-glass");
  zoomBar.id = "zoom";
  hideNow(zoomBar, transparent);

  const tools = el("div", null, "wb-glass");
  tools.id = "tools";
  tools.setAttribute("role", "toolbar");
  tools.setAttribute("aria-label", tr("tools"));

  const quick = el("div", null, "wb-glass");
  quick.id = "quick";
  quick.setAttribute("role", "toolbar");
  hideNow(quick, true);

  const context = el("div", null, "wb-glass");
  context.id = "context";
  hideNow(context, true);

  const menu = el("aside", null, "wb-glass");
  menu.id = "options";
  hideNow(menu, true);

  const narrationBar = el("div", null, "wb-glass wb-narration-bar");
  narrationBar.id = "wb-narration";
  narrationBar.setAttribute("role", "toolbar");
  narrationBar.setAttribute("aria-label", tr("wbNarration"));
  hideNow(narrationBar, true);

  const feedback = el("div");
  feedback.id = "feedback";
  feedback.setAttribute("role", "status");
  hideNow(feedback, true);

  container.replaceChildren(
    surface,
    spotlight,
    docBar,
    historyBar,
    zoomBar,
    tools,
    quick,
    context,
    menu,
    narrationBar,
    feedback,
  );

  const config = readPreferences();
  const recentColors = (saved: SavedControlPreferences) =>
    Array.isArray(saved.recent) ? saved.recent.filter(c => typeof c === "string" && /^#[\da-f]{6}$/i.test(c)).slice(0, 6) : [];
  const pinnedColors = (saved: SavedControlPreferences): Record<string, string[]> =>
    Object.fromEntries(Object.entries(QUICK_COLORS).map(([type, defaults]) => {
      const colors = saved.pins?.[type];
      return [type, Array.isArray(colors) && colors.every(c => typeof c === "string" && /^#[a-f0-9]{6}$/i.test(c))
        ? colors.map(c => c.toLowerCase()) : [...defaults]];
    }));
  let recent = recentColors(config);
  const pins = pinnedColors(config);
  let lastInk: EditorTool =
    config.lastInk && WRITING_TOOLS.includes(config.lastInk) ? config.lastInk : "pen";
  let popup = "";
  let clearAsk: ConfirmCard | undefined;
  let anchorButton: DOMRect | null = null;
  let opener: HTMLElement | null = null;
  let menuPoint: Point2 | null = null;
  let barHidden = hooks.showToolbar === false;
  setScreenBar(() => (transparent && !barHidden && hooks.screenTopAnchor?.()) || null);
  let collapsedTool: EditorTool | null = null;
  let panelSelection = "";
  let toastTimer = 0;
  let endWrite: (() => void) | null = null;
  let activeDraft: ShapeObject | TextObject | NoteObject | null = null;

  function publishDocument(): void {
    if (!hooks.onDocumentChanged) return;
    const doc = e.doc;
    const draft = activeDraft;
    if (draft) {
      doc.objects = doc.objects.some(item => item.id === draft.id)
        ? doc.objects.map(item => item.id === draft.id ? draft : item)
        : [...doc.objects, draft];
    }
    hooks.onDocumentChanged(doc);
  }
  const narration = new NarrationSession();

  const basicTools: string[] = [
    "select",
    ...(transparent ? [] : ["pan"]),
    "pen",
    "pencil",
    "highlight",
    "tape",
    "arrow",
    "shape",
    "text",
    "note",
    "eraser",
    "laser",
    "focus",
    "elements",
    ...(hooks.onStoreImageBytes ? ["image"] : []),
  ];
  const availableTools = [...basicTools, "ruler", "hide", ...(transparent ? [] : ["paper"]), "undo", "redo"];

  const e = new Editor(surface, {
    transparent,
    changed,
    onViewportChanged: publishDocument,
    onMutated: () => {
      playback.reconcile();
      publishDocument();
    },
    projectScene: objects => narration.project(objects),
    write: item => write(item),
    insertionCenter: (w, h) => insertionCenter(w, h),
    onStrokeActive: hooks.onStrokeActive,
  });

  restoreControls(e, config);
  if (!transparent && e.defaultPaper) e.reset({ paper: e.defaultPaper });
  if (
    typeof config.tool === "string" &&
    config.tool in e.styles &&
    !(transparent && config.tool === "pan")
  ) {
    e.tool = config.tool as EditorTool;
  }

  // The separate Screen controls window opens the strip on the first tool action.
  if (transparent) collapsedTool = e.tool;

  const shortcutTools = Object.keys(COMMANDS).filter(k => /^[A-Z]$/.test(COMMANDS[k].key || ""));
  function shortcut(key: string): string | undefined {
    const found = shortcutTools.find(k => COMMANDS[k].key === key.toUpperCase());
    if (transparent && (found === "pan" || found === "paper")) return undefined;
    return found;
  }

  function trackColor(c: string): void {
    recent = [c, ...recent.filter(v => v !== c)].slice(0, 6);
  }

  function controlSnapshot(): SavedControlPreferences {
    return JSON.parse(JSON.stringify({ recent, pins, styles: e.styles, prefs: e.prefs, lastInk }));
  }

  let previousControls = controlSnapshot();
  let refreshControls = false;
  function syncPreferences(): void {
    if (!refreshControls || e.drag || e.editing) return;
    refreshControls = false;
    const latest = readPreferences();
    restoreControls(e, latest);
    recent = recentColors(latest);
    Object.assign(pins, pinnedColors(latest));
    if (latest.lastInk && WRITING_TOOLS.includes(latest.lastInk)) lastInk = latest.lastInk;
    previousControls = controlSnapshot();
  }

  function onControlStorage(event: StorageEvent): void {
    if (event.key !== PREFS_STORAGE_KEY) return;
    refreshControls = true;
    if (!e.drag && !e.editing) changed();
  }

  function persist(extra: SavedControlPreferences = {}): void {
    try {
      const next = controlSnapshot();
      savePreferences({ ...mergeControlChanges(readPreferences(), previousControls, next), ...extra });
      previousControls = next;
    } catch {
      toast(tr("wbPreferencesFailed"));
    }
  }

  function toast(text: string): void {
    feedback.textContent = text;
    hideNow(feedback, false);
    clearOfBars(feedback);
    window.clearTimeout(toastTimer);
    toastTimer = window.setTimeout(() => hideNow(feedback, true), text.length > 65 ? 5500 : 2400);
  }

  function dismissHint(): void {
    document.querySelector(".control-hint")?.remove();
  }

  function place(node: HTMLElement, cx: number, cy: number): void {
    node.style.left = `${clamp(cx, 7, window.innerWidth - node.offsetWidth - 7)}px`;
    node.style.top = `${clamp(cy, 7, window.innerHeight - node.offsetHeight - 7)}px`;
  }

  function hint(b: HTMLElement): void {
    const text = b.title;
    if (!text) return;
    b.removeAttribute("title");
    b.dataset.hintText = text;
    if (b.dataset.hintBound === "true") return;
    b.dataset.hintBound = "true";
    b.addEventListener("pointerenter", event => {
      if (event.buttons || event.pointerType === "touch") return;
      // Suppress hover tooltip on the already-selected main toolbar item.
      if (b.closest("#tools") && (b.classList.contains("active") || b.getAttribute("aria-pressed") === "true")) {
        dismissHint();
        return;
      }
      const label = b.dataset.hintText;
      if (!label) return;
      dismissHint();
      const tip = el("div", label, "control-hint");
      document.body.append(tip);
      const r = b.getBoundingClientRect();
      const row = b.closest(".wb-glass")?.getBoundingClientRect() ?? r;
      const width = tip.offsetWidth;
      const height = tip.offsetHeight;
      const x = clamp(r.left + (r.width - width) / 2, 7, window.innerWidth - width - 7);
      // The Screen toolbar lives in a separate native window, above the overlay.
      const panels = Array.from(document.querySelectorAll(".wb-glass"), panel => panel.getBoundingClientRect());
      const screenBar = hooks.screenTopAnchor?.();
      if (screenBar) panels.push(screenBar);
      const occupied = panels.filter(p => p.height && p.left < x + width && p.right > x);
      const above = (p: DOMRect) => p.top - height - 6;
      const below = (p: DOMRect) => p.bottom + 6;
      const candidates = [above(row), below(row), ...occupied.flatMap(p => [above(p), below(p)])];
      const y = candidates.find(top =>
        top >= 7 && top + height <= window.innerHeight - 7 &&
        occupied.every(p => top + height <= p.top || top >= p.bottom),
      );
      place(tip, x, y ?? (row.top > window.innerHeight / 2 ? above(row) : below(row)));
    });
    b.addEventListener("pointerleave", dismissHint);
    b.addEventListener("pointerdown", dismissHint);
    b.addEventListener("blur", dismissHint);
  }

  function btn(k: string, showLabel = false): HTMLButtonElement {
    const spec = COMMANDS[k];
    let title = spec ? tr(spec.label) : k;
    let iconDef = spec?.icon ?? Ellipsis;
    const key = spec?.key;
    if (k === "lock" && e.selected.some(o => o.locked)) {
      title = tr("wbUnlock");
      iconDef = LockOpen;
    }
    if (k === "float" && hooks.isExpanded && !hooks.isExpanded()) {
      title = tr("wbExpandBoard");
    }
    if (k === "hide" && e.contentHidden) {
      title = tr("wbShowContent");
      iconDef = Eye;
    }
    const b = button(title, iconDef, target => run(k, target), showLabel, key);
    b.dataset.command = k;
    if (showLabel) b.classList.add("item");
    if (e.tool === k) {
      b.classList.add("active");
      b.setAttribute("aria-pressed", "true");
    }
    if (k === "narrate" && narration.snapshot().active) {
      b.classList.add("active");
      b.setAttribute("aria-pressed", "true");
    }
    if (k === "hide" && e.contentHidden) {
      b.classList.add("active");
      b.setAttribute("aria-pressed", "true");
    }
    b.disabled =
      (k === "undo" && !e.log.undoable) ||
      (k === "redo" && !e.log.redoable) ||
      (k === "apply" && !clipboard.copied().length);
    return b;
  }

  function ask(title: string, value: string, accept: (val: string) => void): void {
    const d = openQuestionDialog(title, Pencil);
    const f = el("footer");
    const input = el("input");
    input.value = value;
    input.setAttribute("aria-label", title);
    d.append(input);
    const yes = button(tr("wbDone"), null, () => {
      d.close();
      accept(input.value);
    });
    yes.prepend(makeIcon(Check));
    yes.className = "active";
    f.append(
      button(tr("cancel"), X, () => d.close(), true),
      yes,
    );
    d.append(f);
    d.showModal();
    input.select();
    input.onkeydown = ev => {
      if (ev.key === "Enter") yes.click();
    };
  }

  function close(): void {
    dismissHint();
    hidePanel(menu);
    document.querySelector(".sample-picker.active")?.classList.remove("active");
    popup = "";
    menuPoint = null;
  }

  function show(k: string, anchor: HTMLElement | DOMRect | null | undefined, render: () => void): void {
    const resize = panelMotion(menu);
    const entering = menu.hidden || popup !== k;
    let b: HTMLElement | null = anchor instanceof DOMRect ? null : (anchor ?? null);
    if (k === "style" && (!b || !quick.contains(b))) {
      const active = e.selected.length
        ? context.querySelector<HTMLElement>("[data-command=style]")
        : quick.querySelector<HTMLElement>("[data-command=style]") ||
          quick.querySelector<HTMLElement>(".active") ||
          tools.querySelector<HTMLElement>(".active");
      if (active?.getClientRects().length) b = active;
    }
    opener = b;
    if (anchor instanceof DOMRect) anchorButton = anchor;
    menu.replaceChildren();
    showPanel(menu);
    popup = k;
    document.querySelector(".sample-picker.active")?.classList.remove("active");
    if (b?.dataset.picker === k) b.classList.add("active");
    menu.dataset.panel = k;
    render();
    if (e.ids.length && ((b && context.contains(b)) || ["actions", "position", "style", "color"].includes(k))) {
      addPanelGrip(menu, tr("wbMovePanel"));
    }
    if (entering) revealOptions(menu);
    placeMenu();
    resize?.();
  }

  /** Puts the open panel beside the bar it came from, on the side that its other bars leave free. */
  function placeMenu(): void {
    if (opener?.isConnected && opener.getClientRects().length) anchorButton = opener.getBoundingClientRect();
    else if (transparent && (popup === "more" || popup === "keys")) anchorButton = hooks.screenTopAnchor?.(popup) ?? anchorButton;
    const rect = (anchorButton ??= tools.getBoundingClientRect());
    const strip = opener?.closest(".wb-glass")?.getBoundingClientRect() ?? rect;
    menu.style.maxHeight = "";
    const width = menu.offsetWidth;
    const height = menu.offsetHeight;
    const x = clamp(rect.left + (rect.width - width) / 2, 7, window.innerWidth - width - 7);
    const behind = opener && context.contains(opener) ? selectionRect() : null;
    const spot = openSpot(strip, { x, width, height }, window.innerHeight, bars(), { behind });
    if (spot) {
      menu.style.maxHeight = `${spot.room}px`;
      place(menu, x, spot.y);
    } else {
      const beside = rect.right + width + 16 <= window.innerWidth ? rect.right + 10 : rect.left - width - 10;
      place(menu, beside, rect.top + (rect.height - height) / 2);
    }
  }

  /** The options of the tool open from its button, toward the larger part of the page, where their own panels have room too. */
  function alignQuick(): void {
    if (quick.hidden) return;
    const bar = tools.getBoundingClientRect();
    const anchor = transparent && hooks.screenTopAnchor
      ? hooks.screenTopAnchor(`tool:${e.tool}`)
      : tools.querySelector<HTMLElement>(".active")?.getBoundingClientRect() || bar;
    const strip = transparent ? anchor : bar;
    place(
      quick,
      anchor.left + (anchor.width - quick.offsetWidth) / 2,
      strip.top + strip.height / 2 < window.innerHeight / 2 ? strip.bottom + 8 : strip.top - quick.offsetHeight - 8,
    );
  }

  /** What hangs from the bars follows them when they move. */
  function followBars(): void {
    alignQuick();
    const box = context.hidden ? null : selectionRect();
    if (box) placeBar(context, box);
    clearOfBars(narrationBar);
    clearOfBars(feedback);
    if (!menu.hidden && !menuPoint) placeMenu();
  }

  function chosenColors(o: Record<string, unknown>, patch: Record<string, unknown>): Record<string, unknown> {
    const paperColor = transparent ? "#ffffff" : e.log.state.paper.color;
    if (typeof patch.color === "string") patch.colorPaper = paperColor;
    if (typeof patch.textColor === "string") {
      patch.textPaper = textPaper({ ...o, ...patch } as unknown as BoardObject, paperColor);
    }
    return patch;
  }

  const { choose, colors, fillColors, heading, number, picker, styleControls, toggle } = stylePickers({
    menu, context, pins, recent: () => recent, popup: () => popup, show, close, hint, dismissHint, toast, persist, trackColor, chosenColors, toolbar,
  });

  function removeTapes(): void {
    close();
    const ids = e.objects.filter(o => o.type === "tape" && !o.locked).map(o => o.id);
    if (ids.length) e.remove(ids);
  }

  function eraserControls(s: typeof e.styles.eraser): void {
    const drawSize = (b: HTMLButtonElement, i: number) => {
      const diameter = s.sizes[i];
      b.title = `${tr("wbSize")} ${i + 1} · ${Number(diameter.toFixed(1))} px · ${
        i === s.slot ? tr("wbClickToAdjust") : tr("wbClickToUse")
      }`;
      b.style.setProperty("--diameter", `${Math.min(23, Math.max(5, Math.sqrt(diameter) * 3))}px`);
      b.setAttribute("aria-pressed", String(i === s.slot));
    };
    s.sizes.forEach((diameter, i) => {
      const b = button(`${tr("wbSize")} ${i + 1}`, Circle, () => {
        if (i !== s.slot) {
          close();
          s.slot = i as 0 | 1 | 2;
          s.size = diameter;
          persist();
          toolbar();
          return;
        }
        if (popup === "diameter") {
          close();
          return;
        }
        show("diameter", b, () => {
          const update = (value: number) => {
            s.sizes[i] = s.size = value;
            drawSize(b, i);
            e.updateEraser();
          };
          number(
            tr("wbDiameter"),
            s.size,
            ...sizeRange("eraser"),
            v => {
              update(v);
              persist();
            },
            true,
            "",
            update,
          );
        });
      });
      b.className = "eraser-size";
      b.replaceChildren(el("i"));
      drawSize(b, i);
      quick.append(segment(b, "diameter"));
    });
    quick.append(divider(), btn("clear"));
  }

  function collapseQuick(): void {
    if (quick.hidden) return;
    collapsedTool = e.tool;
    hidePanel(quick);
    const active = tools.querySelector<HTMLElement>("button.active");
    if (active) {
      active.setAttribute("aria-expanded", "false");
    }
  }

  function quickControls(): void {
    const type = e.tool;
    const s = e.styles[type] as Record<string, unknown> | undefined;
    const changing = quick.dataset.tool !== type || quick.hidden;
    const writing = WRITING_TOOLS.includes(type);
    const sameLanguage = quick.lang === document.documentElement.lang;
    quick.lang = document.documentElement.lang;
    const previous = writing && sameLanguage && !quick.hidden ? quick.querySelector<HTMLElement>(".ink-options") : null;
    const entering = changing && !previous;
    const transition = entering ? panelMotion(quick) : barMotion(previous || quick);
    quick.dataset.tool = type;
    if (type !== collapsedTool) collapsedTool = null;
    if (collapsedTool === type || barHidden || e.contentHidden || e.ids.length || e.editing || !s) {
      hidePanel(quick);
      return;
    }
    showPanel(quick);
    if (!previous) quick.replaceChildren();
    let controls: HTMLElement = quick;
    if (writing) {
      controls = previous || el("div", null, "ink-options");
      if (!previous) {
        quick.append(...WRITING_TOOLS.map(k => btn(k)), divider(), controls);
      } else {
        controls.replaceChildren();
        for (const b of Array.from(quick.querySelectorAll<HTMLButtonElement>(":scope > button"))) {
          const active = b.dataset.command === type;
          b.classList.toggle("active", active);
          b.setAttribute("aria-pressed", String(active));
        }
      }
    }
    quick.setAttribute("aria-label", `${tr("wbOptionsFor")} ${cmdLabel(type)}`);

    function choice(
      label: string,
      iconDef: LucideNode,
      active: boolean,
      patch: Record<string, unknown>,
    ): HTMLButtonElement {
      const b = button(label, iconDef, () => {
        close();
        if (type === "laser" && "fixed" in patch) {
          if (!patch.fixed && s?.fixed) e.clearLaser(true);
          e.laserEraser = false;
        }
        Object.assign(s!, chosenColors(s!, patch));
        const c = (patch.color || patch.textColor || patch.fill) as string | undefined;
        if (c && c !== "none") trackColor(c);
        persist();
        toolbar();
      });
      b.setAttribute("aria-pressed", String(active));
      if (type === "eraser" || type === "select" || type === "shape" || "fixed" in patch) segment(b, "mode");
      controls.append(b);
      return b;
    }

    if (type === "pen" || type === "pencil") {
      const updateHold = (b: HTMLButtonElement) => {
        b.setAttribute("aria-pressed", String(e.prefs.hold));
        b.title = `${b.getAttribute("aria-label") ?? ""} · ${
          e.prefs.hold ? tr("wbOnHint") : tr("wbOffHint")
        }`;
      };
      const hold = button(tr("wbHoldShapes"), DraftingCompass, b => {
        close();
        e.prefs.hold = !e.prefs.hold;
        persist();
        updateHold(b);
      });
      hold.className = "recognize";
      updateHold(hold);
      controls.append(hold);
    }

    if (type === "eraser") {
      const wholeBtn = choice(tr("wbEraseStroke"), Eraser, !s.partial, { partial: false });
      wholeBtn.classList.add("wb-labeled-mode");
      wholeBtn.append(tr("wbEraseStroke"));
      const partialBtn = choice(tr("wbErasePartial"), Scissors, Boolean(s.partial), { partial: true });
      partialBtn.classList.add("wb-labeled-mode");
      partialBtn.append(tr("wbErasePartial"));
      quick.append(divider());
      eraserControls(e.styles.eraser);
    }

    if (type === "pan") {
      const modes = el("div", null, "hand-modes");
      const sync = () => {
        Array.from(modes.children).forEach((b, i) => {
          b.setAttribute("aria-pressed", String(Boolean(i) === Boolean(s.clickSelect)));
        });
      };
      const modeSpecs: [string, LucideNode, boolean][] = [
        [tr("wbPanOnly"), Hand, false],
        [tr("wbPanSelect"), MousePointerClick, true],
      ];
      for (const [label, iconDef, clickSelect] of modeSpecs) {
        modes.append(
          button(label, iconDef, () => {
            close();
            s.clickSelect = clickSelect;
            sync();
            persist();
          }),
        );
      }
      for (const b of Array.from(modes.children)) segment(b as HTMLButtonElement, "hand");
      sync();
      quick.append(modes);
    }

    if (type === "select") {
      const rectBtn = choice(tr("wbLassoRectangular"), BoxSelect, !s.free, { free: false });
      rectBtn.classList.add("wb-labeled-mode");
      rectBtn.append(tr("wbRectangular"));
      const freeBtn = choice(tr("wbLassoFreeform"), Lasso, Boolean(s.free), { free: true });
      freeBtn.classList.add("wb-labeled-mode");
      freeBtn.append(tr("wbFreeform"));
    }

    if (type === "shape") {
      for (const spec of SHAPE_SPECS) {
        choice(tr(spec.label), spec.icon, spec.id === s.shape, { shape: spec.id });
      }
    }

    if (type === "laser") {
      choice(tr("wbDot"), Circle, !s.line && !s.fixed, { line: false, fixed: false });
      choice(tr("wbTrailTemporary"), Spline, Boolean(s.line && !s.fixed), { line: true, fixed: false });
      const fixed = choice(tr("wbTrailFixed"), PencilLine, Boolean(s.fixed && !e.laserEraser), {
        line: false,
        fixed: true,
      });
      fixed.title = tr("wbTrailFixedHint");
      if (s.fixed) {
        const rubber = button(tr("wbLaserEraser"), Eraser, () => {
          close();
          e.laserEraser = !e.laserEraser;
          toolbar();
        });
        rubber.setAttribute("aria-pressed", String(e.laserEraser));
        rubber.title = e.laserEraser
          ? tr("wbLaserEraserOff")
          : tr("wbLaserEraserHint");
        quick.append(
          divider(),
          rubber,
          button(tr("wbClearTrail"), BrushCleaning, () => {
            close();
            e.clearLaser();
            toolbar();
          }),
        );
      } else if (s.line) {
        quick.append(divider());
        const press = choice(tr("wbTrailOnPress"), MousePointerClick, Boolean(s.onPress), {
          onPress: !s.onPress,
        });
        press.title = `${press.getAttribute("aria-label") ?? ""} · ${
          s.onPress
            ? tr("wbTrailOnPressHint")
            : tr("wbOffHint")
        }`;
      }
    }

    if (type === "focus") {
      choice(tr("wbLaserPointer"), LASER_POINTER_ICON, Boolean(s.laser), { laser: !s.laser });
    }
    if (type === "highlight" || type === "tape") {
      choice(tr("wbStraightStroke"), DiagonalLine, Boolean(s.straight), { straight: !s.straight });
    }
    if (type === "shape" || type === "laser") quick.append(divider());

    styleControls(controls, type, s, patch => {
      Object.assign(s, patch);
      persist();
      toolbar();
    });

    if (type === "tape") {
      const rem = button(tr("wbRemoveTapes"), Trash2, removeTapes);
      rem.classList.add("wb-remove-tapes");
      controls.append(rem);
    }

    if (type === "laser" && s.line && !s.fixed) {
      picker(quick, tr("wbDuration"), Timer, "duration", () =>
        number(
          tr("wbDuration"),
          Number(s.duration ?? 1.5),
          0.3,
          5,
          0.01,
          v => {
            s.duration = v;
            persist();
          },
          true,
          "s",
          v => {
            s.duration = v;
          },
        ),
      );
    }

    if (type === "focus") quick.append(btn("style"));

    for (const child of Array.from(quick.querySelectorAll<HTMLElement>("button"))) hint(child);
    alignQuick();
    transition?.();
    if (entering) revealOptions(quick);
  }

  function moveBar(x: number, y: number): void {
    tools.style.transform = "none";
    tools.style.bottom = "auto";
    place(tools, x, y);
    followBars();
  }

  function clearAll(): void {
    close();
    endWrite?.();
    e.cancel();
    e.select();
    e.commit([]);
  }

  function revealActiveTool(): void {
    if (collapsedTool !== e.tool || e.drag || e.editing || e.contentHidden || e.ids.length || popup || barHidden) return;
    collapsedTool = null;
    toolbar();
  }

  function toolbar(): void {
    surface.style.cursor = e.contentHidden
      ? "default"
      : ({
          pan: e.drag?.tool === "pan" ? "grabbing" : "grab",
          select: "default",
          eraser: "none",
          arrow: creationCursors.arrow,
          text: creationCursors.text,
          note: creationCursors.note,
          shape: creationCursors[e.styles.shape.shape],
          laser: "none",
          focus: "none",
        }[e.tool as string] || "crosshair");

    dismissHint();
    const focused = document.activeElement as HTMLElement | null;
    const owner = focused?.closest<HTMLElement>("#tools,#quick") ?? null;
    const index = owner ? Array.from(owner.querySelectorAll("button")).indexOf(focused as HTMLButtonElement) : -1;

    const grip = button(tr("wbMoveBar"), GripVertical, () => {});
    grip.className = "wb-grip";
    grip.addEventListener("pointerdown", ev => {
      if (ev.button !== 0) return;
      ev.preventDefault();
      ev.stopPropagation();
      close();
      const r = tools.getBoundingClientRect();
      const dx = ev.clientX - r.left;
      const dy = ev.clientY - r.top;
      grip.setPointerCapture(ev.pointerId);
      const onMove = (event: PointerEvent) => moveBar(event.clientX - dx, event.clientY - dy);
      const onDone = () => {
        grip.removeEventListener("pointermove", onMove);
        grip.removeEventListener("lostpointercapture", onDone);
        grip.removeEventListener("pointerup", onDone);
        persist({ bar: [tools.offsetLeft, tools.offsetTop] });
      };
      grip.addEventListener("pointermove", onMove);
      grip.addEventListener("lostpointercapture", onDone);
      grip.addEventListener("pointerup", onDone);
    });

    if (WRITING_TOOLS.includes(e.tool)) lastInk = e.tool;
    const count = Math.max(3, Math.floor((window.innerWidth - 132) / 36));
    const ordered: string[] = [
      "select",
      ...(transparent ? [] : ["pan"]),
      lastInk,
      "eraser",
      "shape",
      "arrow",
      "text",
      "note",
      "elements",
      ...(hooks.onStoreImageBytes ? ["image"] : []),
      "laser",
    ].slice(0, count);
    if (!ordered.includes(e.tool)) {
      ordered[ordered.length === 3 ? 1 : ordered.length - 1] = e.tool;
    }

    const ctrlDigits = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"];
    const controls: HTMLElement[] = [grip];
    ordered.forEach((key, idx) => {
      if (key === lastInk || key === "shape" || key === "text" || key === "laser") {
        controls.push(divider());
      }
      const b = btn(key);
      if (idx < ctrlDigits.length) {
        b.dataset.ctrlKey = ctrlDigits[idx];
      } else if (COMMANDS[key]?.key && /^[A-Z]$/.test(COMMANDS[key].key!)) {
        b.dataset.ctrlKey = COMMANDS[key].key!;
      }
      if (key in e.styles) {
        b.setAttribute("aria-controls", "quick");
        if (key === e.tool) onToolHover(b, revealActiveTool);
        const open = key === e.tool && collapsedTool !== key && !e.ids.length && !e.contentHidden && !e.editing;
        b.setAttribute("aria-expanded", String(open));
        b.title += open
          ? ` · ${tr("wbHideQuickBar")}`
          : ` · ${tr("wbShowQuickBar")}`;
      }
      if (key === lastInk) b.title += ` · ${tr("wbWritingTools")}`;
      controls.push(b);
    });

    const moreBtn = btn("more");
    moreBtn.dataset.ctrlKey = "M";

    const slideTool = selectionMotion(tools, ":scope > button.active");
    const slideInk = selectionMotion(quick, ":scope > button[data-command].active");
    const transition = barMotion(tools);
    tools.replaceChildren(...controls, moreBtn);
    for (const child of Array.from(tools.querySelectorAll<HTMLElement>("button"))) hint(child);
    // In Screen mode, the single unified bar lives in `whiteboard-controls`, so `#tools` stays hidden (1 bar total).
    hideNow(tools, transparent || barHidden);
    if (!transparent && !barHidden && tools.style.transform === "none") place(tools, tools.offsetLeft, tools.offsetTop);
    quickControls();
    transition?.();
    slideTool?.();
    slideInk?.();
    if (owner && !owner.hidden && index >= 0) {
      owner.querySelectorAll<HTMLButtonElement>("button")[index]?.focus({ preventScroll: true });
    }
  }

  function selectionColor(items: BoardObject[]): void {
    const tones = [
      ...new Set(
        items
          .filter(o => o.type !== "image" && o.type !== "emoji")
          .map(o => (o.type === "text" || o.type === "note" ? o.textColor : "color" in o ? o.color : ""))
          .filter((c): c is string => Boolean(c)),
      ),
    ];
    if (!tones.length) return;
    const mixed = tones.length > 1;
    const chip = picker(context, tr("wbRecolor"), Palette, "recolor", () => {
      colors(tr("wbColor"), mixed ? null : tones[0], color => {
        const paperColor = transparent ? "#ffffff" : e.log.state.paper.color;
        e.commit(
          e.objects.map(o => {
            if (!e.ids.includes(o.id) || o.locked || o.type === "image" || o.type === "emoji") return o;
            if (o.type === "text" || o.type === "note") {
              return { ...o, textColor: color, textPaper: textPaper(o, paperColor) };
            }
            return {
              ...o,
              color,
              colorPaper: paperColor,
              ...(o.type === "shape" ? { fill: color } : {}),
            };
          }),
        );
      });
    });
    chip.title = mixed ? `${tr("wbRecolor")} · ${tr("wbMultipleColors")}` : `${tr("wbRecolor")} · ${tones[0]}`;
    chip.replaceChildren(el("i"));
    const sample = tones.slice(0, 4);
    chip.style.setProperty(
      "--pigment",
      mixed
        ? `conic-gradient(${sample
            .map((c, i) => `${c} ${(100 * i) / sample.length}% ${(100 * (i + 1)) / sample.length}%`)
            .join(",")})`
        : tones[0],
    );
  }

  function selectionBar(): void {
    const items = e.selected;
    const o = items[0];
    const selection = JSON.stringify(e.ids);
    const changedSelection = selection !== panelSelection;
    if (changedSelection) resetPanel(context);
    panelSelection = selection;
    if (!items.length || e.drag || e.editing || e.contentHidden || barHidden) {
      hidePanel(context);
      return;
    }
    const entering = context.hidden || changedSelection;
    const transition = entering ? null : barMotion(context);
    showPanel(context);
    context.replaceChildren();
    const single = items.length === 1;
    const locked = items.some(item => item.locked);
    if (!locked) {
      if (single && o) {
        styleControls(context, o.type, o as unknown as Record<string, unknown>, patch => e.patch(patch));
        if (o.type === "text" || o.type === "note" || o.type === "shape") {
          context.append(
            button(o.text ? tr("wbEditText") : tr("wbAddText"), TextCursorInput, () =>
              write(o),
            ),
          );
        }
        if (o.type === "tape") {
          context.append(
            button(
              o.revealed ? tr("wbTapeCover") : tr("wbTapeReveal"),
              o.revealed ? EyeOff : Eye,
              () => {
                close();
                e.patch({ revealed: !o.revealed });
              },
            ),
          );
        }
        if (o.type === "image" || o.type === "emoji") {
          context.append(btn("position"), btn("backward"), btn("front"));
        }
      } else {
        selectionColor(items);
        const grp = groupCommand(items);
        if (grp) context.append(btn(grp));
        context.append(btn("position"), btn("capture"));
      }
      context.append(divider());
    }
    if (single && !locked && o && (o.type === "text" || o.type === "note" || o.type === "shape") && o.text) {
      context.append(
        button(
          o.type === "text" && o.language
            ? tr("wbFitCode")
            : tr("wbFitContent"),
          WandSparkles,
          () => {
            const size = fitText(o);
            if (o.w !== size.w || o.h !== size.h) {
              close();
              e.cancelFit =
                glideFit(
                  context,
                  o,
                  { ...o, ...size },
                  () => e.patch(size),
                  frame => e.previewFit(frame),
                ) ?? null;
            }
          },
        ),
      );
    }
    if (locked) context.append(btn("lock"));
    else context.append(btn("duplicate"), btn("delete"));
    context.append(btn("actions"));
    addPanelGrip(context, tr("wbMovePanel"), close);
    for (const child of Array.from(context.querySelectorAll<HTMLElement>("button:not(.wb-panel-grip)"))) hint(child);

    const box = selectionRect();
    if (box) placeBar(context, box);
    if (entering) revealOptions(context, true);
    transition?.();
  }

  function selectionRect(): RectLike | null {
    const items = e.selected;
    const [o] = items;
    const line = items.length === 1 && o.type === "arrow";
    const b = bounds(line ? [{ ...o, headStart: "none", headEnd: "none" }] : items, e.objects);
    if (!b) return null;
    const sRect = surface.getBoundingClientRect();
    const [x, y] = client([b.x, b.y], e.v);
    return { x: sRect.left + x, y: sRect.top + y, width: b.w * e.v.zoom, height: b.h * e.v.zoom };
  }

  let lastReportedUiKey = "";

  function changed(): void {
    syncPreferences();
    const isFloatingBoard = !transparent && hooks.externalDocChrome && hooks.isExpanded && !hooks.isExpanded();
    const useExternalHistory = !transparent && Boolean(hooks.historySlot);
    // Screen mode merges history/narration/shortcuts into the unified top Screen bar;
    // Board mode places them in the responsive header (`historySlot`).
    hideNow(historyBar, transparent || useExternalHistory || barHidden || Boolean(isFloatingBoard));
    hideNow(zoomBar, transparent || barHidden || Boolean(isFloatingBoard));
    hideNow(docBar, transparent || barHidden || Boolean(hooks.externalDocChrome));

    if (!transparent && !hooks.externalDocChrome) {
      const title = button(e.name, null, () => {
        ask(tr("wbBoardName"), e.name, value => {
          const clean = value.trim().slice(0, 120);
          if (clean) {
            e.name = clean;
            hooks.onRename?.(clean);
            publishDocument();
            changed();
          }
        });
      });
      title.className = "name";
      title.textContent = e.name;
      docBar.replaceChildren(title, btn("export"));
    }

    if (!transparent) {
      const undoBtn = btn("undo");
      undoBtn.dataset.ctrlKey = "Z";
      const redoBtn = btn("redo");
      redoBtn.dataset.ctrlKey = "Y";
      const paperBtn = btn("paper");
      paperBtn.dataset.ctrlKey = "P";
      const keysBtn = btn("keys");
      keysBtn.dataset.ctrlKey = "K";
      const narrateBtn = btn("narrate");
      narrateBtn.dataset.ctrlKey = "N";
      const hideBtn = btn("hide");
      hideBtn.dataset.ctrlKey = "I";
      const targetBar = hooks.historySlot ?? historyBar;
      targetBar.replaceChildren(undoBtn, redoBtn, divider(), paperBtn, keysBtn, narrateBtn, hideBtn);
      for (const child of Array.from(targetBar.querySelectorAll<HTMLElement>("button"))) hint(child);
    }

    const uiState = {
      canUndo: e.log.undoable,
      canRedo: e.log.redoable,
      narrationActive: narration.snapshot().active,
      activeTool: e.tool,
      lastInk,
    };
    const uiKey = `${uiState.canUndo}:${uiState.canRedo}:${uiState.narrationActive}:${uiState.activeTool}:${uiState.lastInk}`;
    if (uiKey !== lastReportedUiKey) {
      lastReportedUiKey = uiKey;
      hooks.onUiStateChanged?.(uiState);
    }

    if (!transparent) {
      zoomBar.replaceChildren(
        button(tr("wbZoomOut"), Minus, () => e.zoom(e.v.zoom / 1.2)),
        button(`${Number((e.v.zoom * 100).toPrecision(4))}%`, null, () => e.zoom(1)),
        button(tr("wbZoomIn"), Plus, () => e.zoom(e.v.zoom * 1.2)),
        divider(),
        btn("fit"),
        btn("origin"),
      );
    }

    toolbar();
    playback.render();
    clearOfBars(narrationBar);
    selectionBar();
  }

  function insertionCenter(w: number, h: number): Point2 {
    const rect = surface.getBoundingClientRect();
    const frame = e.frameRect;
    const pw = w * e.v.zoom;
    const ph = h * e.v.zoom;
    const [left, top] = position(
      { x: rect.left + frame.x, y: rect.top + frame.y, width: frame.w, height: frame.h },
      pw,
      ph,
      obstacles(),
    );
    return world([left - rect.left + pw / 2, top - rect.top + ph / 2], e.v);
  }

  function write(o: ShapeObject | TextObject | NoteObject): void {
    if (o.locked) {
      toast(tr("wbObjectLocked"));
      return;
    }
    close();
    endWrite?.();
    const exists = e.objects.some(item => item.id === o.id);
    hidePanel(context, true);
    hidePanel(menu, true);
    e.editing = o.id;
    e.paint();
    const paperColor = transparent ? "#ffffff" : e.log.state.paper.color;
    endWrite = editTextObject(
      o,
      () => e.v,
      item => {
        e.editing = null;
        endWrite = null;
        const checkpointed = activeDraft !== null;
        activeDraft = null;
        if (item.textColor !== o.textColor) item.textPaper = textPaper(item, paperColor);
        if (!item.text?.trim() && item.type === "text") {
          if (exists) e.remove([item.id]);
          else {
            e.paint();
            if (checkpointed) hooks.onDocumentChanged?.(e.doc);
          }
          return;
        }
        if (exists) {
          e.select([item]);
          e.commit(e.objects.map(old => (old.id === o.id ? { ...item, createdSeq: old.createdSeq } : old)));
        } else {
          e.insert([{ ...item, createdSeq: item.createdSeq || e.allocSeq() }]);
        }
      },
      () => {
        e.editing = null;
        endWrite = null;
        const checkpointed = activeDraft !== null;
        activeDraft = null;
        e.paint();
        if (checkpointed) hooks.onDocumentChanged?.(e.doc);
      },
      // The draft keeps changing in place, so paint a copy.
      draft => e.paint([...e.objects.filter(item => item.id !== draft.id), { ...draft }], true),
      paperColor,
      transparent ? undefined : draft => {
        if (draft.textColor !== o.textColor) draft.textPaper = textPaper(draft, paperColor);
        activeDraft = draft;
        publishDocument();
      },
    );
  }

  function settingsPanel(): void {
    const one = e.selected[0];
    const type: string = one?.type || e.tool;
    const baseStyle = (one || e.styles[type as EditorTool]) as unknown as Record<string, unknown>;
    const s: Record<string, unknown> = { ...baseStyle };
    const update = (patch: Record<string, unknown>) => {
      Object.assign(s, chosenColors(s, patch));
      if (one) {
        e.patch(patch);
      } else {
        Object.assign(e.styles[type as EditorTool] as unknown as Record<string, unknown>, patch);
        persist();
        if (
          Object.keys(patch).some(k =>
            [
              "width",
              "size",
              "radius",
              "color",
              "fill",
              "textColor",
              "straight",
              "partial",
              "shape",
              "path",
              "free",
              "laser",
            ].includes(k),
          )
        ) {
          toolbar();
        }
      }
    };
    const set = (k: string) => (v: unknown) => update({ [k]: v });
    heading(cmdLabel(type));
    if (one?.locked) {
      menu.append(btn("lock", true));
      return;
    }
    if (type === "pan") {
      menu.append(btn("fit", true), btn("origin", true));
      return;
    }
    if (type === "image" || type === "emoji") {
      menu.append(btn("position", true), btn("actions", true));
      return;
    }
    if (type === "focus") {
      number(tr("wbRadius"), Number(s.radius ?? 130), ...sizeRange(type), set("radius"), true);
      number(tr("wbDimming"), Number(s.dim ?? 0.58), 0.1, 0.9, 0.05, set("dim"), true);
      toggle(tr("wbLaserPointer"), Boolean(s.laser), set("laser"));
      return;
    }
    const hasQuickControls = !one && !quick.hidden;
    if (type === "shape" && !hasQuickControls) {
      const chips = el("div", null, "chips");
      for (const spec of SHAPE_SPECS) {
        const b = button(tr(spec.label), spec.icon, () => {
          update({ shape: spec.id });
          for (const other of Array.from(chips.children)) other.classList.toggle("active", b === other);
        });
        if (spec.id === s.shape) b.className = "active";
        chips.append(segment(b, "shape"));
      }
      menu.append(chips);
    }
    const tabs = el("div", null, "shape-tabs");
    if (type === "shape") menu.append(tabs);
    colors(type === "shape" ? tr("wbOutline") : tr("wbColor"), String(s.color || "#222523"), set("color"), presetsFor(type));
    const mm = type === "shape";
    number(
      mm ? tr("wbWidthMm") : tr("wbThickness"),
      mm ? Number(((Number(s.width ?? 1.7) * 25.4) / 96).toFixed(2)) : Number(s.width ?? 2),
      ...sizeRange(type),
      v => update({ width: mm ? (v * 96) / 25.4 : v }),
    );
    if (mm) {
      choose(
        tr("wbStroke"),
        String(s.dash ?? "solid"),
        { solid: strokeLabel("solid"), dash: strokeLabel("dash"), dot: strokeLabel("dot") },
        set("dash"),
      );
      number(tr("wbRadius"), Number(s.radius ?? 9), 0, 90, 1, set("radius"), true);
      const outlinePanel = el("div");
      while (tabs.nextSibling) outlinePanel.append(tabs.nextSibling);
      fillColors(s, update);
      number(
        tr("wbOpacityPercent"),
        Math.round(Number(s.fillOpacity ?? 0.1) * 100),
        0,
        100,
        1,
        v => update({ fillOpacity: v / 100 }),
        true,
      );
      const fillPanel = el("div");
      while (tabs.nextSibling) fillPanel.append(tabs.nextSibling);
      const panels = el("div", null, "shape-panels");
      panels.append(outlinePanel, fillPanel);
      menu.append(panels);
      const switchTo = (panel: HTMLElement) => {
        Array.from(panels.children).forEach((section, i) => {
          (section as HTMLElement).inert = section !== panel;
          tabs.children[i]?.setAttribute("aria-pressed", String(panel === section));
        });
      };
      tabs.append(
        button(tr("wbOutline"), Square, () => switchTo(outlinePanel), true),
        button(tr("wbShapeFill"), PaintBucket, () => switchTo(fillPanel), true),
      );
      for (const b of Array.from(tabs.children)) segment(b as HTMLButtonElement, "shape-style");
      switchTo(outlinePanel);
    }
    if (type === "highlight" || type === "tape") toggle(tr("wbStraightStroke"), Boolean(s.straight), set("straight"));
    if (type === "highlight") number(tr("wbOpacity"), Number(s.opacity ?? 0.38), 0.05, 0.95, 0.05, set("opacity"), true);
    if (type === "tape") menu.append(button(tr("wbRemoveTapes"), Trash2, removeTapes, true));
  }

  const exporter = boardExport({
    e, narration, transparent, onExportPng: hooks.onExportPng, onCaptureSelection: hooks.onCaptureSelection, menu, heading, choose, close, toast,
  });

  function transformSelection(to: Partial<Box>, angle = 0, merge?: string): void {
    const b = bounds(e.selected, e.objects);
    if (!b || e.selected.every(o => o.locked)) return;
    const resized = (to.w ?? b.w) !== b.w || (to.h ?? b.h) !== b.h;
    const updates = transform(e.selected, b, { ...b, ...to }, angle).map(o => (resized && !o.locked ? growText(o) : o));
    const map = new Map(updates.map(o => [o.id, o]));
    e.commit(e.objects.map(o => map.get(o.id) || o), undefined, merge);
  }

  function actionMenu(): void {
    renderContextMenu(
      menu,
      e.selected,
      (id, withLabel) => btn(id, withLabel),
      id => {
        close();
        if (id === "reveal" && e.selected[0]?.type === "tape") {
          e.patch({ revealed: !e.selected[0].revealed });
        }
      },
      Boolean(hooks.onRecognizeInk),
    );
  }

  function openContext([x, y]: Point2): void {
    close();
    const sRect = surface.getBoundingClientRect();
    menuPoint = world([x - sRect.left, y - sRect.top], e.v);
    const point = (anchorButton = new DOMRect(x, y, 0, 0));
    opener = null;
    menu.replaceChildren();
    showPanel(menu);
    menu.style.maxHeight = "";
    popup = "actions";
    menu.dataset.panel = popup;
    actionMenu();
    if (e.ids.length) addPanelGrip(menu, tr("wbMovePanel"));
    revealOptions(menu);
    const width = menu.offsetWidth;
    const left = Math.max(7, x + width + 12 < window.innerWidth ? x + 5 : x - width - 5);
    const spot = openSpot(point, { x: left, width, height: menu.offsetHeight }, window.innerHeight, bars(), { down: true });
    if (spot) menu.style.maxHeight = `${spot.room}px`;
    place(menu, left, spot?.y ?? y + 4);
  }

  function commands(): void {
    const searchIcon = makeIcon(Search);
    const { field: search, input } = iconField({
      type: "search",
      label: tr("wbSearchActions"),
      icon: searchIcon,
    });
    const results = el("div", null, "action-results");
    const groups: [string, readonly string[]][] = [
      [tr("wbGroupEditing"), [...ACTION_SET, "actions"]],
      [tr("tools"), [...basicTools, "ruler", "keyboardCanvas", "style", "more"]],
      [
        tr("wbGroupView"),
        transparent
          ? ["bar", "hide", "narrate", "keys"]
          : ["fit", "origin", "paper", "float", "bar", "hide", "narrate", "keys"],
      ],
      [tr("wbSurfaceBoard"), transparent ? ["undo", "redo", "clear", "finish"] : ["undo", "redo", ...(hooks.onImportLwboardBytes ? ["import"] : []), "export", "clear", "finish"]],
    ];
    const normalize = (s: string) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
    const filter = () => {
      results.replaceChildren();
      const query = normalize(input.value.trim());
      for (const [title, keys] of groups) {
        const matches: HTMLButtonElement[] = [];
        for (const k of keys) {
          if (k === "transcribe" && (!hooks.onRecognizeInk || !hasHandwritingInk(e.selected))) continue;
          if ((k === "group" || k === "ungroup") && groupCommand(e.selected) !== k) continue;
          if (title === groups[0][0] && !e.ids.length && k !== "paste") continue;
          const b = btn(k, true);
          if (normalize(`${b.title} ${title}`).includes(query)) matches.push(b);
        }
        if (matches.length) results.append(el("h3", title), ...matches);
      }
      if (!results.childElementCount) results.append(el("h3", tr("wbNoResults")));
      results.scrollTop = 0;
    };
    input.oninput = filter;
    menu.append(search, results);
    const navigate = (event: KeyboardEvent) => {
      const buttons = Array.from(results.querySelectorAll<HTMLButtonElement>("button:enabled"));
      if (!buttons.length) return;
      if (event.key === "Enter" && event.target === input) {
        // The row may open a question: this press must not answer it.
        event.preventDefault();
        buttons[0]?.click();
      }
      if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
      event.preventDefault();
      const idx = buttons.indexOf(event.target as HTMLButtonElement) + (event.key === "ArrowDown" ? 1 : -1);
      if (idx === -1) input.focus();
      else (buttons[idx] || buttons[idx < 0 ? buttons.length - 1 : 0])?.focus();
    };
    search.onkeydown = results.onkeydown = navigate;
    filter();
    input.focus();
  }

  const playback = narrationControls({
    e, narration, bar: narrationBar, surface, container, hidden: () => barHidden, hint, place, persist, selectionBar, exit: () => run("narrate"),
  });

  const extrasApi: ExtrasApi = {
    gallery: createGallery(transparent ? undefined : hooks.galleryStore),
    toast,
    zoom: () => e.v.zoom,
    selection: () => e.copied(),
    insertGroup: objects => e.paste(objects),
    insertEmoji(glyphs, location) {
      const size = 72 / e.v.zoom;
      const columns = Math.min(glyphs.length, 6);
      const w = columns * size;
      const h = Math.ceil(glyphs.length / columns) * size;
      const [x, y] = location ?? insertionCenter(w, h);
      e.insert(
        glyphs.map((glyph, i) => ({
          id: uid(),
          createdSeq: e.allocSeq(),
          type: "emoji",
          glyph,
          x: x - w / 2 + (i % columns) * size,
          y: y - h / 2 + Math.floor(i / columns) * size,
          w: size,
          h: size,
          angle: 0,
        })),
      );
    },
    insertImage(src, w, h, location, animated = false) {
      const z =
        Math.min(1, 400 / w, 300 / h, (e.frameRect.w - 16) / w, (e.frameRect.h - 16) / h) / e.v.zoom;
      const [x, y] = location ?? insertionCenter(w * z, h * z);
      e.insert([
        {
          type: "image",
          id: uid(),
          createdSeq: e.allocSeq(),
          src,
          animated,
          x: x - (w * z) / 2,
          y: y - (h * z) / 2,
          w: w * z,
          h: h * z,
          angle: 0,
        },
      ]);
    },
    fetchImage: hooks.onFetchImage,
    storeImageBytes: hooks.onStoreImageBytes,
    importLwboardBytes: hooks.onImportLwboardBytes,
    onRulerChanged: () => changed(),
  };

  const unbindDrop = bindDrop(e, extrasApi);

  const clipboard = boardClipboard({ e, extrasApi, close });

  function run(k: string, b?: HTMLElement | DOMRect | null): void {
    const old = popup;
    const location = menuPoint;
    // The question of Clear points at its row, so the menu waits for the answer.
    if (k !== "clear" || !(b instanceof HTMLElement && menu.contains(b))) close();
    if (old === k && ["style", "more", "paper", "actions", "keys"].includes(k)) return;
    const selected = e.selected;
    const o = selected[0];

    if (k === "ruler" || k === "image" || k === "elements" || k === "create") {
      runExtra(k, extrasApi);
      return;
    }

    if (k in e.styles) {
      if (transparent && k === "pan") return;
      if (k === e.tool && !e.contentHidden && !selected.length) {
        if (transparent || (b instanceof HTMLElement && tools.contains(b))) {
          collapsedTool = quick.hidden ? null : (k as EditorTool);
          toolbar();
        }
      } else {
        collapsedTool = null;
        e.use(k as EditorTool);
        persist({ tool: k as EditorTool });
      }
      return;
    }

    if (!o && ([...ACTION_SET, "actions"] as string[]).includes(k) && k !== "paste") {
      toast(tr("wbSelectObject"));
      return;
    }

    switch (k) {
      case "more": {
        const moreAnchor =
          transparent && (!b || (b instanceof HTMLElement && b.id === "tools"))
            ? (hooks.screenTopAnchor?.("more") ?? new DOMRect(Math.round(window.innerWidth / 2), 52, 34, 46))
            : b;
        show(k, moreAnchor, () => {
          heading(tr("tools"));
          const strip = el("div", null, "chips");
          // The Screen bar is another window, with these tools and actions on it.
          const onScreenBar = ["select", lastInk, "eraser", "shape", "arrow", "text", "note", "laser", "hide", "undo", "redo"];
          for (const key of availableTools) {
            if (transparent ? !onScreenBar.includes(key) : key === "focus" ||
              (!tools.querySelector(`[data-command=${key}]`) &&
                (quick.hidden || !quick.querySelector(`[data-command=${key}]`)))
            ) {
              strip.append(btn(key));
            }
          }
          menu.append(strip, el("hr"));
          const moreIds = transparent
            ? ["paste", "bar"]
            : ["float", "paste", "hide", "bar", "origin", "narrate", "clear", "finish"];
          for (const id of moreIds) menu.append(btn(id, true));
        });
        break;
      }
      case "style":
        if (selected.length > 1) {
          if (old !== "recolor") context.querySelector<HTMLElement>("[data-picker=recolor]")?.click();
          return;
        }
        if (!o && collapsedTool === e.tool) {
          collapsedTool = null;
          toolbar();
        }
        if (!o?.locked && (o?.type === "note" || o?.type === "text" || (!o && (e.tool === "note" || e.tool === "text" || e.tool === "laser")))) {
          const strip = o ? context : quick;
          const target =
            strip.querySelector<HTMLElement>("[data-picker=font], [data-picker=duration]") ||
            strip.querySelector<HTMLElement>("[data-picker=swatches], [data-picker=measure]");
          if (target && old !== target.dataset.picker) target.click();
          return;
        }
        if ((o?.type || e.tool) === "arrow" && selected.length <= 1 && !o?.locked) {
          if (old !== "measure") (o ? context : quick).querySelector<HTMLElement>("[data-picker=measure]")?.click();
          return;
        }
        if (!o && e.tool === "eraser") {
          if (old === "diameter") return;
          quick.querySelector<HTMLElement>(".eraser-size[aria-pressed=true]")?.click();
          return;
        }
        if (!o && e.tool === "select") {
          quick.querySelector<HTMLElement>("[aria-pressed=true]")?.focus();
          return;
        }
        show(k, b, settingsPanel);
        break;
      case "keys": {
        const keyAnchor =
          transparent && (!b || (b instanceof HTMLElement && b.id === "tools"))
            ? (hooks.screenTopAnchor?.("keys") ?? new DOMRect(Math.round(window.innerWidth / 2) - 18, 52, 36, 46))
            : b;
        show(k, keyAnchor, commands);
        break;
      }
      case "float":
        hooks.onToggleExpand?.();
        break;
      case "paper":
        if (transparent) return;
        show(k, b, function paperPanel() {
          heading(tr("wbPaper"));
          const paperState = e.log.state.paper;
          const patterns = el("div", null, "paper-choices");
          const shades = el("div", null, "paper-choices");
          const setPaper = (patch: Partial<{ color: string; pattern: PaperPattern }>) => {
            e.defaultPaper = { ...e.log.state.paper, ...patch };
            e.commit(e.objects, e.defaultPaper);
            persist({ paper: e.defaultPaper });
          };
          const addChoice = (
            rowEl: HTMLElement,
            label: string,
            iconDef: LucideNode | null,
            patch: Partial<{ color: string; pattern: PaperPattern }>,
            active: boolean,
          ) => {
            const btnEl = button(
              label,
              iconDef,
              () => {
                setPaper(patch);
                show("paper", null, paperPanel);
              },
              true,
            );
            btnEl.setAttribute("aria-pressed", String(active));
            if (patch.color) {
              const dot = el("i");
              dot.style.background = patch.color === "#f9f8ed" ? "#ffe287" : patch.color;
              btnEl.prepend(dot);
            }
            rowEl.append(segment(btnEl, patch.color ? "paper-color" : "paper-pattern"));
          };
          const patternSpecs: [PaperPattern, string, LucideNode][] = [
            ["plain", tr("wbPaperPlain"), Square],
            ["dots", tr("wbPaperDots"), Grid2X2],
            ["grid", tr("wbPaperGrid"), Grid3X3],
          ];
          for (const [id, label, iconDef] of patternSpecs) {
            addChoice(patterns, label, iconDef, { pattern: id }, paperState.pattern === id);
          }
          const shadeSpecs: [string, string][] = [
            [PAPER_COLORS[0], tr("wbPaperWhite")],
            [PAPER_COLORS[1], tr("wbPaperCream")],
            [PAPER_COLORS[2], tr("wbPaperDark")],
          ];
          for (const [color, label] of shadeSpecs) {
            addChoice(shades, label, null, { color }, paperState.color === color);
          }
          menu.append(patterns, shades);
          colors(
            tr("wbCustom"),
            paperState.color,
            color => {
              setPaper({ color });
              Array.from(shades.children).forEach((btnEl, i) => {
                btnEl.setAttribute("aria-pressed", String(PAPER_COLORS[i] === color));
              });
            },
            [],
            shades,
          );
          menu.append(
            button(
              tr("wbReset"),
              RefreshCcw,
              () => {
                setPaper({ pattern: "dots", color: "#f9f8ed" });
                close();
              },
              true,
            ),
          );
        });
        break;
      case "hide":
        if (hooks.onToggleContentHidden) {
          hooks.onToggleContentHidden();
        } else {
          e.contentHidden = !e.contentHidden;
          e.select();
          e.paint();
        }
        break;
      case "bar":
        if (hooks.onToggleToolbarHidden) {
          hooks.onToggleToolbarHidden();
        } else {
          barHidden = !barHidden;
          changed();
        }
        break;
      case "narrate": {
        const st = narration.snapshot();
        if (st.active) {
          playback.stop();
          narration.exit();
          e.paint();
        } else {
          if (!e.objects.length) {
            toast(tr("wbNarrationEmpty"));
            return;
          }
          collapseQuick();
          playback.start();
        }
        changed();
        break;
      }
      case "clear":
        if (hooks.onClear) hooks.onClear();
        else if (e.objects.length) {
          clearAsk = confirmCard({
            question: tr("wbClearBoardAsk"),
            yes: tr("wbClear"),
            noAttributes: { "aria-label": tr("cancel"), title: tr("cancel") },
            onYes: () => {
              clearAll();
            },
          });
          clearAsk.root.addEventListener("keydown", ev => ev.stopPropagation());
          clearAsk.open(b instanceof HTMLElement ? b : tools);
        }
        break;
      case "finish":
        hooks.onFinish?.();
        break;
      case "undo":
      case "redo":
        e.undo(k === "redo");
        break;
      case "fit":
        if (!transparent) e.fit();
        break;
      case "origin":
        if (!transparent) {
          e.setViewport({ zoom: 1, x: 0, y: 0 });
        }
        break;
      case "keyboardCanvas":
        toggleKeyboardMode();
        break;
      case "import": {
        const load = hooks.onImportLwboardBytes;
        if (!load || transparent) break;
        const picker = el("input");
        picker.type = "file";
        picker.accept = ".lwboard";
        picker.onchange = async () => {
          const file = picker.files?.[0];
          if (!file) return;
          try {
            await load(await readBoardFile(file));
          } catch {
            toast(tr("wbImportInvalid"));
          }
        };
        picker.click();
        break;
      }
      case "export":
        if (transparent) hooks.onScreenCapture?.();
        else show(k, b, exporter.panel);
        break;
      case "capture":
        void exporter.capture("selection");
        break;
      case "actions":
        show(k, b, actionMenu);
        break;
      case "copy":
      case "cut":
        clipboard.copy(k === "cut");
        break;
      case "paste":
        void clipboard.paste(null, location);
        break;
      case "group":
      case "ungroup":
        e.group(k);
        break;
      case "duplicate":
        e.paste(e.copied(), 22 / e.v.zoom);
        break;
      case "lock":
        e.patch({ locked: !selected.some(item => item.locked) }, true);
        break;
      case "delete":
        e.remove();
        break;
      case "label":
        if (o && (o.type === "shape" || o.type === "text" || o.type === "note")) write(o);
        else toast(tr("wbSelectTextOrShape"));
        break;
      case "apply": {
        const keys = [
          "width",
          "color",
          "opacity",
          "fill",
          "filled",
          "fillOpacity",
          "dash",
          "radius",
          "font",
          "size",
          "textColor",
          "bold",
          "italic",
          "underline",
          "strike",
          "align",
          "lineHeight",
          "list",
        ];
        const source = clipboard.copied()[0];
        if (source?.type === "text" && selected.every(item => item.type === "text")) {
          keys.push("borderWidth", "borderColor", "borderDash");
        }
        if (!source) break;
        const patch: Record<string, unknown> = Object.fromEntries(Object.entries(source).filter(([key]) => keys.includes(key)));
        // Only shapes say "no fill" with a separate switch.
        if (source.type === "shape" && !source.filled) patch.fill = "none";
        const { fill, filled: _, ...rest } = patch;
        e.patch(o => {
          if (fill === undefined) return rest;
          if (o.type === "shape") return fill === "none" ? { ...rest, filled: false } : { ...rest, fill, filled: true };
          return o.type === "note" && fill === "none" ? rest : { ...rest, fill };
        });
        break;
      }
      case "backward": {
        const next = e.objects.slice();
        const movable = new Set(selected.filter(item => !item.locked));
        for (let i = 1; i < next.length; i++) {
          if (movable.has(next[i]) && !movable.has(next[i - 1])) {
            [next[i - 1], next[i]] = [next[i], next[i - 1]];
          }
        }
        if (next.some((item, i) => item !== e.objects[i])) e.commit(next);
        break;
      }
      case "front":
      case "back": {
        const move = e.objects.filter(item => e.ids.includes(item.id) && !item.locked);
        const rest = e.objects.filter(item => !move.includes(item));
        e.commit(k === "front" ? [...rest, ...move] : [...move, ...rest]);
        break;
      }
      case "position":
        show(k, b, () => {
          heading(tr("wbTransform"));
          const start = bounds(selected, e.objects);
          if (!start) return;
          const to: Box = { ...start };
          let angle = 0;
          const fields: [keyof Box, string][] = [
            ["x", "X"],
            ["y", "Y"],
            ["w", tr("wbWidth")],
            ["h", tr("wbHeight")],
          ];
          for (const [key, label] of fields) {
            number(
              label,
              Number(start[key].toFixed(2)),
              key === "w" || key === "h" ? 0.01 : -1e9,
              1e9,
              0.01,
              v => {
                to[key] = v;
              },
            );
          }
          number(tr("wbRotateDegrees"), 0, -360, 360, 1, v => {
            angle = v;
          });
          menu.append(
            button(
              tr("wbApply"),
              Check,
              () => {
                close();
                transformSelection(to, angle);
              },
              true,
            ),
          );
        });
        break;
      case "transcribe":
        if (hooks.onRecognizeInk) void transcribe(e, selected, hooks.onRecognizeInk);
        break;
      case "convert": {
        let count = 0;
        const objects: BoardObject[] = e.objects.map(item => {
          if (item.locked || !selected.includes(item)) return item;
          if (item.type === "note") {
            count++;
            return { ...item, type: "text", fill: "none" } as TextObject;
          }
          if (item.type === "shape" && item.rawPoints?.length) {
            count++;
            return {
              type: "pen",
              id: item.id,
              createdSeq: item.createdSeq,
              ...e.styles.pen,
              points: item.rawPoints,
              color: item.color,
            };
          }
          if (item.type !== "pen" && item.type !== "pencil") return item;
          const recognized = recognize(item.points);
          if (!recognized) return item;
          count++;
          return e.freeShape(item, recognized);
        });
        if (count) e.commit(objects);
        else toast(tr("wbNoShape"));
        break;
      }
    }
  }

  const onStripKeydown = (ev: KeyboardEvent) => {
    if (!ev.key.startsWith("Arrow")) return;
    ev.preventDefault();
    const strip = ev.currentTarget as HTMLElement;
    const target = ev.target as HTMLElement;
    const dir = ev.key === "ArrowLeft" || ev.key === "ArrowUp" ? -1 : 1;
    if (target.classList.contains("wb-grip") && ev.shiftKey) {
      const r = tools.getBoundingClientRect();
      const dx = ev.key === "ArrowLeft" || ev.key === "ArrowRight" ? dir * 12 : 0;
      moveBar(r.left + dx, r.top + (dx ? 0 : dir * 12));
      persist({ bar: [tools.offsetLeft, tools.offsetTop] });
      return;
    }
    const buttons = Array.from(strip.querySelectorAll<HTMLButtonElement>("button:not(:disabled)"));
    if (!buttons.length) return;
    const idx = buttons.indexOf(target as HTMLButtonElement);
    buttons[(idx + dir + buttons.length) % buttons.length]?.focus();
  };
  tools.addEventListener("keydown", onStripKeydown);
  quick.addEventListener("keydown", onStripKeydown);
  narrationBar.addEventListener("keydown", onStripKeydown);

  const onOutsidePointer = (ev: PointerEvent) => {
    const target = ev.target as HTMLElement | null;
    if (!target || menu.contains(target) || target.closest(".wb-glass, .confirm-card")) return;
    if (!menu.hidden) close();
  };
  const onResize = () => {
    if (!narrationBar.hidden && narrationBar.style.top) place(narrationBar, narrationBar.offsetLeft, narrationBar.offsetTop);
    if (tools.style.transform === "none") moveBar(tools.offsetLeft, tools.offsetTop);
    else followBars();
  };

  let ctrlHintsVisible = false;
  function setCtrlHints(active: boolean, notify = false): void {
    if (ctrlHintsVisible === active) return;
    ctrlHintsVisible = active;
    document.body.dataset.ctrlHints = active ? "true" : "false";
    if (notify) hooks.onCtrlHintsChanged?.(active);
  }

  const onCtrlKeyDown = (ev: KeyboardEvent) => {
    if (e.editing || document.querySelector("dialog[open]")) return;
    const targetEl = ev.target as HTMLElement | null;
    if (targetEl?.closest("input,textarea,select,[contenteditable=true]")) return;

    if (ev.key === "Control" && !ev.metaKey && !ev.altKey) {
      setCtrlHints(true, true);
      return;
    }
    if (ev.ctrlKey && !ev.metaKey && !ev.altKey) {
      setCtrlHints(true, true);
      if (ev.repeat) return;
      const key = ev.key.toUpperCase();
      const candidates = Array.from(
        document.querySelectorAll<HTMLButtonElement>("button[data-ctrl-key]:not(:disabled)"),
      ).filter(btnEl => {
        if (btnEl.dataset.ctrlKey?.toUpperCase() !== key) return false;
        const rect = btnEl.getBoundingClientRect();
        return rect.width > 0 && rect.height > 0;
      });
      if (candidates.length) {
        ev.preventDefault();
        ev.stopPropagation();
        candidates[0].click();
      }
    }
  };
  const onCtrlKeyUp = (ev: KeyboardEvent) => {
    if (ev.key === "Control") setCtrlHints(false, true);
  };
  const onCtrlBlur = () => setCtrlHints(false, true);

  document.addEventListener("keydown", onCtrlKeyDown, true);
  document.addEventListener("keyup", onCtrlKeyUp, true);
  window.addEventListener("blur", onCtrlBlur);

  document.addEventListener("pointerdown", onOutsidePointer);
  window.addEventListener("resize", onResize);
  window.addEventListener("storage", onControlStorage);

  let toggleKeyboardMode: () => void;
  const unbindInput = bindInput(e, {
    registerKeyboardMode: toggle => { toggleKeyboardMode = toggle; },
    spotlight,
    menu,
    collapseQuick,
    persist: () => persist(),
    run,
    shortcut,
    toast,
    close,
    write,
    snapRuler,
    transformSelection,
    openContext,
    onEscape: () => {
      if (narration.snapshot().active) { run("narrate"); return true; }
      if (!hooks.onEscape) return false;
      e.select();
      hooks.onEscape();
      return true;
    },
  });

  e.paint();
  if (Array.isArray(config.bar) && config.bar.length === 2 && config.bar.every(Number.isFinite)) {
    moveBar(config.bar[0], config.bar[1]);
  }

  return {
    editor: e,
    setLocalOffset(x: number, y: number) {
      e.setLocalOffset(x, y);
    },
    setHidden(hidden: boolean) {
      if (e.contentHidden === hidden) return;
      if (hidden) {
        endWrite?.();
        close();
      }
      e.contentHidden = hidden;
      e.paint();
    },
    setToolbarHidden(hidden: boolean) {
      if (barHidden === hidden) return;
      barHidden = hidden;
      changed();
    },
    setCtrlHints(active: boolean) {
      setCtrlHints(active, false);
    },
    revealActiveTool,
    runCommand(id: string) {
      if (transparent && (id === "keys" || id === "more")) {
        const topAnchor =
          hooks.screenTopAnchor?.(id) ?? new DOMRect(Math.round(window.innerWidth / 2) - 18, 52, 36, 46);
        run(id, topAnchor);
        return;
      }
      const anchor =
        document.querySelector<HTMLElement>(`[data-command="${id}"]`) ||
        document.getElementById("tools");
      run(id, anchor);
    },
    finishWriting() { endWrite?.(); },
    clear() { if (e.objects.length) clearAll(); },
    loadDocument(doc: Partial<BoardDocument>) {
      clearAsk?.close();
      playback.stop();
      narration.exit();
      e.reset(doc);
      e.paint();
    },
    renderMarksPng: exporter.marksPng,
    renderPreviewPng: exporter.previewPng,
    triggerExportPng(anchor) {
      run("export", anchor);
    },
    followBars,
    syncControls() {
      lastReportedUiKey = "";
      changed();
    },
    destroy() {
      clearAsk?.close();
      dismissHint();
      playback.destroy();
      endWrite?.();
      cleanupExtras();
      unbindDrop();
      e.flushViewport();
      unbindInput();
      tools.removeEventListener("keydown", onStripKeydown);
      quick.removeEventListener("keydown", onStripKeydown);
      narrationBar.removeEventListener("keydown", onStripKeydown);
      document.removeEventListener("keydown", onCtrlKeyDown, true);
      document.removeEventListener("keyup", onCtrlKeyUp, true);
      window.removeEventListener("blur", onCtrlBlur);
      clipboard.destroy();
      document.removeEventListener("pointerdown", onOutsidePointer);
      window.removeEventListener("resize", onResize);
      window.removeEventListener("storage", onControlStorage);
    },
  };
}
