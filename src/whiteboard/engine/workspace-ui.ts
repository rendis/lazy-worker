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
  AlignLeft,
  ArrowUpRight,
  Blend,
  BoxSelect,
  BringToFront,
  BrushCleaning,
  Camera,
  CaseSensitive,
  Check,
  Circle,
  Clapperboard,
  ClipboardPaste,
  Copy,
  CopyPlus,
  CornerDownRight,
  Diamond,
  Download,
  DraftingCompass,
  Ellipsis,
  Eraser,
  Eye,
  EyeOff,
  Focus,
  FolderOpen,
  Gauge,
  Grid2X2,
  Grid3X3,
  GripVertical,
  Group,
  Hand,
  Highlighter,
  History,
  Image as Picture,
  Keyboard,
  Lasso,
  Layers2,
  Lock,
  LockOpen,
  Maximize2,
  Minus,
  MousePointer2,
  MousePointerClick,
  Move,
  PaintBucket,
  PaintRoller,
  Palette,
  PanelTopClose,
  Pause,
  PenTool,
  Pencil,
  PencilLine,
  Pin,
  Play,
  Plus,
  RectangleHorizontal,
  Redo2,
  RefreshCcw,
  Repeat,
  Ruler,
  Scan,
  Scissors,
  Search,
  SendToBack,
  Shapes,
  SkipBack,
  SkipForward,
  Slash as DiagonalLine,
  SlidersHorizontal,
  Spline,
  Square,
  Star,
  Sticker,
  StickyNote,
  Sun,
  TextCursorInput,
  Timer,
  Trash2,
  Triangle,
  Type,
  Undo2,
  Ungroup,
  WandSparkles,
  X,
  createElement,
} from "lucide";
import { hideNow } from "../../ui/motion";
import { iconField } from "../../ui/ui";
import { barMotion, glideFit, hidePanel, onToolHover, panelMotion, revealOptions, segment, selectionMotion, showPanel } from "./bar-motion";
import { recognize } from "./brush";
import { hasHandwritingInk, renderContextMenu } from "./context-menu";
import { opposite, textPaper } from "./contrast";
import { creationCursors } from "./cursors";
import { client, rasterPngBytes, svg, world } from "./drawing";
import { Editor, uid } from "./editor";
import { emojis } from "./emoji";
import {
  bindDrop,
  cleanupExtras,
  createGallery,
  type GalleryStore,
  decodeImage,
  pastedFiles,
  pastedImage,
  readClipboard,
  runExtra,
  snapRuler,
  type ExtrasApi,
} from "./extras";
import { recognizeHandwriting, type RecognizeInk } from "./handwriting";
import { bindInput } from "./input";
import { boardImportMessage, readBoardFile } from "./media";
import { narrationAreas } from "./narration-areas";
import { NarrationSession } from "./narration";
import { addPanelGrip, obstacles, placeBar, position, resetPanel } from "./placement";
import { sizeRange } from "./tool-size";
import { mergeControlChanges, PREFS_STORAGE_KEY, readPreferences, restoreControls, savePreferences, type SavedControlPreferences } from "./preferences";
import { bounds, groupCommand, transform } from "./selection";
import type {
  ArrowPathKind,
  ArrowTipKind,
  BoardDocument,
  BoardObject,
  Box,
  EditorTool,
  NoteObject,
  PaperPattern,
  Point2,
  ShapeKind,
  ShapeObject,
  StrokeDash,
  TextObject,
} from "./types";
import { editTextObject, fitText, formatBar } from "./writing";

type LucideNode = Parameters<typeof createElement>[0];

const t = (en: string, es: string): string => (document.documentElement.lang?.startsWith("es") ? es : en);

const LASER_POINTER_ICON: LucideNode = [
  ["path", { d: "M3 17 11 9l4 4-8 8a1.5 1.5 0 0 1-2 0l-2-2a1.5 1.5 0 0 1 0-2ZM9 11l4 4" }],
  ["path", { d: "M13 11l6-6", stroke: "#ff4958", "stroke-width": "2.2" }],
  ["circle", { cx: "20", cy: "4", r: "2.6", fill: "#ff4958", stroke: "none" }],
  ["path", { d: "M13 3h2M21 9v2", stroke: "#ff4958" }],
];

const THICKNESS_ICON: LucideNode = [
  ["path", { d: "M3 5H21", "stroke-width": "1" }],
  ["path", { d: "M3 11H21", "stroke-width": "2.5" }],
  ["path", { d: "M3 18H21", "stroke-width": "4.5" }],
];

const RADIUS_ICON: LucideNode = [
  ["path", { d: "M3 5h7a9 9 0 0 1 9 9v7" }],
  ["path", { d: "M13 5h6v6", "stroke-dasharray": "1 3" }],
];

function tipIcon(start: ArrowTipKind, end: ArrowTipKind): LucideNode {
  const icon: [string, Record<string, string>][] = [["path", { d: "M2 12H22" }]];
  const ends: [ArrowTipKind, string][] = [
    [start, "translate(24 0) scale(-1 1)"],
    [end, ""],
  ];
  for (const [kind, tf] of ends) {
    if (kind === "open") icon.push(["path", { d: "M16 6l6 6-6 6", transform: tf }]);
    if (kind === "filled") icon.push(["path", { d: "M15 7l7 5-7 5Z", fill: "currentColor", transform: tf }]);
    if (kind === "dot") icon.push(["circle", { cx: "19", cy: "12", r: "3", fill: "currentColor", transform: tf }]);
  }
  return icon;
}

const strokeIcon = (dash: StrokeDash): LucideNode => [
  ["path", { d: "M2 12H22", "stroke-dasharray": { solid: "none", dash: "5 3", dot: "0.1 4.9" }[dash] }],
];

function widthSample(w: number): SVGElement {
  return svg(
    "svg",
    { viewBox: "0 0 22 18" },
    svg("path", {
      d: "M3 9H19",
      stroke: "currentColor",
      "stroke-linecap": "round",
      "stroke-width": Math.min(12, w),
    }),
  );
}

type CommandSpec = { en: string; es: string; icon: LucideNode; key?: string };

const COMMANDS: Record<string, CommandSpec> = {
  select: { en: "Select · Lasso", es: "Seleccionar · Lazo", icon: MousePointer2, key: "V" },
  pan: { en: "Hand", es: "Desplazar", icon: Hand, key: "M" },
  pen: { en: "Pen", es: "Pluma", icon: PenTool, key: "P" },
  pencil: { en: "Pencil", es: "Lápiz", icon: Pencil, key: "D" },
  highlight: { en: "Highlighter", es: "Resaltador", icon: Highlighter, key: "H" },
  tape: { en: "Tape", es: "Cinta", icon: PaintRoller, key: "K" },
  shape: { en: "Shapes", es: "Figuras", icon: Shapes, key: "G" },
  arrow: { en: "Arrow", es: "Flecha", icon: ArrowUpRight, key: "A" },
  text: { en: "Text", es: "Texto", icon: Type, key: "T" },
  note: { en: "Note", es: "Nota", icon: StickyNote, key: "N" },
  image: { en: "Image", es: "Imagen", icon: Picture },
  elements: { en: "Elements", es: "Elementos", icon: Sticker },
  eraser: { en: "Eraser", es: "Borrador", icon: Eraser, key: "E" },
  laser: { en: "Laser", es: "Láser", icon: LASER_POINTER_ICON, key: "L" },
  focus: { en: "Focus", es: "Foco", icon: Sun, key: "F" },
  ruler: { en: "Ruler", es: "Regla", icon: Ruler, key: "R" },
  float: { en: "Floating window", es: "Pizarra flotante", icon: Maximize2, key: "⇧ ↵" },
  import: { en: "Import .lwboard", es: "Importar .lwboard", icon: FolderOpen, key: "⌘ O" },
  keyboardCanvas: { en: "Keyboard drawing", es: "Dibujar con teclado", icon: Keyboard, key: "F6" },
  export: { en: "Export PNG", es: "Exportar PNG", icon: Download, key: "⌘ E" },
  undo: { en: "Undo", es: "Deshacer", icon: Undo2, key: "⌘ Z" },
  redo: { en: "Redo", es: "Rehacer", icon: Redo2, key: "⌘ ⇧ Z" },
  paper: { en: "Paper", es: "Fondo", icon: Grid2X2 },
  more: { en: "More tools", es: "Más herramientas", icon: Ellipsis },
  style: { en: "Style", es: "Estilo", icon: SlidersHorizontal, key: "C" },
  hide: { en: "Hide content", es: "Ocultar contenido", icon: EyeOff, key: "I" },
  bar: { en: "Show or hide bar", es: "Mostrar u ocultar barra", icon: PanelTopClose, key: "⇧ B" },
  keys: { en: "Actions & shortcuts", es: "Acciones y atajos", icon: Keyboard, key: "?" },
  clear: { en: "Clear board", es: "Vaciar pizarra", icon: Trash2 },
  fit: { en: "Fit to content", es: "Ajustar al contenido", icon: Scan, key: "0" },
  origin: { en: "Back to origin", es: "Volver al origen", icon: Focus },
  copy: { en: "Copy", es: "Copiar", icon: Copy, key: "⌘ C" },
  paste: { en: "Paste", es: "Pegar", icon: ClipboardPaste, key: "⌘ V" },
  cut: { en: "Cut", es: "Cortar", icon: Scissors, key: "⌘ X" },
  group: { en: "Group", es: "Agrupar", icon: Group, key: "⌘ G" },
  ungroup: { en: "Ungroup", es: "Desagrupar", icon: Ungroup, key: "⇧ ⌘ G" },
  duplicate: { en: "Duplicate", es: "Duplicar", icon: CopyPlus, key: "⌘ D" },
  delete: { en: "Delete", es: "Eliminar", icon: Trash2, key: "⌫" },
  lock: { en: "Lock", es: "Bloquear", icon: Lock },
  front: { en: "Bring to front", es: "Traer al frente", icon: BringToFront },
  backward: { en: "Send backward", es: "Retroceder un nivel", icon: Layers2 },
  back: { en: "Send to back", es: "Enviar al fondo", icon: SendToBack },
  create: { en: "Save as element", es: "Crear elemento", icon: Sticker },
  capture: { en: "Capture selection", es: "Capturar selección", icon: Camera },
  transcribe: { en: "Convert to text", es: "Convertir en texto", icon: Type },
  convert: { en: "Convert", es: "Convertir", icon: RefreshCcw },
  label: { en: "Edit text", es: "Editar texto", icon: TextCursorInput },
  position: { en: "Position, size & rotation", es: "Posición, tamaño y giro", icon: Move },
  apply: { en: "Paste style", es: "Pegar estilo", icon: PaintBucket },
  actions: { en: "Object actions", es: "Operaciones del objeto", icon: Ellipsis },
  narrate: { en: "Narration", es: "Narración", icon: Clapperboard },
  finish: { en: "Done", es: "Listo", icon: X, key: "⌘ W" },
};

