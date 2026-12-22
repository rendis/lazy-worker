/** The commands of the board with their words, icons and keys, and the palettes, sizes and labels its bars share. */
import {
  ArrowUpRight,
  BringToFront,
  Camera,
  Circle,
  Clapperboard,
  ClipboardPaste,
  Copy,
  CopyPlus,
  createElement,
  Diamond,
  Download,
  Ellipsis,
  Eraser,
  EyeOff,
  Focus,
  FolderOpen,
  Grid2X2,
  Group,
  Hand,
  Highlighter,
  Keyboard,
  Layers2,
  Lock,
  Maximize2,
  MousePointer2,
  Move,
  PaintBucket,
  PaintRoller,
  PanelTopClose,
  Pencil,
  PenTool,
  Image as Picture,
  RectangleHorizontal,
  Redo2,
  RefreshCcw,
  Ruler,
  Scan,
  Scissors,
  SendToBack,
  Shapes,
  SlidersHorizontal,
  Square,
  Star,
  Sticker,
  StickyNote,
  Sun,
  TextCursorInput,
  Trash2,
  Triangle,
  Type,
  Undo2,
  Ungroup,
  X,
} from "lucide";
import type { Message } from "../../i18n/messages";
import { shownKeys } from "../keys";
import { tr } from "../words";
import { colorName } from "./contrast";
import { svg } from "./geometry";
import type { ArrowTipKind, EditorTool, ShapeKind, StrokeDash } from "./types";

export type LucideNode = Parameters<typeof createElement>[0];

export const LASER_POINTER_ICON: LucideNode = [
  ["path", { d: "M3 17 11 9l4 4-8 8a1.5 1.5 0 0 1-2 0l-2-2a1.5 1.5 0 0 1 0-2ZM9 11l4 4" }],
  ["path", { d: "M13 11l6-6", stroke: "#ff4958", "stroke-width": "2.2" }],
  ["circle", { cx: "20", cy: "4", r: "2.6", fill: "#ff4958", stroke: "none" }],
  ["path", { d: "M13 3h2M21 9v2", stroke: "#ff4958" }],
];

export const THICKNESS_ICON: LucideNode = [
  ["path", { d: "M3 5H21", "stroke-width": "1" }],
  ["path", { d: "M3 11H21", "stroke-width": "2.5" }],
  ["path", { d: "M3 18H21", "stroke-width": "4.5" }],
];

export const RADIUS_ICON: LucideNode = [
  ["path", { d: "M3 5h7a9 9 0 0 1 9 9v7" }],
  ["path", { d: "M13 5h6v6", "stroke-dasharray": "1 3" }],
];

