/**
 * Core Whiteboard document, object, tool, and viewport types.
 *
 * Kept strictly platform-free and isolated from other Lazy Worker features.
 * Every persisted/live object carries a monotonic `createdSeq` separate from
 * z-order so Stage 6 Narration plays surviving objects in true creation order.
 */

export type Point2 = [number, number];
export type StrokePoint = [number, number] | [number, number, number] | [number, number, number, number];

export type Box = {
  x: number;
  y: number;
  w: number;
  h: number;
};

export type RotatedBox = Box & {
  angle: number;
};

export type Viewport = {
  x: number;
  y: number;
  zoom: number;
};

export type PaperPattern = "plain" | "dots" | "grid";

export type PaperStyle = {
  color: string;
  pattern: PaperPattern;
};

export type ShapeKind = "rect" | "round" | "ellipse" | "diamond" | "triangle" | "star" | "line";
export type ArrowPathKind = "straight" | "curve" | "elbow" | "free";
export type ArrowTipKind = "none" | "open" | "filled" | "dot";
export type StrokeDash = "solid" | "dash" | "dot";
export type TextAlign = "left" | "center" | "right";
export type ListKind = "none" | "bullet" | "number";

export type AnchorRef = {
  id: string;
  edge: number;
  t: number;
};

export type BaseObject = {
  id: string;
  /** Stable creation sequence, never mutated by z-order, edits, or moves. */
  createdSeq: number;
  /** Playback projection only. Never assigned to a document object. */
  narrationProgress?: number;
  groupId?: string;
  locked?: boolean;
  link?: string;
  colorPaper?: string;
  textPaper?: string;
};

export type InkObject = BaseObject & {
  type: "pen" | "pencil" | "highlight" | "tape";
  points: StrokePoint[];
  color: string;
  width: number;
  opacity?: number;
  stability?: number;
  straight?: boolean;
  revealed?: boolean;
  frameAngle?: number;
};

export type ShapeObject = BaseObject & {
  type: "shape";
  shape: ShapeKind;
  x: number;
  y: number;
  w: number;
  h: number;
  angle: number;
  color: string;
  fill: string;
  width: number;
  filled: boolean;
  fillOpacity: number;
  radius: number;
  dash: StrokeDash;
  rawPoints?: StrokePoint[];
  text?: string;
  font?: string;
  size?: number;
  textColor?: string;
  align?: TextAlign;
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  strike?: boolean;
  lineHeight?: number;
  list?: ListKind;
  language?: string;
  marks?: number[];
};

export type ArrowObject = BaseObject & {
  type: "arrow";
  path: ArrowPathKind;
  points: StrokePoint[];
  color: string;
  width: number;
  headStart: ArrowTipKind;
  headEnd: ArrowTipKind;
  radius: number;
  dash: StrokeDash;
  start?: AnchorRef | null;
  end?: AnchorRef | null;
  bend?: Point2 | null;
  elbowPoints?: Point2[];
  frameAngle?: number;
};

export type TextObject = BaseObject & {
  type: "text";
  x: number;
  y: number;
  w: number;
  h: number;
  angle: number;
  text: string;
  font?: string;
  size: number;
  textColor: string;
  fill: string;
  align?: TextAlign;
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  strike?: boolean;
  lineHeight?: number;
  list?: ListKind;
  borderWidth?: number;
  borderColor?: string;
  borderDash?: StrokeDash;
  language?: string;
  marks?: number[];
};

export type NoteObject = BaseObject & {
  type: "note";
  x: number;
  y: number;
  w: number;
  h: number;
  angle: number;
  fill: string;
  text: string;
  font?: string;
  size: number;
  textColor: string;
  align?: TextAlign;
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  strike?: boolean;
  lineHeight?: number;
  list?: ListKind;
  language?: string;
  marks?: number[];
};

export type ImageObject = BaseObject & {
  type: "image";
  x: number;
  y: number;
  w: number;
  h: number;
  angle: number;
  /** Asset URI (`board-asset://...` or static `'self'` sticker path). */
  src: string;
  /** Optional opaque asset identifier in native encrypted storage. */
  assetId?: string;
  animated?: boolean;
};

export type EmojiObject = BaseObject & {
  type: "emoji";
  x: number;
  y: number;
  w: number;
  h: number;
  angle: number;
  glyph: string;
};

export type BoardObject =
  | InkObject
  | ShapeObject
  | ArrowObject
  | TextObject
  | NoteObject
  | ImageObject
  | EmojiObject;

export type BoardState = {
  objects: BoardObject[];
  paper: PaperStyle;
};

export type BoardDocument = BoardState & {
  name: string;
  viewport: Viewport;
  /** Drawable CSS size used to preserve the center when reopening in a different window. */
  viewportSize?: Point2;
  nextCreatedSeq: number;
};

export type EditorTool =
  | "select"
  | "pan"
  | "pen"
  | "pencil"
  | "highlight"
  | "tape"
  | "shape"
  | "arrow"
  | "text"
  | "note"
  | "eraser"
  | "laser"
  | "focus";

export type ToolStyles = {
  pen: { color: string; width: number };
  pencil: { color: string; width: number; stability: number };
  highlight: { color: string; width: number; opacity: number; stability: number; straight: boolean };
  tape: { color: string; width: number; straight: boolean };
  shape: {
    shape: ShapeKind;
    color: string;
    fill: string;
    width: number;
    filled: boolean;
    fillOpacity: number;
    radius: number;
    dash: StrokeDash;
  };
  arrow: {
    path: ArrowPathKind;
    color: string;
    width: number;
    headStart: ArrowTipKind;
    headEnd: ArrowTipKind;
    radius: number;
    dash: StrokeDash;
  };
  text: {
    textColor: string;
    fill: string;
    size: number;
    borderWidth: number;
    borderColor: string;
    borderDash: StrokeDash;
  };
  note: { fill: string; size: number; textColor: string };
  eraser: { size: number; partial: boolean; sizes: [number, number, number]; slot: 0 | 1 | 2 };
  select: { free: boolean };
  pan: { clickSelect: boolean };
  laser: { color: string; line: boolean; fixed: boolean; onPress: boolean; duration: number };
  focus: { radius: number; dim: number; laser: boolean };
};

export type EditorPrefs = {
  hold: boolean;
  fill: boolean;
};

export const INK_TYPES: ReadonlySet<BoardObject["type"]> = new Set(["pen", "pencil", "highlight", "tape"]);

export function isInkObject(o: BoardObject): o is InkObject {
  return INK_TYPES.has(o.type);
}

export function isBoxObject(o: BoardObject): o is ShapeObject | TextObject | NoteObject | ImageObject | EmojiObject {
  return !("points" in o);
}

export function hasTextFields(o: BoardObject): o is ShapeObject | TextObject | NoteObject {
  return o.type === "shape" || o.type === "text" || o.type === "note";
}