const PALETTE = ["#222523", "#d52e36", "#ffdf35", "#11816c", "#1674ce", "#ffffff"] as const;
const PAPER_COLORS = ["#ffffff", "#f9f8ed", "#3b3b3b"] as const;
const NOTE_COLORS = ["#ffc2df", "#ffd09c", "#ffea83", "#b3ebc2", "#a7d9ff", "#dcc5ff"] as const;
const LASER_PALETTE = ["#ff313c", "#0dbe80", "#1674ce", "#ffdf35"] as const;
const WRITING_TOOLS: readonly EditorTool[] = ["pen", "pencil", "highlight", "tape"];
const PIN_LIMIT = 4;

const QUICK_COLORS: Record<string, readonly string[]> = {
  pen: ["#d52e36", "#242928", "#1674ce", "#11816c"],
  pencil: ["#41413e", "#889296", "#99664c", "#365797"],
  highlight: ["#fff100", "#89efbb", "#ffa5c6", "#88cdff"],
  tape: ["#fa5967", "#ffbb48", "#55b5bb", "#a88be9"],
  shape: ["#222523", "#d52e36", "#1674ce", "#11816c"],
  arrow: ["#222523", "#d52e36", "#1674ce", "#11816c"],
  laser: LASER_PALETTE,
  note: ["#ffea83", "#b3ebc2", "#ffc2df", "#a7d9ff"],
  text: ["#272923", "#d52e36", "#1674ce", "#11816c"],
};

const SIZE_PRESETS: Record<string, readonly number[]> = {
  pen: [1, 2.4, 5],
  pencil: [1, 2, 4],
  highlight: [9, 17, 30],
  tape: [14, 26, 38],
  shape: [1, 1.7, 4],
  arrow: [1, 1.7, 4],
  focus: [80, 130, 240],
};

const SHAPE_SPECS: { id: ShapeKind; en: string; es: string; icon: LucideNode }[] = [
  { id: "rect", en: "Rectangle", es: "Rectángulo", icon: Square },
  { id: "round", en: "Rounded", es: "Redondeado", icon: RectangleHorizontal },
  { id: "ellipse", en: "Ellipse", es: "Elipse", icon: Circle },
  { id: "diamond", en: "Diamond", es: "Rombo", icon: Diamond },
  { id: "triangle", en: "Triangle", es: "Triángulo", icon: Triangle },
  { id: "star", en: "Star", es: "Estrella", icon: Star },
];

const ACTION_SET = [
  "copy",
  "cut",
  "duplicate",
  "group",
  "ungroup",
  "paste",
  "delete",
  "front",
  "back",
  "backward",
  "position",
  "lock",
  "capture",
  "create",
  "apply",
  "convert",
  "transcribe",
  "label",
] as const;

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
  loadDocument(doc: Partial<BoardDocument>): void;
  renderMarksPng(box: Box, scale?: number): Promise<Uint8Array>;
  renderPreviewPng(): Promise<Uint8Array | null>;
  triggerExportPng(anchor: HTMLElement): void;
  syncControls(): void;
  destroy(): void;
};

function presetsFor(type: string): readonly string[] {
  if (type === "laser") return LASER_PALETTE;
  if (type === "note") return NOTE_COLORS;
  if (type === "pencil" || type === "highlight" || type === "tape") return QUICK_COLORS[type];
  return PALETTE;
}

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  body?: Node | string | null,
  cls?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (body != null) node.append(body);
  return node;
}