export function tipIcon(start: ArrowTipKind, end: ArrowTipKind): LucideNode {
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

export const strokeIcon = (dash: StrokeDash): LucideNode => [
  ["path", { d: "M2 12H22", "stroke-dasharray": { solid: "none", dash: "5 3", dot: "0.1 4.9" }[dash] }],
];

export function widthSample(w: number): SVGElement {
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

type CommandSpec = { label: Message; icon: LucideNode; key?: string };

export const COMMANDS: Record<string, CommandSpec> = {
  select: { label: "wbToolSelect", icon: MousePointer2, key: "V" },
  pan: { label: "wbToolHand", icon: Hand, key: "M" },
  pen: { label: "wbToolPen", icon: PenTool, key: "P" },
  pencil: { label: "wbToolPencil", icon: Pencil, key: "D" },
  highlight: { label: "wbToolHighlighter", icon: Highlighter, key: "H" },
  tape: { label: "wbToolTape", icon: PaintRoller, key: "K" },
  shape: { label: "wbToolShapes", icon: Shapes, key: "G" },
  arrow: { label: "wbToolArrow", icon: ArrowUpRight, key: "A" },
  text: { label: "wbToolText", icon: Type, key: "T" },
  note: { label: "wbToolNote", icon: StickyNote, key: "N" },
  image: { label: "wbImage", icon: Picture },
  elements: { label: "wbToolElements", icon: Sticker },
  eraser: { label: "wbToolEraser", icon: Eraser, key: "E" },
  laser: { label: "wbToolLaser", icon: LASER_POINTER_ICON, key: "L" },
  focus: { label: "wbToolFocus", icon: Sun, key: "F" },
  ruler: { label: "wbRuler", icon: Ruler, key: "R" },
  float: { label: "wbFloatingWindow", icon: Maximize2, key: "⇧ ↵" },
  import: { label: "wbImport", icon: FolderOpen, key: "⌘ O" },
  keyboardCanvas: { label: "wbKeyboardDrawing", icon: Keyboard, key: "F6" },
  export: { label: "wbExportPng", icon: Download, key: "⌘ E" },
  undo: { label: "wbUndo", icon: Undo2, key: "⌘ Z" },
  redo: { label: "wbRedo", icon: Redo2, key: "⌘ ⇧ Z" },
  paper: { label: "wbPaper", icon: Grid2X2 },
  more: { label: "wbMoreTools", icon: Ellipsis },
  style: { label: "wbStyle", icon: SlidersHorizontal, key: "C" },
  hide: { label: "wbHideContent", icon: EyeOff, key: "I" },
  bar: { label: "wbToggleBar", icon: PanelTopClose, key: "⇧ B" },
  keys: { label: "wbActionsShortcuts", icon: Keyboard, key: "?" },
  clear: { label: "wbClearAll", icon: Trash2 },
  fit: { label: "wbFitContent", icon: Scan, key: "0" },
  origin: { label: "wbBackToOrigin", icon: Focus },
  copy: { label: "copy", icon: Copy, key: "⌘ C" },
  paste: { label: "wbPaste", icon: ClipboardPaste, key: "⌘ V" },
  cut: { label: "wbCut", icon: Scissors, key: "⌘ X" },
  group: { label: "wbGroup", icon: Group, key: "⌘ G" },
  ungroup: { label: "wbUngroup", icon: Ungroup, key: "⇧ ⌘ G" },
  duplicate: { label: "wbDuplicate", icon: CopyPlus, key: "⌘ D" },
  delete: { label: "remove", icon: Trash2, key: "⌫" },
  lock: { label: "wbLock", icon: Lock },
  front: { label: "wbBringToFront", icon: BringToFront },
  backward: { label: "wbSendBackward", icon: Layers2 },
  back: { label: "wbSendToBack", icon: SendToBack },
  create: { label: "wbElementSave", icon: Sticker },
  capture: { label: "wbCaptureSelection", icon: Camera },
  transcribe: { label: "wbConvertToText", icon: Type },
  convert: { label: "wbConvert", icon: RefreshCcw },
  label: { label: "wbEditText", icon: TextCursorInput },
  position: { label: "wbPosition", icon: Move },
  apply: { label: "wbPasteStyle", icon: PaintBucket },
  actions: { label: "wbObjectActions", icon: Ellipsis },
  narrate: { label: "wbNarration", icon: Clapperboard },
  finish: { label: "wbDone", icon: X, key: "⌘ W" },
};
for (const command of Object.values(COMMANDS)) if (command.key) command.key = shownKeys(command.key);

export const PALETTE = ["#222523", "#d52e36", "#ffdf35", "#11816c", "#1674ce", "#ffffff"] as const;
export const PAPER_COLORS = ["#ffffff", "#f9f8ed", "#3b3b3b"] as const;
const NOTE_COLORS = ["#ffc2df", "#ffd09c", "#ffea83", "#b3ebc2", "#a7d9ff", "#dcc5ff"] as const;
export const LASER_PALETTE = ["#ff313c", "#0dbe80", "#1674ce", "#ffdf35"] as const;
export const WRITING_TOOLS: readonly EditorTool[] = ["pen", "pencil", "highlight", "tape"];
export const PIN_LIMIT = 4;

export const QUICK_COLORS: Record<string, readonly string[]> = {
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

export const SIZE_PRESETS: Record<string, readonly number[]> = {
  pen: [1, 2.4, 5],
  pencil: [1, 2, 4],
  highlight: [9, 17, 30],
  tape: [14, 26, 38],
  shape: [1, 1.7, 4],
  arrow: [1, 1.7, 4],
  focus: [80, 130, 240],
};

export const SHAPE_SPECS: { id: ShapeKind; label: Message; icon: LucideNode }[] = [
  { id: "rect", label: "wbShapeRectangle", icon: Square },
  { id: "round", label: "wbShapeRounded", icon: RectangleHorizontal },
  { id: "ellipse", label: "wbShapeEllipse", icon: Circle },
  { id: "diamond", label: "wbShapeDiamond", icon: Diamond },
  { id: "triangle", label: "wbShapeTriangle", icon: Triangle },
  { id: "star", label: "wbShapeStar", icon: Star },
];

export const ACTION_SET = [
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

export function presetsFor(type: string): readonly string[] {
  if (type === "laser") return LASER_PALETTE;
  if (type === "note") return NOTE_COLORS;
  if (type === "pencil" || type === "highlight" || type === "tape") return QUICK_COLORS[type];
  return PALETTE;
}

export const cmdLabel = (k: string): string => {
  const spec = COMMANDS[k];
  return spec ? tr(spec.label) : k;
};

export const colorLabel = (hex: string): string => `${tr(colorName(hex))} · ${hex}`;

export const tipLabel = (kind: ArrowTipKind): string =>
  ({
    none: tr("wbTipNone"),
    open: tr("wbTipOpen"),
    filled: tr("wbTipFilled"),
    dot: tr("wbDot"),
  })[kind];

export const strokeLabel = (dash: StrokeDash): string =>
  ({
    solid: tr("wbLineSolid"),
    dash: tr("wbLineDashed"),
    dot: tr("wbLineDotted"),
  })[dash];