const clamp = (v: number, lo: number, hi: number): number => Math.max(lo, Math.min(hi, v));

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
    transparent ? t("Screen annotation", "Anotación sobre pantalla") : t("Infinite board", "Pizarra infinita"),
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
  tools.setAttribute("aria-label", t("Tools", "Herramientas"));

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
  narrationBar.setAttribute("aria-label", t("Narration", "Narración"));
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
  let clip: BoardObject[] = [];
  let clipLabel = "";
  let popup = "";
  let anchorButton: DOMRect | null = null;
  let menuPoint: Point2 | null = null;
  let barHidden = hooks.showToolbar === false;
  let collapsedTool: EditorTool | null = null;
  let panelSelection = "";
  let toastTimer = 0;
  let narrationTimer = 0;
  let cancelPicker: (() => void) | null = null;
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
  let narratedSelection: string[] = [];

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

  const cmdLabel = (k: string): string => {
    const spec = COMMANDS[k];
    return spec ? t(spec.en, spec.es) : k;
  };

  const tipLabel = (kind: ArrowTipKind): string =>
    ({
      none: t("None", "Ninguna"),
      open: t("Open", "Abierta"),
      filled: t("Filled", "Rellena"),
      dot: t("Dot", "Punto"),
    })[kind];

  const strokeLabel = (dash: StrokeDash): string =>
    ({
      solid: t("Solid", "Continuo"),
      dash: t("Dashed", "Discontinuo"),
      dot: t("Dotted", "Punteado"),
    })[dash];

  const e = new Editor(surface, {
    transparent,
    changed,
    onViewportChanged: publishDocument,
    onMutated: () => {
      if (narration.snapshot().active) {
        narration.setVisibleText(e.visibleText());
        narration.reconcile(e.objects, narratedSelection);
        refreshPlayback();
      }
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
      toast(t("Could not save preferences", "No se pudieron guardar las preferencias"));
    }
  }

  function toast(text: string): void {
    feedback.textContent = text;
    hideNow(feedback, false);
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

  function makeIcon(iconDef: LucideNode): SVGElement {
    const node = createElement(iconDef);
    node.setAttribute("aria-hidden", "true");
    return node;
  }

  function button(
    label: string,
    iconDef: LucideNode | null,
    fn: (b: HTMLButtonElement) => void,
    showLabel = false,
    key?: string,
  ): HTMLButtonElement {
    const b = el("button");
    b.type = "button";
    b.title = label + (key ? ` · ${key}` : "");
    b.setAttribute("aria-label", label);
    if (iconDef) b.append(makeIcon(iconDef));
    if (!iconDef || showLabel) b.append(label);
    if (key && showLabel) b.append(el("kbd", key));
    b.onclick = () => fn(b);
    return b;
  }

  function btn(k: string, showLabel = false): HTMLButtonElement {
    const spec = COMMANDS[k];
    let title = spec ? t(spec.en, spec.es) : k;
    let iconDef = spec?.icon ?? Ellipsis;
    const key = spec?.key;
    if (k === "lock" && e.selected.some(o => o.locked)) {
      title = t("Unlock", "Desbloquear");
      iconDef = LockOpen;
    }
    if (k === "float" && hooks.isExpanded && !hooks.isExpanded()) {
      title = t("Expand board", "Ampliar pizarra");
    }
    if (k === "hide" && e.contentHidden) {
      title = t("Show content", "Mostrar contenido");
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
      (k === "apply" && !clip.length);
    return b;
  }

  const divider = (): HTMLElement => el("i", null, "wb-divider");

  function openQuestionDialog(title: string, iconDef: LucideNode): HTMLDialogElement {
    const headingEl = el("h2", title);
    headingEl.prepend(makeIcon(iconDef));
    const d = el("dialog", headingEl, "question");
    d.setAttribute("aria-label", title);
    d.addEventListener("close", () => d.remove());
    d.addEventListener("keydown", ev => ev.stopPropagation());
    document.body.append(d);
    return d;
  }

  function ask(title: string, value: string | null, accept: (val?: string) => void, confirm = t("Done", "Listo")): void {
    const d = openQuestionDialog(title, value === null ? Trash2 : Pencil);
    const f = el("footer");
    if (value === null) d.id = "clear-board";
    const input = value === null ? null : el("input");
    if (input) {
      input.value = value ?? "";
      input.setAttribute("aria-label", title);
      d.append(input);
    }
    const yes = button(confirm, null, () => {
      d.close();
      accept(input?.value);
    });
    yes.prepend(makeIcon(value === null ? Trash2 : Check));
    yes.className = "active";
    f.append(
      button(t("Cancel", "Cancelar"), X, () => d.close(), true),
      yes,
    );
    d.append(f);
    d.showModal();
    if (input) {
      input.select();
      input.onkeydown = ev => {
        if (ev.key === "Enter") yes.click();
      };
    }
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
    const isRect = anchor instanceof DOMRect;
    let b: HTMLElement | null = isRect ? null : (anchor ?? null);
    if (k === "style" && (!b || !quick.contains(b))) {
      const active = e.selected.length
        ? context.querySelector<HTMLElement>("[data-command=style]")
        : quick.querySelector<HTMLElement>("[data-command=style]") ||
          quick.querySelector<HTMLElement>(".active") ||
          tools.querySelector<HTMLElement>(".active");
      if (active?.getClientRects().length) b = active;
    }
    const rect = isRect
      ? anchor
      : b?.isConnected && b.getClientRects().length
        ? b.getBoundingClientRect()
        : anchorButton || tools.getBoundingClientRect();
    anchorButton = rect;
    menu.replaceChildren();
    showPanel(menu);
    popup = k;
    document.querySelector(".sample-picker.active")?.classList.remove("active");
    if (b?.dataset.picker === k) b.classList.add("active");
    menu.dataset.panel = k;
    render();
    if (e.ids.length && ((b && context.contains(b)) || ["actions", "position", "style", "color"].includes(k))) {
      addPanelGrip(menu, t("Move panel", "Mover panel"));
    }
    if (entering) revealOptions(menu);
    const strip =
      b && context.contains(b)
        ? context.getBoundingClientRect()
        : b && quick.contains(b)
          ? quick.getBoundingClientRect()
          : b?.closest<HTMLElement>(".wb-glass")
            ? b.closest<HTMLElement>(".wb-glass")!.getBoundingClientRect()
            : rect;
    const above = strip.top - 16;
    const below = window.innerHeight - strip.bottom - 16;
    menu.style.maxHeight = "";
    if (
      [
        "stroke",
        "tips",
        "swatches",
        "ink",
        "text-fill",
        "text-border",
        "measure",
        "fill",
        "diameter",
        "radius",
        "opacity",
        "shape",
        "recolor",
      ].includes(k)
    ) {
      place(
        menu,
        rect.left + (rect.width - menu.offsetWidth) / 2,
        above >= menu.offsetHeight ? strip.top - menu.offsetHeight - 7 : strip.bottom + 7,
      );
    } else if (Math.max(above, below) < 200) {
      const x =
        rect.right + menu.offsetWidth + 16 <= window.innerWidth
          ? rect.right + 10
          : rect.left - menu.offsetWidth - 10;
      place(menu, x, rect.top + (rect.height - menu.offsetHeight) / 2);
    } else {
      menu.style.maxHeight = `${Math.max(above, below)}px`;
      place(
        menu,
        rect.left + (rect.width - menu.offsetWidth) / 2,
        above >= below ? strip.top - menu.offsetHeight - 9 : strip.bottom + 9,
      );
    }
    resize?.();
  }

  function alignQuick(): void {
    if (quick.hidden) return;
    if (transparent && hooks.screenTopAnchor) {
      const anchor = hooks.screenTopAnchor(`tool:${e.tool}`);
      const inUpperHalf = anchor.top + anchor.height / 2 < window.innerHeight / 2;
      const top = inUpperHalf
        ? anchor.bottom + 8
        : anchor.top - quick.offsetHeight - 8;
      place(quick, anchor.left + (anchor.width - quick.offsetWidth) / 2, top);
      return;
    }
    const r = tools.getBoundingClientRect();
    const active = tools.querySelector<HTMLElement>(".active")?.getBoundingClientRect() || r;
    place(
      quick,
      active.left + (active.width - quick.offsetWidth) / 2,
      r.top > quick.offsetHeight + 76 || r.bottom + quick.offsetHeight + 14 > window.innerHeight
        ? r.top - quick.offsetHeight - 7
        : r.bottom + 7,
    );
  }

  function chosenColors(o: Record<string, unknown>, patch: Record<string, unknown>): Record<string, unknown> {
    const paperColor = transparent ? "#ffffff" : e.log.state.paper.color;
    if (typeof patch.color === "string") patch.colorPaper = paperColor;
    if (typeof patch.textColor === "string") {
      patch.textPaper = textPaper({ ...o, ...patch } as unknown as BoardObject, paperColor);
    }
    return patch;
  }

  function picker(
    bar: HTMLElement,
    label: string,
    iconDef: LucideNode,
    panel: string,
    render: () => void,
  ): HTMLButtonElement {
    const b = button(label, iconDef, () => {
      dismissHint();
      if (popup === panel) close();
      else show(panel, b, render);
    });
    b.className = "sample-picker";
    b.dataset.picker = panel;
    if (popup === panel) b.classList.add("active");
    b.title = `${label} · ${t("Options", "Ver opciones")}`;
    bar.append(b);
    return b;
  }

  function heading(text: string): void {
    menu.append(el("h3", text));
  }

  function row(label: string, control: HTMLElement): HTMLLabelElement {
    const r = el("label", label);
    r.append(control);
    menu.append(r);
    return r;
  }

  function choose(label: string, value: string, choices: Record<string, string>, fn: (v: string) => void): void {
    const sel = el("select");
    for (const [k, v] of Object.entries(choices)) sel.add(new Option(v, k));
    sel.value = value;
    sel.onchange = () => fn(sel.value);
    row(label, sel);
  }

  function number(
    label: string,
    value: number,
    min: number,
    max: number,
    step: number,
    fn: (v: number) => void,
    range = false,
    unit = "",
    live?: (v: number) => void,
  ): void {
    const input = el("input");
    input.type = range ? "range" : "number";
    input.min = String(min);
    input.max = String(max);
    input.step = String(step);
    input.value = String(value);
    const r = row(label, input);
    if (range) {
      const out = el("small");
      out.style.inlineSize = unit ? "6ch" : "4ch";
      r.append(out);
      input.setAttribute("aria-label", label);
      if (unit) r.className = "duration-row";
      const updateOut = (isLive: boolean) => {
        if (isLive) live?.(input.valueAsNumber);
        out.textContent = unit
          ? `${input.valueAsNumber.toFixed(2).replace(".", ",")} ${unit}`
          : input.value;
        input.setAttribute("aria-valuetext", out.textContent);
      };
      input.oninput = () => updateOut(true);
      updateOut(false);
    }
    input.onchange = () => {
      const next = clamp(Number(input.value), min, max);
      input.value = String(next);
      fn(next);
    };
  }

  function toggle(label: string, value: boolean, fn: (v: boolean) => void): HTMLLabelElement {
    const input = el("input");
    input.type = "checkbox";
    input.checked = value;
    input.onchange = () => fn(input.checked);
    return row(label, input);
  }

  function colors(
    label: string,
    value: string | null,
    fn: (hex: string) => void,
    presets: readonly string[] = PALETTE,
    baseRow?: HTMLElement,
  ): HTMLDivElement {
    const input = el("input");
    input.type = "color";
    input.value = value || "#222523";
    const r = row(label, input);
    const hex = el("input");
    hex.value = value || "";
    if (!value) hex.placeholder = t("Mixed", "Mixto");
    hex.setAttribute("aria-label", `${label} HEX`);
    r.className = "color-row";
    input.setAttribute("aria-label", label);
    r.append(hex);

    const chips = el("div", null, "chips swatches");
    const apply = (raw: string) => {
      if (!/^#[a-f0-9]{6}$/i.test(raw)) {
        toast(t("Use a 6-digit HEX color", "Usa un color HEX de seis dígitos"));
        return;
      }
      const c = raw.toLowerCase();
      trackColor(c);
      input.value = hex.value = c;
      fn(c);
      persist();
      for (const b of Array.from(chips.children)) {
        b.classList.toggle("chosen", (b as HTMLElement).title === c);
      }
    };
    input.onchange = () => apply(input.value);
    hex.onchange = () => apply(hex.value.startsWith("#") ? hex.value : `#${hex.value}`);

    const base: readonly string[] = presets.length ? presets : PAPER_COLORS;
    const historyColors = [...new Set(recent.map(c => c.toLowerCase()))].filter(c => !base.includes(c));
    const swatch = (c: string) => {
      const b = button(c, null, () => apply(c));
      b.replaceChildren();
      b.className = `swatch${value === c ? " chosen" : ""}`;
      b.style.background = c;
      return segment(b, "swatch");
    };
    chips.append(...presets.map(swatch));

    if (presets === LASER_PALETTE) {
      const strip = el("div", null, "laser-colors");
      r.firstChild?.remove();
      strip.append(chips, r);
      menu.append(strip);
    } else {
      if (presets.length) {
        chips.classList.add("drawing-colors");
        menu.append(chips);
      }
      const header = menu.querySelector("h3");
      if ((popup === "paper" || popup === "color") && historyColors.length && header) {
        const deck = el("div", null, "color-deck");
        const basic = baseRow || chips;
        const recentChips = el("div", null, "chips swatches");
        recentChips.append(...historyColors.map(swatch));
        basic.replaceWith(deck);
        deck.append(basic, recentChips);
        recentChips.inert = true;
        const toggleRecent = button(
          t("Recent", "Recientes"),
          History,
          b => {
            const showRecent = recentChips.inert;
            recentChips.inert = !showRecent;
            basic.inert = showRecent;
            b.setAttribute("aria-pressed", String(showRecent));
            revealOptions(showRecent ? recentChips : basic);
          },
          true,
        );
        toggleRecent.setAttribute("aria-pressed", "false");
        header.append(toggleRecent);
      }
    }
    return chips;
  }

  function fillColors(s: Record<string, unknown>, update: (patch: Record<string, unknown>) => void): void {
    const isText = s.type === "text";
    const fillVal = typeof s.fill === "string" ? s.fill : "none";
    const chips = colors(
      isText ? t("Background color", "Color de fondo") : t("Fill color", "Color de relleno"),
      fillVal === "none" ? "#ffffff" : fillVal,
      fill => update(isText ? { fill } : { fill, filled: true }),
    );
    const clear = button(t("No fill", "Sin relleno"), null, () => {
      for (const b of Array.from(chips.children)) b.classList.toggle("chosen", b === clear);
      update(isText ? { fill: "none" } : { filled: false });
    });
    clear.replaceChildren();
    clear.className = "swatch transparent";
    chips.prepend(segment(clear, "swatch"));
    if (isText ? !fillVal || fillVal === "none" : !s.filled) {
      chips.querySelector(".chosen")?.classList.remove("chosen");
      clear.classList.add("chosen");
    }
  }

  function showColorPicker(
    b: HTMLElement,
    type: string,
    s: Record<string, unknown>,
    key: string,
    apply: (patch: Record<string, unknown>) => void,
  ): void {
    if (popup === "color") {
      close();
      return;
    }
    show("color", b, () => {
      const title = cmdLabel(type);
      heading(`${t("Color", "Color")} · ${title}`);
      const fixed = pins[type] ?? (pins[type] = [...PALETTE.slice(0, PIN_LIMIT)]);
      const currentColor = () => String(s[key] || "#222523").toLowerCase();
      const pinBtn = button(
        `${t("Pin to", "Fijar en")} ${title}`,
        Pin,
        () => {
          if (fixed.length >= PIN_LIMIT || fixed.includes(currentColor())) return;
          fixed.unshift(currentColor());
          persist();
          close();
          toolbar();
        },
        true,
      );
      const group = el("div", null, "pin-row");
      const limitHint = el("small", t("Remove a color to pin another.", "Quita un color para fijar otro."));

      const refreshPins = () => {
        pinBtn.disabled = fixed.length >= PIN_LIMIT || fixed.includes(currentColor());
        group.replaceChildren(el("span", `${t("Pinned", "Fijados")} ${fixed.length}/${PIN_LIMIT}`));
        for (const c of fixed) {
          const remove = button(`${t("Remove", "Quitar")} ${c}`, Minus, () => {
            fixed.splice(fixed.indexOf(c), 1);
            persist();
            toolbar();
            refreshPins();
          });
          remove.style.setProperty("--pigment", c);
          group.append(remove);
        }
        hideNow(limitHint, fixed.length < PIN_LIMIT);
      };

      colors(
        t("Color", "Color"),
        currentColor(),
        color => {
          const patch = chosenColors(s, { [key]: color });
          Object.assign(s, patch);
          apply(patch);
          refreshPins();
        },
        presetsFor(type),
      );
      refreshPins();
      pinBtn.className = "item";
      menu.append(el("hr"), group, limitHint, pinBtn);
    });
  }

  function lineControls(
    bar: HTMLElement,
    s: Record<string, unknown>,
    apply: (patch: Record<string, unknown>) => void,
  ): void {
    const pathOptions: [ArrowPathKind, string, LucideNode][] = [
      ["straight", t("Straight", "Recta"), DiagonalLine],
      ["curve", t("Curved", "Curva"), Spline],
      ["elbow", t("Elbow", "Ortogonal"), CornerDownRight],
      ["free", t("Freehand", "Libre"), PenTool],
    ];
    function option(label: string, iconDef: LucideNode, key: string, value: string, keepOpen = false): HTMLButtonElement {
      const b = button(label, iconDef, () => {
        if (!keepOpen) close();
        if (s[key] === value) return;
        s[key] = value;
        apply({ [key]: value });
        if (keepOpen) {
          for (const item of Array.from(b.parentElement?.querySelectorAll("button") ?? [])) {
            item.setAttribute("aria-pressed", String(item === b));
          }
        }
      });
      b.setAttribute("aria-pressed", String(s[key] === value));
      return segment(b, key);
    }
    for (const [pathKind, label, iconDef] of pathOptions) {
      const b = option(label, iconDef, "path", pathKind);
      if (pathKind === "free") b.title = t("Freehand · Follows the pointer", "Libre · Sigue el ratón al dibujar");
      bar.append(b);
    }
    bar.append(divider());
    const headStart = (s.headStart as ArrowTipKind) ?? "none";
    const headEnd = (s.headEnd as ArrowTipKind) ?? "open";
    const ends = picker(bar, t("Tips", "Puntas"), tipIcon(headStart, headEnd), "tips", () => {
      const rows: ["headStart" | "headEnd", string][] = [
        ["headStart", t("Start", "Inicio")],
        ["headEnd", t("End", "Final")],
      ];
      const tipKinds: ArrowTipKind[] = ["none", "open", "filled", "dot"];
      for (const [key, label] of rows) {
        const tipRow = el("div", null, "tip-row");
        tipRow.append(el("span", label));
        for (const kind of tipKinds) {
          const iconDef = key === "headStart" ? tipIcon(kind, "none") : tipIcon("none", kind);
          tipRow.append(option(`${label} · ${tipLabel(kind)}`, iconDef, key, kind, true));
        }
        menu.append(tipRow);
      }
    });
    ends.title += ` · ${t("Start", "Inicio")}: ${tipLabel(headStart)} · ${t("End", "Final")}: ${tipLabel(headEnd)}`;
  }

  function sizeControl(
    bar: HTMLElement,
    type: string,
    s: Record<string, unknown>,
    apply: (patch: Record<string, unknown>) => void,
  ): void {
    const mm = type === "arrow" || type === "shape";
    const key = type === "focus" ? "radius" : "width";
    const label = mm ? t("Width", "Ancho") : type === "focus" ? t("Radius", "Radio") : t("Thickness", "Grosor");
    const value = Number(s[key] ?? 20);
    const display = mm ? Number(((value * 25.4) / 96).toFixed(2)) : value;
    const [min, max, step] = sizeRange(type);
    const sample = (n: number) =>
      widthSample(Math.min(12, type === "focus" ? n / 20 : type === "highlight" || type === "tape" ? n / 4 : n));
    const b = picker(bar, label, THICKNESS_ICON, "measure", () => {
      const widths = el("div", null, "chips widths");
      const extra = key !== "width" ? [] : type === "highlight" || type === "tape" ? [5, 48] : [0.5, 9];
      const values = [...new Set([...(SIZE_PRESETS[type] ?? [1, 2, 4]), ...extra])].sort((a, c) => a - c);
      for (const n of values) {
        const item = button(`${label} ${n} px`, null, () => {
          close();
          if (value !== n) apply({ [key]: n });
        });
        item.replaceChildren(sample(n));
        item.setAttribute("aria-pressed", String(n === value));
        widths.append(item);
      }
      menu.append(widths);
      number(label + (mm ? " (mm)" : " (px)"), display, min, max, step, v => {
        apply({ [key]: mm ? (v * 96) / 25.4 : v });
        for (const item of Array.from(widths.children)) item.setAttribute("aria-pressed", "false");
      });
    });
    b.title = `${label} · ${display}${mm ? " mm" : " px"}`;
  }

  function colorControl(
    bar: HTMLElement,
    type: string,
    s: Record<string, unknown>,
    apply: (patch: Record<string, unknown>) => void,
  ): void {
    const key = "color";
    const label =
      type === "arrow"
        ? t("Arrow color", "Color de flecha")
        : type === "shape"
          ? t("Outline", "Contorno")
          : t("Color", "Color");
    const current = String(s[key] || "#272923");
    const swatch = picker(bar, label, Palette, "swatches", () => {
      const presets = type === "pencil" ? PALETTE : presetsFor(type);
      for (const c of new Set([...(pins[type] ?? []), ...presets])) {
        const b = button(c, null, () => {
          close();
          trackColor(c);
          if (s[key] !== c) apply(chosenColors(s, { [key]: c }));
          persist();
        });
        b.replaceChildren();
        b.className = `swatch${s[key] === c ? " chosen" : ""}`;
        b.style.background = c;
        menu.append(b);
      }
      menu.append(button(t("Pick color", "Elegir color"), Plus, anchor => showColorPicker(anchor, type, s, key, apply)));
    });
    swatch.replaceChildren(el("i"));
    swatch.style.setProperty("--pigment", current);
    swatch.title = `${label} · ${current}`;
  }

  function textColorControl(
    bar: HTMLElement,
    type: string,
    s: Record<string, unknown>,
    key: "textColor" | "fill",
    apply: (patch: Record<string, unknown>) => void,
  ): void {
    const ink = key === "textColor";
    const label = ink ? t("Text color", "Color de texto") : t("Background color", "Color de fondo");
    const value = String(s[key] || (ink ? "#272923" : "none"));
    const pinned = (ink && type === "text") || (!ink && type === "note");
    const b = picker(bar, label, Type, ink ? "ink" : "text-fill", () => {
      if (!ink && type === "text") {
        fillColors({ ...s, type }, apply);
        return;
      }
      const presets = pinned ? [...new Set([...(pins[type] ?? []), ...presetsFor(type)])].slice(0, 6) : PALETTE;
      const chips = colors(
        label,
        value,
        c => {
          const patch = chosenColors(s, { [key]: c });
          Object.assign(s, patch);
          apply(patch);
        },
        presets,
      );
      if (pinned) {
        chips.append(
          button(t("Manage pinned colors", "Gestionar colores fijados"), Pin, () => {
            const anchor = bar.querySelector<HTMLElement>(`[data-picker="${b.dataset.picker}"]`);
            showColorPicker(anchor || b, type, s, key, apply);
          }),
        );
      }
    });
    b.classList.add(ink ? "text-ink" : "text-paper");
    b.style.setProperty("--pigment", value === "none" ? "var(--clear-paper)" : value);
    b.style.setProperty("--letter", ink ? "currentColor" : value === "none" ? "#182128" : opposite(value));
    b.title = `${label} · ${value === "none" ? t("No fill", "Sin relleno") : value}`;
    b.oncontextmenu = event => {
      event.preventDefault();
      if (pinned) showColorPicker(b, type, s, key, apply);
      else b.click();
    };
  }

  function fontSizeControl(bar: HTMLElement, size: number, apply: (patch: Record<string, unknown>) => void): void {
    const display = (n: number) => String(n).replace(".", ",");
    const b = picker(bar, t("Font size", "Tamaño de letra"), Type, "font-size", () => {
      const list = el("div", null, "font-sizes");
      const sizes = [
        ...new Set([
          6, 8, 9, 10, 11, 12, 14, 16, 18, 20, 22, 24, 28, 32, 36, 40, 48, 56, 64, 72, 96, 120, 144, 192, 240, size,
        ]),
      ].sort((a, c) => a - c);
      const chooseSize = (n: number) => {
        close();
        if (size !== n) apply({ size: n });
      };
      for (const n of sizes) {
        const item = button(display(n), null, () => chooseSize(n));
        item.setAttribute("aria-pressed", String(n === size));
        list.append(item);
      }
      const custom = el("input");
      custom.type = "text";
      custom.inputMode = "decimal";
      custom.placeholder = t("Other…", "Otro…");
      custom.title = t("Type a size and press Enter", "Escribe un tamaño y pulsa Intro");
      custom.setAttribute("aria-label", t("Custom size", "Tamaño personalizado"));
      custom.onkeydown = event => {
        if (event.key !== "Enter") return;
        event.preventDefault();
        const n = Number(custom.value.trim().replace(",", "."));
        if (n >= 6 && n <= 240 && Number.isInteger(n * 2)) chooseSize(n);
        else toast(t("Choose 6 to 240 in 0.5 steps", "Elige de 6 a 240 en pasos de 0,5"));
      };
      menu.append(list, custom);
      const selected = list.querySelector<HTMLElement>("[aria-pressed=true]");
      if (selected) list.scrollTop = selected.offsetTop - (list.clientHeight - selected.offsetHeight) / 2;
    });
    b.replaceChildren(display(size));
    b.title = `${t("Font size", "Tamaño de letra")} · ${display(size)}`;
  }

  function textBorderControl(
    bar: HTMLElement,
    s: Record<string, unknown>,
    apply: (patch: Record<string, unknown>) => void,
  ): void {
    const width = Number(s.borderWidth ?? 0);
    const color = String(s.borderColor ?? "#222523");
    const dash = ((s.borderDash as StrokeDash) ?? "solid") as StrokeDash;
    const b = picker(bar, t("Text border", "Borde de texto"), Square, "text-border", () => {
      const choices = el("div", null, "chips widths");
      for (const key of ["solid", "dash", "dot"] as const) {
        const choice = button(strokeLabel(key), strokeIcon(key), () => {
          if (choice.getAttribute("aria-pressed") === "true") return;
          for (const item of Array.from(choices.children)) item.setAttribute("aria-pressed", String(item === choice));
          apply({ borderDash: key });
        });
        choice.setAttribute("aria-pressed", String(dash === key));
        choices.append(segment(choice, "border-dash"));
      }
      menu.append(choices);
      number(t("Thickness (px)", "Grosor (px)"), width, 0, 4, 0.5, borderWidth => apply({ borderWidth }), true);
      colors(t("Border color", "Color de borde"), color, borderColor => apply({ borderColor }));
    });
    const iconEl = b.querySelector("svg");
    if (iconEl) {
      iconEl.style.strokeWidth = width && dash === "dot" ? "3.5" : "2.5";
      if (!width) iconEl.append(svg("path", { d: "M3 21L21 3" }));
      else iconEl.setAttribute("stroke-dasharray", { solid: "none", dash: "5 4", dot: "0.1 5.6" }[dash]);
    }
    b.title = `${t("Text border", "Borde de texto")} · ${width ? `${strokeLabel(dash)} · ${width} px · ${color}` : t("No border", "Sin borde")}`;
  }

  function textControls(
    bar: HTMLElement,
    type: string,
    s: Record<string, unknown>,
    apply: (patch: Record<string, unknown>) => void,
  ): void {
    const start = bar.childElementCount;
    if (!s.language) {
      textColorControl(bar, type, s, "textColor", apply);
      textColorControl(bar, type, s, "fill", apply);
    }
    fontSizeControl(bar, Number(s.size ?? 20), apply);
    if (type === "text") textBorderControl(bar, s, apply);
    const textPicker = (section: "font" | "paragraph", label: string, iconDef: LucideNode) => {
      picker(bar, label, iconDef, section, () => {
        const update = (patch: Partial<ShapeObject | TextObject | NoteObject>) => {
          apply(patch as Record<string, unknown>);
          if ("font" in patch) close();
        };
        menu.append(formatBar({ ...s, type } as unknown as ShapeObject | TextObject | NoteObject, update, undefined, section));
      });
    };
    textPicker("font", t("Typography", "Tipografía"), CaseSensitive);
    if (!s.language) textPicker("paragraph", t("Paragraph", "Párrafo"), AlignLeft);
    for (const child of Array.from(bar.children).slice(start)) hint(child as HTMLElement);
  }

  function styleControls(
    bar: HTMLElement,
    type: string,
    style: Record<string, unknown>,
    apply: (patch: Record<string, unknown>) => void,
  ): void {
    const s = { ...style };
    if (type === "note" || type === "text") {
      textControls(bar, type, s, apply);
      return;
    }
    if (type === "arrow") lineControls(bar, s, apply);
    if (pins[type]) colorControl(bar, type, s, apply);
    if (SIZE_PRESETS[type]) sizeControl(bar, type, s, apply);
    if (type === "shape" || type === "arrow") {
      const currentDash = ((s.dash as StrokeDash) ?? "solid") as StrokeDash;
      const dashBtn = picker(bar, t("Stroke", "Trazo"), strokeIcon(currentDash), "stroke", () => {
        for (const key of ["solid", "dash", "dot"] as const) {
          const b = button(strokeLabel(key), strokeIcon(key), () => {
            close();
            if (s.dash !== key) apply({ dash: key });
          });
          b.setAttribute("aria-pressed", String(currentDash === key));
          menu.append(b);
        }
      });
      dashBtn.title = `${t("Stroke", "Trazo")} · ${strokeLabel(currentDash)}`;
      if (type === "arrow" ? s.path === "elbow" : s.shape === "round") {
        const label = type === "arrow" ? t("Elbow radius", "Redondeo de codos") : t("Radius", "Radio");
        picker(bar, label, RADIUS_ICON, "radius", () =>
          number(label, Number(s.radius ?? 9), 0, 90, 1, radius => apply({ radius }), true),
        );
      }
    }
    if (type === "highlight") {
      picker(bar, t("Opacity", "Opacidad"), Blend, "opacity", () =>
        number(
          t("Opacity (%)", "Opacidad (%)"),
          Math.round(Number(s.opacity ?? 0.38) * 100),
          5,
          95,
          1,
          n => apply({ opacity: n / 100 }),
          true,
        ),
      );
    }
    if (bar === context && (type === "highlight" || type === "tape")) {
      const straight = button(t("Straight stroke", "Trazo recto"), DiagonalLine, () => {
        close();
        apply({ straight: !s.straight });
      });
      straight.setAttribute("aria-pressed", String(Boolean(s.straight)));
      bar.append(straight);
    }
    if (type === "shape") {
      if (bar === context) {
        const currentShape = (s.shape as ShapeKind) ?? "rect";
        const currentIcon = SHAPE_SPECS.find(sp => sp.id === currentShape)?.icon ?? Shapes;
        picker(bar, t("Shape", "Forma"), currentIcon, "shape", () => {
          for (const spec of SHAPE_SPECS) {
            const b = button(t(spec.en, spec.es), spec.icon, () => {
              close();
              apply({ shape: spec.id });
            });
            b.setAttribute("aria-pressed", String(spec.id === currentShape));
            menu.append(b);
          }
        });
      }
      picker(bar, t("Fill", "Relleno"), PaintBucket, "fill", () => {
        fillColors(s, apply);
        number(
          t("Opacity (%)", "Opacidad (%)"),
          Math.round(Number(s.fillOpacity ?? 0.1) * 100),
          0,
          100,
          1,
          v => apply({ fillOpacity: v / 100 }),
          true,
        );
      });
    }
  }

  function removeTapes(): void {
    close();
    const ids = e.objects.filter(o => o.type === "tape" && !o.locked).map(o => o.id);
    if (ids.length) e.remove(ids);
  }

  function eraserControls(s: typeof e.styles.eraser): void {
    const drawSize = (b: HTMLButtonElement, i: number) => {
      const diameter = s.sizes[i];
      b.title = `${t("Size", "Tamaño")} ${i + 1} · ${Number(diameter.toFixed(1))} px · ${
        i === s.slot ? t("Click to adjust", "Clic para ajustar") : t("Click to use", "Clic para usar")
      }`;
      b.style.setProperty("--diameter", `${Math.min(23, Math.max(5, Math.sqrt(diameter) * 3))}px`);
      b.setAttribute("aria-pressed", String(i === s.slot));
    };
    s.sizes.forEach((diameter, i) => {
      const b = button(`${t("Size", "Tamaño")} ${i + 1}`, Circle, () => {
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
            t("Diameter", "Diámetro"),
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
    quick.setAttribute("aria-label", `${t("Options for", "Opciones de")} ${cmdLabel(type)}`);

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
          e.prefs.hold ? t("On · Click to turn off", "Encendido · Clic para apagar") : t("Off · Click to turn on", "Apagado · Clic para encender")
        }`;
      };
      const hold = button(t("Recognize shapes on hold", "Reconocer formas al mantener pulsado"), DraftingCompass, b => {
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
      const wholeBtn = choice(t("Whole stroke", "Trazo completo"), Eraser, !s.partial, { partial: false });
      wholeBtn.classList.add("wb-labeled-mode");
      wholeBtn.append(t("Whole stroke", "Trazo completo"));
      const partialBtn = choice(t("Partial", "Parcial"), Scissors, Boolean(s.partial), { partial: true });
      partialBtn.classList.add("wb-labeled-mode");
      partialBtn.append(t("Partial", "Parcial"));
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
        [t("Pan only", "Solo desplazar"), Hand, false],
        [t("Pan & select", "Desplazar y seleccionar"), MousePointerClick, true],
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
      const rectBtn = choice(t("Rectangular lasso", "Lazo rectangular"), BoxSelect, !s.free, { free: false });
      rectBtn.classList.add("wb-labeled-mode");
      rectBtn.append(t("Rectangular", "Rectangular"));
      const freeBtn = choice(t("Freeform lasso", "Lazo libre"), Lasso, Boolean(s.free), { free: true });
      freeBtn.classList.add("wb-labeled-mode");
      freeBtn.append(t("Freeform", "Libre"));
    }

    if (type === "shape") {
      for (const spec of SHAPE_SPECS) {
        choice(t(spec.en, spec.es), spec.icon, spec.id === s.shape, { shape: spec.id });
      }
    }

    if (type === "laser") {
      choice(t("Dot", "Punto"), Circle, !s.line && !s.fixed, { line: false, fixed: false });
      choice(t("Temporary trail", "Línea temporal"), Spline, Boolean(s.line && !s.fixed), { line: true, fixed: false });
      const fixed = choice(t("Fixed trail", "Estela fija"), PencilLine, Boolean(s.fixed && !e.laserEraser), {
        line: false,
        fixed: true,
      });
      fixed.title = t("Fixed trail · Drag to mark until leaving this mode", "Estela fija · Arrastra para marcar hasta salir de este modo");
      if (s.fixed) {
        const rubber = button(t("Laser eraser", "Goma del láser"), Eraser, () => {
          close();
          e.laserEraser = !e.laserEraser;
          toolbar();
        });
        rubber.setAttribute("aria-pressed", String(e.laserEraser));
        rubber.title = e.laserEraser
          ? t("Resume drawing trail", "Volver a dibujar la estela")
          : t("Laser eraser · Removes only the fixed trail", "Goma del láser · Elimina solo la estela fija");
        quick.append(
          divider(),
          rubber,
          button(t("Clear trail", "Limpiar estela"), BrushCleaning, () => {
            close();
            e.clearLaser();
            toolbar();
          }),
        );
      } else if (s.line) {
        quick.append(divider());
        const press = choice(t("Trail while holding", "Estela al mantener pulsado"), MousePointerClick, Boolean(s.onPress), {
          onPress: !s.onPress,
        });
        press.title = `${press.getAttribute("aria-label") ?? ""} · ${
          s.onPress
            ? t("On · Click for continuous trail", "Encendido · Clic para usar estela continua")
            : t("Off · Click to turn on", "Apagado · Clic para encender")
        }`;
      }
    }

    if (type === "focus") {
      choice(t("Laser pointer", "Puntero láser"), LASER_POINTER_ICON, Boolean(s.laser), { laser: !s.laser });
    }
    if (type === "highlight" || type === "tape") {
      choice(t("Straight stroke", "Trazo recto"), DiagonalLine, Boolean(s.straight), { straight: !s.straight });
    }
    if (type === "shape" || type === "laser") quick.append(divider());

    styleControls(controls, type, s, patch => {
      Object.assign(s, patch);
      persist();
      toolbar();
    });

    if (type === "tape") {
      const rem = button(t("Remove all tapes", "Quitar todas las cintas"), Trash2, removeTapes);
      rem.classList.add("wb-remove-tapes");
      controls.append(rem);
    }

    if (type === "laser" && s.line && !s.fixed) {
      picker(quick, t("Duration", "Duración"), Timer, "duration", () =>
        number(
          t("Duration", "Duración"),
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
    alignQuick();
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

    const grip = button(t("Move toolbar", "Mover barra"), GripVertical, () => {});
    grip.title += ` · ${t("Shift + arrows", "Mayús + flechas")}`;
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
          ? ` · ${t("Hide quick bar", "Ocultar barra rápida")}`
          : ` · ${t("Show quick bar", "Mostrar barra rápida")}`;
      }
      if (key === lastInk) b.title += ` · ${t("Writing tools", "Herramientas de escritura")}`;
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
    const chip = picker(context, t("Recolor", "Recolorear"), Palette, "recolor", () => {
      colors(t("Color", "Color"), mixed ? null : tones[0], color => {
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
    chip.title = mixed ? `${t("Recolor", "Recolorear")} · ${t("Multiple colors", "Varios colores")}` : `${t("Recolor", "Recolorear")} · ${tones[0]}`;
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
            button(o.text ? t("Edit text", "Editar texto") : t("Add text", "Añadir texto"), TextCursorInput, () =>
              write(o),
            ),
          );
        }
        if (o.type === "tape") {
          context.append(
            button(
              o.revealed ? t("Cover with tape", "Cubrir con cinta") : t("Reveal content", "Revelar contenido"),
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
            ? t("Fit code to content", "Ajustar código al contenido")
            : t("Fit to content", "Ajustar al contenido"),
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
    addPanelGrip(context, t("Move panel", "Mover panel"), close);
    for (const child of Array.from(context.querySelectorAll<HTMLElement>("button:not(.wb-panel-grip)"))) hint(child);

    const line = single && o?.type === "arrow";
    const b = bounds(line ? [{ ...o, headStart: "none", headEnd: "none" }] : items, e.objects);
    if (b) {
      const sRect = surface.getBoundingClientRect();
      const [x, y] = client([b.x, b.y], e.v);
      placeBar(context, { x: sRect.left + x, y: sRect.top + y, width: b.w * e.v.zoom, height: b.h * e.v.zoom });
    }
    if (entering) revealOptions(context, true);
    transition?.();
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
        ask(t("Board name", "Nombre de la pizarra"), e.name, value => {
          const clean = value?.trim().slice(0, 120);
          if (clean) {
            e.name = clean;
            hooks.onRename?.(clean);
            e.commit(e.objects);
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
        button(t("Zoom out", "Alejar"), Minus, () => e.zoom(e.v.zoom / 1.2)),
        button(`${Number((e.v.zoom * 100).toPrecision(4))}%`, null, () => e.zoom(1)),
        button(t("Zoom in", "Acercar"), Plus, () => e.zoom(e.v.zoom * 1.2)),
        divider(),
        btn("fit"),
        btn("origin"),
      );
    }

    toolbar();
    renderNarrationBar();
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
      toast(t("Object is locked", "Objeto bloqueado"));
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
      e.v,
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
      draft => e.paint([...e.objects.filter(item => item.id !== draft.id), draft], true),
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
      number(t("Radius", "Radio"), Number(s.radius ?? 130), ...sizeRange(type), set("radius"), true);
      number(t("Dimming", "Intensidad"), Number(s.dim ?? 0.58), 0.1, 0.9, 0.05, set("dim"), true);
      toggle(t("Laser pointer", "Puntero láser"), Boolean(s.laser), set("laser"));
      return;
    }
    const hasQuickControls = !one && !quick.hidden;
    if (type === "shape" && !hasQuickControls) {
      const chips = el("div", null, "chips");
      for (const spec of SHAPE_SPECS) {
        const b = button(t(spec.en, spec.es), spec.icon, () => {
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
    colors(type === "shape" ? t("Outline", "Contorno") : t("Color", "Color"), String(s.color || "#222523"), set("color"), presetsFor(type));
    const mm = type === "shape";
    number(
      mm ? t("Width (mm)", "Ancho (mm)") : t("Thickness", "Grosor"),
      mm ? Number(((Number(s.width ?? 1.7) * 25.4) / 96).toFixed(2)) : Number(s.width ?? 2),
      ...sizeRange(type),
      v => update({ width: mm ? (v * 96) / 25.4 : v }),
    );
    if (mm) {
      choose(
        t("Stroke", "Trazo"),
        String(s.dash ?? "solid"),
        { solid: strokeLabel("solid"), dash: strokeLabel("dash"), dot: strokeLabel("dot") },
        set("dash"),
      );
      number(t("Radius", "Radio"), Number(s.radius ?? 9), 0, 90, 1, set("radius"), true);
      const outlinePanel = el("div");
      while (tabs.nextSibling) outlinePanel.append(tabs.nextSibling);
      fillColors(s, update);
      number(
        t("Opacity (%)", "Opacidad (%)"),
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
        button(t("Outline", "Contorno"), Square, () => switchTo(outlinePanel), true),
        button(t("Fill", "Relleno"), PaintBucket, () => switchTo(fillPanel), true),
      );
      for (const b of Array.from(tabs.children)) segment(b as HTMLButtonElement, "shape-style");
      switchTo(outlinePanel);
    }
    if (type === "highlight" || type === "tape") toggle(t("Straight stroke", "Trazo recto"), Boolean(s.straight), set("straight"));
    if (type === "highlight") number(t("Opacity", "Opacidad"), Number(s.opacity ?? 0.38), 0.05, 0.95, 0.05, set("opacity"), true);
    if (type === "tape") menu.append(button(t("Remove all tapes", "Quitar todas las cintas"), Trash2, removeTapes, true));
  }

  async function captureSelectionOrBoard(mode: "view" | "all" | "selection", scale = 2): Promise<void> {
    close();
    const objects = narration.project(e.objects);
    let box: Box | null =
      mode === "view" ? e.viewport : mode === "selection" ? e.selectionFrame : bounds(objects);
    if (!box) {
      toast(t("Nothing to capture", "No hay contenido que capturar"));
      return;
    }
    if (mode === "all") {
      box = { x: box.x - 18, y: box.y - 18, w: box.w + 36, h: box.h + 36 };
    }
    const effectiveScale = mode === "view" ? scale * e.v.zoom : scale;
    try {
      const png = await rasterPngBytes({ ...e.log.state, objects }, box, effectiveScale, { includePaper: !transparent, anchorScene: e.objects });
      if (mode === "selection" && hooks.onCaptureSelection) {
        hooks.onCaptureSelection(png, box);
      } else if (hooks.onExportPng) {
        hooks.onExportPng(png);
      } else if (hooks.onCaptureSelection) {
        hooks.onCaptureSelection(png, box);
      }
    } catch {
      toast(t("Could not render PNG", "No se pudo generar el PNG"));
    }
  }

  function exportPanel(): void {
    heading(t("Export PNG", "Exportar PNG"));
    const choices: Record<string, string> = {
      view: t("Current view", "Vista actual"),
      ...(e.objects.length ? { all: t("Entire drawing", "Todo el dibujo") } : {}),
      ...(e.ids.length ? { selection: t("Selection", "Selección") } : {}),
    };
    let mode: "view" | "all" | "selection" = e.ids.length ? "selection" : "view";
    let scale = 2;
    choose(t("Region", "Región"), mode, choices, v => {
      mode = v as "view" | "all" | "selection";
    });
    choose(
      t("Scale", "Escala"),
      String(scale),
      { "0.25": "25 %", "0.5": "50 %", "1": "100 %", "2": "200 %", "4": "400 %" },
      v => {
        scale = Number(v);
      },
    );
    menu.append(button(t("Preview", "Vista previa"), Camera, () => void captureSelectionOrBoard(mode, scale), true));
  }

  function transformSelection(to: Partial<Box>, angle = 0): void {
    const b = bounds(e.selected, e.objects);
    if (!b || e.selected.every(o => o.locked)) return;
    const updates = transform(e.selected, b, { ...b, ...to }, angle);
    const map = new Map(updates.map(o => [o.id, o]));
    e.commit(e.objects.map(o => map.get(o.id) || o));
  }

  async function transcribe(items: BoardObject[]): Promise<void> {
    if (!hooks.onRecognizeInk || !hasHandwritingInk(items)) return;
    const original = e.objects;
    const box = bounds(items);
    if (!box) return;
    const dialog = openQuestionDialog(cmdLabel("transcribe"), Type);
    const status = el("p", t("Reading handwriting on this Mac…", "Reconociendo los trazos en este Mac…"));
    status.setAttribute("role", "status");
    const field = el("textarea");
    field.setAttribute("aria-label", t("Recognized text", "Texto reconocido"));
    field.setAttribute("autocorrect", "off");
    field.spellcheck = false;
    field.maxLength = 65536;
    hideNow(field, true);
    const accept = button(cmdLabel("convert"), Check, () => {
      const text = field.value.trim();
      if (!text) return;
      if (original !== e.objects) {
        status.textContent = t("The drawing changed. Select the strokes again.", "El dibujo cambió. Vuelve a seleccionar los trazos.");
        return;
      }
      const { id, createdSeq } = items[0];
      const label: TextObject = { ...e.styles.text, ...box, type: "text", id, createdSeq, angle: 0, text };
      const fit = fitText(label);
      label.w = Math.max(box.w, fit.w ?? 0);
      label.h = Math.max(box.h, fit.h ?? 0);
      const ids = new Set(items.map(o => o.id));
      e.select([label]);
      e.commit(original.filter(o => o.id === id || !ids.has(o.id)).map(o => o.id === id ? label : o));
      dialog.close();
    }, true);
    accept.className = "active";
    accept.disabled = true;
    field.oninput = () => { accept.disabled = !field.value.trim(); };
    const footer = el("footer");
    footer.append(button(t("Cancel", "Cancelar"), X, () => dialog.close(), true), accept);
    dialog.append(status, field, footer);
    dialog.showModal();
    try {
      const text = (await recognizeHandwriting(items, hooks.onRecognizeInk)).trim();
      if (!dialog.open) return;
      status.textContent = text
        ? t("Review the text before replacing your strokes.", "Revisa el texto antes de sustituir los trazos.")
        : t("No text recognized. Type it or cancel.", "No se reconoció texto. Puedes escribirlo o cancelar.");
      field.value = text;
      accept.disabled = !text;
    } catch {
      if (!dialog.open) return;
      status.textContent = t("Local recognition is unavailable. Type the text or cancel.", "El reconocimiento local no está disponible. Escribe el texto o cancela.");
    }
    hideNow(field, false);
    field.focus();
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
    anchorButton = new DOMRect(x, y, 0, 0);
    menu.replaceChildren();
    showPanel(menu);
    menu.style.maxHeight = "";
    popup = "actions";
    menu.dataset.panel = popup;
    actionMenu();
    if (e.ids.length) addPanelGrip(menu, t("Move panel", "Mover panel"));
    revealOptions(menu);
    place(menu, x + menu.offsetWidth + 12 < window.innerWidth ? x + 5 : x - menu.offsetWidth - 5, y + 4);
  }

  function commands(): void {
    const searchIcon = makeIcon(Search);
    const { field: search, input } = iconField({
      type: "search",
      label: t("Search action or shortcut", "Buscar acción o atajo"),
      icon: searchIcon,
    });
    const results = el("div", null, "action-results");
    const groups: [string, readonly string[]][] = [
      [t("Editing", "Edición"), [...ACTION_SET, "actions"]],
      [t("Tools", "Herramientas"), [...basicTools, "ruler", "keyboardCanvas", "style", "more"]],
      [
        t("View", "Vista"),
        transparent
          ? ["bar", "hide", "narrate", "keys"]
          : ["fit", "origin", "paper", "float", "bar", "hide", "narrate", "keys"],
      ],
      [t("Board", "Pizarra"), transparent ? ["undo", "redo", "clear", "finish"] : ["undo", "redo", ...(hooks.onImportLwboardBytes ? ["import"] : []), "export", "clear", "finish"]],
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
      if (!results.childElementCount) results.append(el("h3", t("No results", "Sin resultados")));
      results.scrollTop = 0;
    };
    input.oninput = filter;
    menu.append(search, results);
    const navigate = (event: KeyboardEvent) => {
      const buttons = Array.from(results.querySelectorAll<HTMLButtonElement>("button:enabled"));
      if (!buttons.length) return;
      if (event.key === "Enter" && event.target === input) buttons[0]?.click();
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

  // The picker owns a single gesture. Once released, keep the canvas interactive.
  const frames = narrationAreas(surface, (id, box) => {
    narration.setVisibleText(e.visibleText());
    if (box) narration.updateArea(id, box, e.objects);
    else narration.removeArea(id, e.objects);
    refreshPlayback();
  }, {
    move: t("Move area", "Mover área"),
    resize: t("Resize area", "Ajustar área"),
    remove: t("Remove area", "Quitar área"),
  });

  function startPickingNarrationArea(): void {
    if (cancelPicker) return;
    const shade = el("div", null, "wb-narration-area-picker");
    const rect = el("div", null, "wb-region-box");
    const { left, top, width, height } = surface.getBoundingClientRect();
    let start: Point2 | null = null;
    let end: Point2 = [width / 2, height / 2];
    const cleanup = () => {
      cancelPicker = null;
      shade.remove();
    };
    cancelPicker = cleanup;
    function preview(point: Point2) {
      end = [clamp(point[0], 0, width), clamp(point[1], 0, height)];
      const [x, y] = start ?? end;
      Object.assign(rect.style, {
        left: left + Math.min(x, end[0]) + "px", top: top + Math.min(y, end[1]) + "px",
        width: Math.max(3, Math.abs(end[0] - x)) + "px", height: Math.max(3, Math.abs(end[1] - y)) + "px",
      });
      if (!rect.isConnected) shade.append(rect);
    }
    function finish() {
      cleanup();
      if (!start || Math.abs(end[0] - start[0]) < 24 || Math.abs(end[1] - start[1]) < 24) return;
      const [x, y] = world([Math.min(start[0], end[0]), Math.min(start[1], end[1])], e.v);
      narration.setVisibleText(e.visibleText());
      narration.addArea({ x, y, w: Math.abs(start[0] - end[0]) / e.v.zoom, h: Math.abs(start[1] - end[1]) / e.v.zoom }, e.objects);
      refreshPlayback();
    }
    shade.onpointerdown = ev => {
      if (ev.button !== 0) return;
      ev.preventDefault();
      start = [clamp(ev.clientX - left, 0, width), clamp(ev.clientY - top, 0, height)];
      preview(start);
      shade.setPointerCapture(ev.pointerId);
    };
    shade.onpointermove = ev => {
      if (start && shade.hasPointerCapture(ev.pointerId)) preview([ev.clientX - left, ev.clientY - top]);
    };
    shade.onpointercancel = cleanup;
    shade.onpointerup = ev => {
      if (!start || ev.button) return;
      preview([ev.clientX - left, ev.clientY - top]);
      finish();
    };
    shade.tabIndex = -1;
    shade.onkeydown = ev => {
      ev.preventDefault();
      ev.stopPropagation();
      if (ev.key === "Escape") cleanup();
      if (ev.key === "Enter" || ev.key === " ") {
        if (start) finish();
        else { start = end; preview(end); }
      }
      const step = ev.shiftKey ? 10 : 1;
      if (ev.key.startsWith("Arrow")) preview([
        end[0] + step * (+(ev.key === "ArrowRight") - +(ev.key === "ArrowLeft")),
        end[1] + step * (+(ev.key === "ArrowDown") - +(ev.key === "ArrowUp")),
      ]);
    };
    container.append(shade);
    shade.focus();
  }

  function stopNarrationTimer(): void {
    cancelAnimationFrame(narrationTimer);
    narrationTimer = 0;
  }

  function applyNarrationProjection(): void {
    if (e.ids.length) {
      const visible = new Set(e.visibleObjects.map(o => o.id));
      const ids = e.ids.filter(id => visible.has(id));
      if (ids.length !== e.ids.length) {
        e.ids = ids;
        selectionBar();
      }
    }
    e.paint(e.objects, true);
  }

  function syncNarrationTimer(): void {
    stopNarrationTimer();
    if (!narration.snapshot().playing || e.contentHidden) return;
    let previous = performance.now();
    const tick = (now: number) => {
      const elapsed = Math.min(100, now - previous);
      previous = now;
      if (!e.drag && !e.editing && !cancelPicker && !container.inert && !document.hidden && !document.querySelector("dialog[open]")) {
        const next = narration.tick(elapsed);
        applyNarrationProjection();
        const count = narrationBar.querySelector(".wb-narration-count");
        const label = next.step + " / " + next.steps.length;
        if (count && count.textContent !== label) count.textContent = label;
        if (!next.playing) {
          narrationTimer = 0;
          renderNarrationBar();
          return;
        }
      }
      narrationTimer = requestAnimationFrame(tick);
    };
    narrationTimer = requestAnimationFrame(tick);
  }

  function refreshPlayback(): void {
    applyNarrationProjection();
    renderNarrationBar();
  }

  function renderNarrationBar(): void {
    const st = narration.snapshot();
    const shown = st.active && !barHidden && !e.contentHidden;
    frames.render(shown && st.scope === "areas" ? st.areas : [], e.v);
    if (st.playing && !e.contentHidden) {
      if (!narrationTimer) syncNarrationTimer();
    } else stopNarrationTimer();
    if (!shown) {
      cancelPicker?.();
      hidePanel(narrationBar);
      return;
    }
    const entering = narrationBar.hidden;
    const resize = barMotion(narrationBar);
    const focusIndex = Array.from(narrationBar.children).indexOf(document.activeElement!);
    const step = (delta: number) => {
      narration.setPlaying(false);
      narration.advance(delta);
      refreshPlayback();
    };
    const back = button(t("Previous step", "Paso anterior"), SkipBack, () => step(-1));
    const next = button(t("Next step", "Siguiente paso"), SkipForward, () => step(1));
    const play = button(st.playing ? t("Pause", "Pausar") : t("Play", "Reproducir"), st.playing ? Pause : Play, () => {
      narration.setPlaying(!st.playing);
      refreshPlayback();
    });
    const restart = button(t("Restart", "Reiniciar"), RefreshCcw, () => {
      narration.restart();
      refreshPlayback();
    });
    const loop = button(t("Loop", "Bucle"), Repeat, () => {
      narration.setLoop(!st.loop);
      persist({ playback: { loop: !st.loop, speed: st.speed } });
      renderNarrationBar();
    });
    loop.classList.toggle("active", st.loop);
    loop.setAttribute("aria-pressed", String(st.loop));
    const speed = button(String(st.speed).replace(".", t(".", ",")) + "×", Gauge, () => {
      const speeds = [0.5, 0.75, 1, 1.5, 2];
      const value = speeds[(speeds.indexOf(st.speed) + 1) % speeds.length];
      narration.setSpeed(value);
      persist({ playback: { loop: st.loop, speed: value } });
      renderNarrationBar();
    }, true);
    speed.title = t("Playback speed", "Velocidad");
    const choices = (["all", "selection", "areas"] as const).map(scope => {
      const label = { all: t("All", "Todo"), selection: t("Selection", "Selección"), areas: t("Areas", "Áreas") }[scope];
      const icon = { all: Layers2, selection: Lasso, areas: Scan }[scope];
      const b = button(label, icon, () => {
        if (scope === "selection" && e.ids.length) narratedSelection = e.ids.slice();
        narration.setScope(scope, e.objects, narratedSelection);
        refreshPlayback();
        if (scope === "areas" && !st.areas.length) startPickingNarrationArea();
      });
      b.disabled = scope === "selection" && !e.ids.length && !narratedSelection.length;
      b.setAttribute("aria-pressed", String(st.scope === scope));
      b.classList.toggle("active", st.scope === scope);
      return segment(b, "scope");
    });
    const areaButtons: HTMLElement[] = [];
    if (st.scope === "areas") {
      areaButtons.push(button(t("Add area", "Añadir área"), Plus, startPickingNarrationArea));
      if (st.areas.length) areaButtons.push(button(t("Clear areas", "Vaciar áreas"), Trash2, () => {
        narration.clearAreas(e.objects, []);
        refreshPlayback();
      }));
    }
    narrationBar.replaceChildren(
      ...choices, ...areaButtons, divider(),
      ...(st.steps.length ? [restart, back, play, next,
        el("span", st.step + " / " + st.steps.length, "wb-narration-count"), divider()] : []),
      loop, speed,
      button(t("Exit narration", "Salir de narración"), X, () => run("narrate")),
    );
    addPanelGrip(narrationBar, t("Move panel", "Mover panel"));
    showPanel(narrationBar);
    if (narrationBar.style.top) place(narrationBar, narrationBar.offsetLeft, narrationBar.offsetTop);
    for (const b of narrationBar.querySelectorAll("button:not(.wb-panel-grip)")) hint(b as HTMLElement);
    if (entering) revealOptions(narrationBar);
    if (focusIndex >= 0) (narrationBar.children[focusIndex] as HTMLElement)?.focus({ preventScroll: true });
    resize?.();
  }

  const extrasApi: ExtrasApi = {
    gallery: createGallery(transparent ? undefined : hooks.galleryStore),
    toast,
    zoom: () => e.v.zoom,
    selection: () => e.selected,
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

  function onBoard(event: Event): boolean {
    const target = event.target as HTMLElement | null;
    return (
      !event.defaultPrevented &&
      !e.drag &&
      !e.editing &&
      !document.querySelector("dialog[open]") &&
      !target?.closest?.("input,textarea,select,[contenteditable=true]")
    );
  }

  function copySelection(cut: boolean, data?: DataTransfer | null): void {
    clip = e.selected;
    const label = `${t("Board", "Pizarra")} · ${clip.length === 1 ? cmdLabel(clip[0].type) : `${clip.length} ${t("objects", "objetos")}`}`;
    clipLabel = label;
    if (data) data.setData("text/plain", label);
    else navigator.clipboard?.writeText?.(label).catch(() => toast(t("Copied locally", "Selección copiada en esta ventana")));
    if (cut) e.remove();
    toast(t("Selection copied", "Selección copiada"));
  }

  async function pasteBoard(data: DataTransfer | null, location?: Point2 | null): Promise<void> {
    const doc = e.log;
    close();
    try {
      const incoming = data ? pastedFiles(data) : [];
      const boards = incoming.filter(file => /\.lwboard$/i.test(file.name));
      if (boards.length > 1) {
        toast(t("Paste one board at a time.", "Pega una sola pizarra a la vez."));
        return;
      }
      if (boards.length && hooks.onImportLwboardBytes) {
        try {
          await hooks.onImportLwboardBytes(await readBoardFile(boards[0]));
        } catch {
          toast(boardImportMessage(t));
        }
        return;
      }
      const { image, text } = data
        ? { image: pastedImage(data, incoming), text: data.getData("text/plain") }
        : await readClipboard();
      if (doc !== e.log) return;
      if (image) {
        const entry = await decodeImage(image, extrasApi);
        if (entry && doc === e.log && !e.drag && !e.editing && !document.querySelector("dialog[open]")) {
          extrasApi.insertImage(entry.src, entry.w, entry.h, location ?? undefined, entry.animated);
        }
      } else if (doc === e.log) {
        const glyphs = emojis(text ?? "");
        if (glyphs.length) {
          extrasApi.insertEmoji(glyphs, location ?? undefined);
          return;
        }
        if (clip.length && !incoming.length && (!text || text === clipLabel)) {
          e.paste(clip, undefined, location ?? undefined);
        } else {
          toast(t("No compatible content in clipboard.", "No hay contenido compatible en el portapapeles."));
        }
      }
    } catch (error) {
      toast(
        error instanceof Error && error.message
          ? error.message
          : t("Press ⌘V on the canvas to paste", "Usa ⌘V sobre el lienzo para pegar"),
      );
    }
  }

  function run(k: string, b?: HTMLElement | DOMRect | null): void {
    const old = popup;
    const location = menuPoint;
    close();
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
      toast(t("Select an object", "Selecciona un objeto"));
      return;
    }

    switch (k) {
      case "more": {
        const moreAnchor =
          transparent && (!b || (b instanceof HTMLElement && b.id === "tools"))
            ? (hooks.screenTopAnchor?.("more") ?? new DOMRect(Math.round(window.innerWidth / 2), 52, 34, 46))
            : b;
        show(k, moreAnchor, () => {
          heading(t("Tools", "Herramientas"));
          const strip = el("div", null, "chips");
          for (const key of availableTools) {
            if (
              (transparent && key === "laser") || key === "focus" ||
              (!tools.querySelector(`[data-command=${key}]`) &&
                (quick.hidden || !quick.querySelector(`[data-command=${key}]`)))
            ) {
              strip.append(btn(key));
            }
          }
          menu.append(strip, el("hr"));
          const moreIds = transparent
            ? ["paste", "hide", "bar", "narrate", "clear", "finish"]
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
          heading(t("Paper", "Fondo"));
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
            ["plain", t("Plain", "Liso"), Square],
            ["dots", t("Dots", "Puntos"), Grid2X2],
            ["grid", t("Grid", "Cuadrícula"), Grid3X3],
          ];
          for (const [id, label, iconDef] of patternSpecs) {
            addChoice(patterns, label, iconDef, { pattern: id }, paperState.pattern === id);
          }
          const shadeSpecs: [string, string][] = [
            [PAPER_COLORS[0], t("White", "Blanco")],
            [PAPER_COLORS[1], t("Cream", "Amarillo")],
            [PAPER_COLORS[2], t("Dark", "Negro")],
          ];
          for (const [color, label] of shadeSpecs) {
            addChoice(shades, label, null, { color }, paperState.color === color);
          }
          menu.append(patterns, shades);
          colors(
            t("Custom", "Personalizado"),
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
              t("Reset", "Restablecer"),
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
          stopNarrationTimer();
          narration.exit();
          e.paint();
        } else {
          if (!e.objects.length) {
            toast(t("Draw something before starting Narration", "Dibuja algo antes de iniciar la Narración"));
            return;
          }
          collapseQuick();
          resetPanel(narrationBar);
          narrationBar.removeAttribute("style");
          narratedSelection = e.ids.slice();
          const playback = readPreferences().playback;
          if (typeof playback?.loop === "boolean") narration.setLoop(playback.loop);
          if (playback?.speed) narration.setSpeed(playback.speed);
          narration.setVisibleText(e.visibleText());
          narration.enter(e.objects, narratedSelection);
          applyNarrationProjection();
          syncNarrationTimer();
        }
        changed();
        break;
      }
      case "clear":
        if (e.objects.length) {
          ask(
            transparent
              ? t("Clear all annotations on this screen?", "¿Vaciar todas las anotaciones de esta pantalla?")
              : t("Clear the entire board, including outside the view?", "¿Vaciar toda la pizarra, incluso fuera de la vista?"),
            null,
            () => {
              e.select();
              e.commit([]);
            },
            t("Clear", "Vaciar"),
          );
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
            toast(boardImportMessage(t));
          }
        };
        picker.click();
        break;
      }
      case "export":
        if (transparent) hooks.onScreenCapture?.();
        else show(k, b, exportPanel);
        break;
      case "capture":
        void captureSelectionOrBoard("selection");
        break;
      case "actions":
        show(k, b, actionMenu);
        break;
      case "copy":
      case "cut":
        copySelection(k === "cut");
        break;
      case "paste":
        void pasteBoard(null, location);
        break;
      case "group":
      case "ungroup":
        e.group(k);
        break;
      case "duplicate":
        e.paste(selected, 22 / e.v.zoom);
        break;
      case "lock":
        e.patch({ locked: !selected.some(item => item.locked) }, true);
        break;
      case "delete":
        e.remove();
        break;
      case "label":
        if (o && (o.type === "shape" || o.type === "text" || o.type === "note")) write(o);
        else toast(t("Select text or a shape", "Selecciona texto o una figura"));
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
        if (clip[0]?.type === "text" && selected.every(item => item.type === "text")) {
          keys.push("borderWidth", "borderColor", "borderDash");
        }
        const patch = Object.fromEntries(
          Object.entries((clip[0] ?? {}) as Record<string, unknown>).filter(([key]) => keys.includes(key)),
        );
        e.patch(patch);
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
          heading(t("Transform", "Transformar"));
          const start = bounds(selected, e.objects);
          if (!start) return;
          const to: Box = { ...start };
          let angle = 0;
          const fields: [keyof Box, string][] = [
            ["x", "X"],
            ["y", "Y"],
            ["w", t("Width", "Ancho")],
            ["h", t("Height", "Alto")],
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
          number(t("Rotate (°)", "Girar (°)"), 0, -360, 360, 1, v => {
            angle = v;
          });
          menu.append(
            button(
              t("Apply", "Aplicar"),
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
        void transcribe(selected);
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
        else toast(t("No closed shape recognized", "No se reconoció una figura cerrada"));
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

  const onCopy = (event: ClipboardEvent) => {
    if (!onBoard(event) || !e.selected.length) return;
    event.preventDefault();
    copySelection(false, event.clipboardData);
  };
  const onCut = (event: ClipboardEvent) => {
    if (!onBoard(event) || !e.selected.length) return;
    event.preventDefault();
    copySelection(true, event.clipboardData);
  };
  const onPaste = (event: ClipboardEvent) => {
    if (!onBoard(event) || !event.clipboardData) return;
    event.preventDefault();
    void pasteBoard(event.clipboardData);
  };
  const onOutsidePointer = (ev: PointerEvent) => {
    const target = ev.target as HTMLElement | null;
    if (!target || menu.contains(target) || target.closest(".wb-glass")) return;
    if (!menu.hidden) close();
  };
  const onResize = () => {
    if (!narrationBar.hidden && narrationBar.style.top) place(narrationBar, narrationBar.offsetLeft, narrationBar.offsetTop);
    if (tools.style.transform === "none") moveBar(tools.offsetLeft, tools.offsetTop);
    else alignQuick();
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

  document.addEventListener("copy", onCopy);
  document.addEventListener("cut", onCut);
  document.addEventListener("paste", onPaste);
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
      return false;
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
    loadDocument(doc: Partial<BoardDocument>) {
      stopNarrationTimer();
      narration.exit();
      e.reset(doc);
      e.paint();
    },
    async renderMarksPng(box: Box, scale = 2): Promise<Uint8Array> {
      return rasterPngBytes({ ...e.log.state, objects: narration.project(e.objects) }, box, scale, { includePaper: false, anchorScene: e.objects });
    },
    async renderPreviewPng(): Promise<Uint8Array | null> {
      const content = bounds(e.objects);
      const target: Box = content
        ? (() => {
            const pad = Math.max(36, Math.min(90, Math.max(content.w, content.h) * 0.14));
            let w = Math.max(320, content.w + pad * 2);
            let h = Math.max(200, content.h + pad * 2);
            const ratio = 16 / 10;
            if (w / h > ratio) h = w / ratio;
            else w = h * ratio;
            const cx = content.x + content.w / 2;
            const cy = content.y + content.h / 2;
            return { x: cx - w / 2, y: cy - h / 2, w, h };
          })()
        : { x: 0, y: 0, w: 640, h: 400 };
      try {
        const scale = Math.max(0.25, Math.min(1.2, 480 / Math.max(target.w, 1)));
        return await rasterPngBytes(e.log.state, target, scale, { includePaper: true });
      } catch {
        return null;
      }
    },
    triggerExportPng(anchor) {
      run("export", anchor);
    },
    syncControls() {
      lastReportedUiKey = "";
      changed();
    },
    destroy() {
      dismissHint();
      stopNarrationTimer();
      cancelPicker?.();
      frames.destroy();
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
      document.removeEventListener("copy", onCopy);
      document.removeEventListener("cut", onCut);
      document.removeEventListener("paste", onPaste);
      document.removeEventListener("pointerdown", onOutsidePointer);
      window.removeEventListener("resize", onResize);
      window.removeEventListener("storage", onControlStorage);
    },
  };
}
