/**
 * Shared SVG Whiteboard Editor.
 * Mounts one Editor per SVG root (one for the infinite Board window, one per
 * Screen display overlay). Enforces transparent Screen boundaries, monotonic
 * `createdSeq` for Stage 6 Narration, and stroke-active callbacks for native
 * multi-display focus locking.
 */
import { tr } from "../words";
import { inkOutline, recognize } from "./brush";
import { handleCursor } from "./cursors";
import { client, history, overlaps, paper, visual, world, zoomAt, type HistoryStack } from "./drawing";
import {
  anchor,
  anchorPoint,
  anchorTarget,
  bendPoint,
  distance,
  editElbow,
  elbowVertices,
  needsAnchorFrame,
  reanchor,
  resizeViewport,
  rotate,
  route,
  routeTween,
  svg,
} from "./geometry";
import { animateStyle } from "./geometry-motion";
import { showDegrees } from "./rotation";
import {
  boxCorners,
  bounds,
  canErase,
  erase,
  groupCommand,
  hit,
  insidePolygon,
  lasso,
  selectionFrame,
  selectionIds,
  transform,
  type TextLineBox,
} from "./selection";
import { growText } from "./writing";
import {
  INK_TYPES,
  type AnchorRef,
  type ArrowObject,
  type BoardDocument,
  type BoardObject,
  type BoardState,
  type Box,
  type EditorPrefs,
  type EditorTool,
  type InkObject,
  type NoteObject,
  type PaperStyle,
  type Point2,
  type RotatedBox,
  type ShapeKind,
  type ShapeObject,
  type StrokePoint,
  type TextObject,
  type ToolStyles,
  type Viewport,
} from "./types";

// Changing one of these can leave a text box too short for its lines.
const TEXT_LAYOUT = ["text", "size", "font", "bold", "italic", "lineHeight", "list", "language"];
/** Presses closer together than this extend the previous undo step. */
const MERGE_MS = 1000;

const samePaper = (a: PaperStyle, b: PaperStyle): boolean => a.color === b.color && a.pattern === b.pattern;

export const uid = (): string => crypto.randomUUID();

export const defaultStyles = (): ToolStyles => ({
  pen: { color: "#d52e36", width: 2.4 },
  pencil: { color: "#41413e", width: 2, stability: 0.4 },
  highlight: { color: "#fff100", width: 17, opacity: 0.38, stability: 0.38, straight: false },
  tape: { color: "#fa5967", width: 26, straight: true },
  shape: {
    shape: "rect",
    color: "#222523",
    fill: "#222523",
    width: 1.7,
    filled: true,
    fillOpacity: 0.1,
    radius: 9,
    dash: "solid",
  },
  arrow: {
    path: "straight",
    color: "#222523",
    width: 1.7,
    headStart: "none",
    headEnd: "open",
    radius: 12,
    dash: "solid",
  },
  text: {
    textColor: "#272923",
    fill: "none",
    size: 20,
    borderWidth: 0,
    borderColor: "#222523",
    borderDash: "solid",
  },
  note: { fill: "#ffea83", size: 18, textColor: "#272923" },
  eraser: { size: 8, partial: true, sizes: [8, 15, 34], slot: 0 },
  select: { free: false },
  pan: { clickSelect: true },
  laser: { color: "#ff313c", line: true, fixed: false, onPress: true, duration: 1.5 },
  focus: { radius: 130, dim: 0.58, laser: true },
});

const boxFromPoints = (p: Point2, q: Point2): Box => ({
  x: Math.min(p[0], q[0]),
  y: Math.min(p[1], q[1]),
  w: Math.abs(p[0] - q[0]),
  h: Math.abs(p[1] - q[1]),
});

export const outlineBox = (b: Box): Point2[] => [
  [b.x, b.y],
  [b.x + b.w, b.y],
  [b.x + b.w, b.y + b.h],
  [b.x, b.y + b.h],
];

export function extent(points: readonly StrokePoint[]): Box {
  let x = Infinity;
  let y = Infinity;
  let r = -Infinity;
  let b = -Infinity;
  for (const [i, j] of points) {
    x = Math.min(x, i);
    y = Math.min(y, j);
    r = Math.max(r, i);
    b = Math.max(b, j);
  }
  return { x, y, w: r - x, h: b - y };
}

export type EditorHooks = {
  transparent?: boolean;
  changed: () => void;
  /** Fires strictly when document contents or paper actually mutate (commit / undo / redo), never on pan/zoom/select/load. */
  onMutated?: () => void;
  onViewportChanged?: () => void;
  /** Optional scene projection (e.g. Narration active) applied on every standard paint so zoom/pan/click never clobbers it. */
  projectScene?: (objects: BoardObject[]) => BoardObject[];
  write: (item: ShapeObject | TextObject | NoteObject) => void;
  insertionCenter?: (w: number, h: number) => Point2;
  onStrokeActive?: (active: boolean) => void;
};

/** What an object last painted as. A connector also depends on the shapes it joins. */
type Painted = {
  start?: BoardObject;
  end?: BoardObject;
  box: Box | null;
  background?: string | null;
  /** Only while it is on the canvas, so memory follows the visible detail. */
  node?: SVGElement;
};

type DragState = {
  tool: EditorTool | "move" | "modify";
  origin: Point2;
  p: Point2;
  q?: Point2;
  points: StrokePoint[];
  /** Furthest distance from the origin in screen pixels. A closed loop still travels. */
  travel: number;
  /** Time of the first sample. Stored samples are relative to it. */
  began?: number;
  v: Viewport;
  handle?: string | null;
  id: string;
  createdSeq: number;
  b?: RotatedBox | Box | null;
  selectOnTap?: boolean;
  clickTarget?: BoardObject | null;
  editOnTap?: boolean;
  tape?: InkObject;
  start?: AnchorRef | null;
  item?: BoardObject;
  converted?: ShapeObject | null;
  rest?: Point2;
  scene?: BoardObject[];
  poly?: Point2[];
  groupAngle?: number;
  badge?: HTMLOutputElement;
};

export class Editor {
  readonly root: SVGSVGElement;
  readonly hooks: EditorHooks;
  readonly background: SVGElement;
  readonly layer: SVGElement;
  readonly transient: SVGElement;
  readonly laserLayer: SVGElement;
  readonly handles: SVGElement;
  readonly eraserRing: SVGElement;
  readonly anchorHints: { start: SVGElement; end: SVGElement };

  styles: ToolStyles = defaultStyles();
  prefs: EditorPrefs = { hold: true, fill: true };
  defaultPaper: PaperStyle = { color: "#f9f8ed", pattern: "dots" };
  name = "Untitled";
  log: HistoryStack<BoardState> = history<BoardState>({
    objects: [],
    paper: { color: "#f9f8ed", pattern: "dots" },
  });
  v: Viewport = { x: 0, y: 0, zoom: 1 };
  surfaceSize: Point2 = [0, 0];
  private viewportTimer = 0;
  private savedViewport = this.v;
  localOffset: Point2 = [0, 0];
  frame: Box | null = null;
  nextCreatedSeq = 1;

  groupAngle = 0;
  ids: string[] = [];
  contentHidden = false;
  tool: EditorTool = "pen";
  editing: string | null = null;
  drag: DragState | null = null;
  preview: SVGElement | null = null;
  pointer: Point2 | null = null;
  laserMarks: InkObject[] = [];
  laserEraser = false;
  displayRoute: Point2[] | null = null;
  cancelFit: (() => void) | null = null;

  private timer: number | undefined;
  private strokeActive = false;
  private readonly painted = new WeakMap<BoardObject, Painted>();
  private shown = new Set<Painted>();
  private frameRequest = 0;
  private viewDirty = false;
  private drawDrag: (() => void) | null = null;
  private merge: { key: string; time: number; state: BoardState } | null = null;

  constructor(root: SVGSVGElement, hooks: EditorHooks) {
    this.root = root;
    this.hooks = hooks;
    this.background = svg("g");
    this.layer = svg("g", { class: "wb-objects" });
    this.transient = svg("g");
    this.laserLayer = svg("g", {
      "data-laser": "fixed",
      fill: "none",
      "stroke-linecap": "round",
      "stroke-linejoin": "round",
      "pointer-events": "none",
    });
    this.handles = svg("g");
    this.eraserRing = svg("circle", { class: "wb-eraser-ring", "pointer-events": "none", display: "none" });
    const anchorHint = (end: "start" | "end") =>
      svg(
        "g",
        { class: "wb-anchor-hint", "data-end": end, opacity: 0, "pointer-events": "none" },
        svg("polygon", {
          fill: "none",
          stroke: "#0b9388",
          "stroke-width": 1.5,
          "stroke-dasharray": "3 4",
          "stroke-linecap": "round",
        }),
        svg("circle", { r: 10, fill: "#14b8a6", opacity: 0.2 }),
        svg("circle", { r: 4, fill: "#07847b", stroke: "#fff", "stroke-width": 1.5 }),
      );
    this.anchorHints = { start: anchorHint("start"), end: anchorHint("end") };
    root.replaceChildren(
      this.background,
      this.layer,
      this.transient,
      this.handles,
      this.anchorHints.start,
      this.anchorHints.end,
      this.eraserRing,
    );
    this.reset();
  }

  get transparent(): boolean {
    return Boolean(this.hooks.transparent);
  }

  allocSeq(): number {
    return this.nextCreatedSeq++;
  }

  private normalizeObjects(objects: BoardObject[]): BoardObject[] {
    let maxSeq = 0;
    for (const o of objects) {
      if (Number.isFinite(o.createdSeq) && o.createdSeq > maxSeq) maxSeq = o.createdSeq;
    }
    let next = Math.max(this.nextCreatedSeq, maxSeq + 1);
    const out = objects.map(o =>
      Number.isFinite(o.createdSeq) && o.createdSeq > 0 ? o : { ...o, createdSeq: next++ },
    );
    this.nextCreatedSeq = next;
    return out;
  }

  reset(doc?: Partial<BoardDocument>): void {
    this.cancel();
    this.name = doc?.name || tr("wbUntitled");
    this.nextCreatedSeq = Math.max(1, doc?.nextCreatedSeq ?? 1);
    const normalized = this.normalizeObjects(doc?.objects ?? []);
    this.log = history<BoardState>({
      objects: normalized,
      paper: doc?.paper || this.defaultPaper,
    });
    this.surfaceSize = [this.root.clientWidth, this.root.clientHeight];
    if (this.transparent) {
      this.v = {
        x: this.localOffset[0] === 0 ? 0 : -this.localOffset[0],
        y: this.localOffset[1] === 0 ? 0 : -this.localOffset[1],
        zoom: 1,
      };
    } else {
      const view = doc?.viewport || { x: 0, y: 0, zoom: 1 };
      this.v = resizeViewport(view, doc?.viewportSize, this.surfaceSize);
      if ((!this.surfaceSize[0] || !this.surfaceSize[1]) && doc?.viewportSize) {
        this.surfaceSize = doc.viewportSize;
      }
    }
    this.rememberViewport();
    this.clearLaser();
    this.transient.replaceChildren(this.laserLayer);
    this.groupAngle = 0;
    this.ids = [];
    this.contentHidden = false;
    if (this.transparent && this.tool === "pan") this.tool = "pen";
  }

  setLocalOffset(x: number, y: number): void {
    if (x === this.localOffset[0] && y === this.localOffset[1]) return;
    this.localOffset = [x, y];
    if (this.transparent) {
      this.v = { x: x === 0 ? 0 : -x, y: y === 0 ? 0 : -y, zoom: 1 };
      this.paint();
    }
  }

  get objects(): BoardObject[] {
    return this.log.state.objects;
  }

  get visibleObjects(): BoardObject[] {
    // Playback clones partially revealed objects. Edits always use the originals
    // so transient progress cannot leak into history, clipboard or autosave.
    const scene = this.objects;
    const projected = this.hooks.projectScene?.(scene) ?? scene;
    if (projected.length === scene.length) return scene;
    const ids = new Set(projected.map(o => o.id));
    return scene.filter(o => ids.has(o.id));
  }

  get selected(): BoardObject[] {
    return this.visibleObjects.filter(o => this.ids.includes(o.id));
  }

  get selectionFrame(): RotatedBox | null {
    return selectionFrame(this.selected, this.objects, this.groupAngle);
  }

  get doc(): BoardDocument {
    return {
      ...this.log.state,
      viewport: this.v,
      viewportSize: this.transparent ? undefined : this.surfaceSize,
      name: this.name,
      nextCreatedSeq: this.nextCreatedSeq,
    };
  }

  get frameRect(): Box {
    return this.frame || { x: 0, y: 0, w: this.root.clientWidth || 1, h: this.root.clientHeight || 1 };
  }

  get viewport(): Box {
    const { zoom, x, y } = this.v;
    const b = this.frameRect;
    return { x: (b.x - x) / zoom, y: (b.y - y) / zoom, w: b.w / zoom, h: b.h / zoom };
  }

  get center(): Point2 {
    const b = this.frameRect;
    return [b.x + b.w / 2, b.y + b.h / 2];
  }

  select(items: BoardObject[] = []): void {
    this.groupAngle = 0;
    this.ids = selectionIds(items, this.visibleObjects);
  }

  group(command: "group" | "ungroup" | null): void {
    const items = this.selected;
    if (!command || groupCommand(items) !== command) return;
    const groupId = command === "group" ? uid() : null;
    const members = new Set(items);
    this.commit(
      this.objects.map(o => {
        if (!members.has(o)) return o;
        const copy = { ...o };
        if (groupId) copy.groupId = groupId;
        else delete copy.groupId;
        return copy;
      }),
    );
  }

  use(tool: EditorTool): void {
    // Screen mode disables Board-only pan at the input boundary.
    if (this.transparent && tool === "pan") return;
    this.cancel();
    this.select();
    this.contentHidden = false;
    this.tool = tool;
    this.paint();
  }

  private rememberViewport(): void {
    window.clearTimeout(this.viewportTimer);
    this.savedViewport = this.v;
  }

  /** Samples can arrive faster than the screen refreshes. Paint their latest result once per frame. */
  private schedule(drawDrag?: () => void): void {
    if (drawDrag) this.drawDrag = drawDrag;
    else this.viewDirty = true;
    this.frameRequest ||= requestAnimationFrame(() => this.flushPaint());
  }

  flushPaint(): void {
    cancelAnimationFrame(this.frameRequest);
    this.frameRequest = 0;
    const draw = this.drawDrag;
    this.drawDrag = null;
    if (this.viewDirty) this.paint();
    draw?.();
  }

  flushViewport(): void {
    const { x, y, zoom } = this.savedViewport;
    this.rememberViewport();
    if (!this.transparent && (this.v.x !== x || this.v.y !== y || this.v.zoom !== zoom)) {
      this.hooks.onViewportChanged?.();
    }
  }

  setViewport(view: Viewport, continuous = false): void {
    if (this.transparent) return;
    this.v = view;
    window.clearTimeout(this.viewportTimer);
    if (!continuous) this.viewportTimer = window.setTimeout(() => this.flushViewport(), 150);
    this.schedule();
  }

  panBy(dx: number, dy: number): boolean {
    if (this.transparent) return false;
    this.setViewport({ ...this.v, x: this.v.x + dx, y: this.v.y + dy });
    return true;
  }

  zoom(level: number, p: Point2 = this.center): boolean {
    if (this.transparent) return false;
    this.setViewport(zoomAt(this.v, p, level));
    return true;
  }

  fit(b: Box | null = bounds(this.objects)): boolean {
    if (this.transparent) return false;
    if (!b) {
      this.setViewport({ x: 0, y: 0, zoom: 1 });
      return true;
    }
    const [cx, cy] = this.center;
    const z = Math.max(
      0.00001,
      Math.min(4, (this.frameRect.w - 90) / Math.max(b.w, 1), (this.frameRect.h - 180) / Math.max(b.h, 1)),
    );
    this.setViewport({ x: cx - z * (b.x + b.w / 2), y: cy - z * (b.y + b.h / 2), zoom: z });
    return true;
  }

  /** Commits sharing a `merge` key in quick succession form a single undo step. */
  commit(objects: BoardObject[], p?: PaperStyle, merge?: string): void {
    const before = this.log.state;
    const next = reanchor(before.objects, objects);
    const page = p && !this.transparent ? p : before.paper;
    if (samePaper(page, before.paper) && next.length === before.objects.length && next.every((o, i) => o === before.objects[i])) {
      this.paint();
      return;
    }
    const last = this.merge;
    const time = performance.now();
    const extend = Boolean(merge) && last?.key === merge && last?.state === before && time - last.time < MERGE_MS;
    this.log[extend ? "amend" : "push"]({ objects: next, paper: page });
    this.merge = merge ? { key: merge, time, state: this.log.state } : null;
    this.paint();
    this.rememberViewport();
    this.hooks.onMutated?.();
  }

  patch(change: Record<string, unknown> | ((o: BoardObject) => Record<string, unknown>), force = false): void {
    const old = this.ids.length === 1 ? this.selected[0] : null;
    const patchFor = (o: BoardObject) => (typeof change === "function" ? change(o) : change);
    const patch = old ? patchFor(old) : {};
    const style =
      old &&
      ["headStart", "headEnd", "shape", "filled", "fill"].some(k => k in patch && (old as Record<string, unknown>)[k] !== patch[k]) &&
      (old.type === "shape" || old.type === "arrow");
    const view = () => [...this.layer.children].find(n => (n as SVGElement).dataset.object === old?.id);
    const before = style ? view() : null;
    const from =
      patch.path &&
      old &&
      old.type === "arrow" &&
      old.path !== patch.path &&
      !old.locked &&
      (this.displayRoute || route(old, this.objects));
    this.commit(
      this.objects.map(o => {
        if (!this.ids.includes(o.id) || (o.locked && !force)) return o;
        const values = patchFor(o);
        if (Object.entries(values).every(([key, value]) => (o as Record<string, unknown>)[key] === value)) return o;
        const next = { ...o, ...values, createdSeq: o.createdSeq } as BoardObject;
        return TEXT_LAYOUT.some(key => key in values) ? growText(next) : next;
      }),
    );
    if (Array.isArray(from)) this.animateRoute(from);
    else if (before && old && this.selected[0]) animateStyle(before, view(), old, this.selected[0]);
  }

  remove(ids: string[] = this.ids): void {
    const keep = this.objects.filter(o => !ids.includes(o.id) || o.locked);
    this.select();
    this.commit(keep);
  }

  /** The selection on its own. Connectors keep their current course when a shape they join stays behind. */
  copied(): BoardObject[] {
    return reanchor(this.objects, this.selected);
  }

  insert(items: BoardObject[]): void {
    const stamped = items.map(item =>
      Number.isFinite(item.createdSeq) && item.createdSeq > 0 ? item : { ...item, createdSeq: this.allocSeq() },
    );
    this.tool = "select";
    this.contentHidden = false;
    this.select(stamped);
    this.commit([...this.objects, ...stamped]);
  }

  paste(items: BoardObject[], offset = 0, location?: Point2): void {
    if (!items.length) return;
    const b = bounds(items);
    if (!b) return;
    const [cx, cy] =
      location ??
      (!offset && this.hooks.insertionCenter ? this.hooks.insertionCenter(b.w, b.h) : world(this.center, this.v));
    const ids = new Map(items.map(o => [o.id, uid()]));
    const groups = new Map<string, string>();
    const copies = items.map(o => {
      const copy: BoardObject = { ...o, id: ids.get(o.id)!, createdSeq: this.allocSeq(), locked: false };
      if (o.groupId) {
        if (!groups.has(o.groupId)) groups.set(o.groupId, uid());
        copy.groupId = groups.get(o.groupId);
      }
      if (o.link) copy.link = ids.get(o.link) || "";
      if (o.type === "arrow" && copy.type === "arrow") {
        for (const k of ["start", "end"] as const) {
          const ref = o[k];
          if (ref) copy[k] = ids.has(ref.id) ? { ...ref, id: ids.get(ref.id)! } : null;
        }
      }
      return copy;
    });
    this.insert(
      transform(copies, b, {
        ...b,
        x: offset ? b.x + offset : cx - b.w / 2,
        y: offset ? b.y + offset : cy - b.h / 2,
      }),
    );
  }

  clearLaser(fade = false): void {
    if (fade && this.laserLayer.childElementCount && !window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) {
      const old = this.laserLayer.cloneNode(false) as SVGElement;
      old.removeAttribute("data-laser");
      old.setAttribute("data-laser-fade", "");
      old.append(...this.laserLayer.childNodes);
      this.laserLayer.before(old);
      const motion = old.animate([{ opacity: 1 }, { opacity: 0 }], {
        duration: 240,
        easing: "ease-out",
        fill: "forwards",
      });
      motion.onfinish = motion.oncancel = () => old.remove();
    }
    this.laserMarks = [];
    this.laserEraser = false;
    this.laserLayer.replaceChildren();
  }

  traceLaser(point: Point2, previous: Point2 | null): void {
    const p = world(point, this.v);
    const draw = (mark: InkObject) =>
      svg("polyline", { points: mark.points.join(" "), stroke: mark.color, "stroke-width": mark.width });
    if (this.laserEraser) {
      const from = previous ? world(previous, this.v) : p;
      this.laserMarks = erase(this.laserMarks, [from, p], 10 / this.v.zoom, true) as InkObject[];
      this.laserLayer.replaceChildren(...this.laserMarks.map(draw));
    } else if (!previous || !this.laserMarks.length) {
      const mark: InkObject = {
        id: uid(),
        createdSeq: 0,
        type: "pen",
        points: [p, p],
        color: this.styles.laser.color,
        width: 4 / this.v.zoom,
      };
      this.laserMarks.push(mark);
      this.laserLayer.append(draw(mark));
    } else {
      const last = this.laserMarks.length - 1;
      const mark = this.laserMarks[last];
      mark.points.push(p);
      // A grown mark is a new object, because boxes are remembered per object.
      this.laserMarks[last] = { ...mark };
      const node = this.laserLayer.lastElementChild as SVGPolylineElement | null;
      if (node) {
        const next = this.root.createSVGPoint();
        next.x = p[0];
        next.y = p[1];
        node.points.appendItem(next);
      }
    }
  }

  updateEraser(pt: Point2 | null = this.pointer): void {
    this.pointer = pt;
    const ring = this.eraserRing;
    if (!pt || this.contentHidden || this.tool !== "eraser" || this.drag?.tool === "pan") {
      ring.setAttribute("display", "none");
      return;
    }
    ring.removeAttribute("display");
    ring.setAttribute("cx", String(pt[0]));
    ring.setAttribute("cy", String(pt[1]));
    ring.setAttribute("r", String(this.styles.eraser.size / 2));
    ring.classList.toggle("rubbing", this.drag?.tool === "eraser");
  }

  previewFit(item: BoardObject): void {
    const scene = this.objects.map(o => (o.id === item.id ? item : o));
    const affected = new Map(
      scene
        .filter(o => o === item || (o.type === "arrow" && (o.start?.id === item.id || o.end?.id === item.id)))
        .map(o => [o.id, o]),
    );
    for (const node of [...this.layer.children]) {
      const id = (node as SVGElement).dataset.object;
      const o = id ? affected.get(id) : undefined;
      if (o) node.replaceWith(this.render(o, scene));
    }
    this.handles.replaceChildren();
    this.drawSelection(scene);
  }

  animateRoute(from: Point2[]): void {
    if (window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) return;
    const item = this.selected[0];
    if (!item || item.type !== "arrow") return;
    const to = route(item, this.objects);
    if (from.length === to.length && from.every((p, i) => distance(p, to[i]) < 1e-6)) return;
    const tween = routeTween(from, to);
    for (const grip of this.handles.querySelectorAll('[data-handle]:not([data-handle="start"],[data-handle="end"])')) {
      grip.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 125, delay: 145, fill: "backwards" });
    }
    let node = [...this.layer.children].find(n => (n as SVGElement).dataset.object === item.id);
    const start = performance.now();
    const step = (now: number) => {
      if (!node?.isConnected) return;
      const t = Math.min(1, Math.max(0, (now - start) / 250));
      this.displayRoute = t === 1 ? null : tween(t * t * (3 - 2 * t));
      const frame: ArrowObject = this.displayRoute
        ? { ...item, start: null, end: null, path: "free", points: this.displayRoute }
        : item;
      const next = this.render(frame);
      next.classList.add("wb-eraser-protected");
      node.replaceWith(next);
      node = next;
      if (t < 1) requestAnimationFrame(step);
    };
    step(start);
  }

  paint(scene: BoardObject[] = this.objects, preview = false): void {
    if (!preview) this.viewDirty = false;
    this.displayRoute = null;
    this.cancelFit?.();
    this.cancelFit = null;
    this.updateEraser();
    if (!this.drag || this.contentHidden) this.clearAnchors();
    if (this.tool !== "laser" && (this.laserMarks.length || this.laserEraser)) this.clearLaser(true);
    const { x, y, zoom } = this.v;
    const view = this.viewport;
    if (!preview && !this.transparent) paper(this.background, this.log.state.paper, this.v);
    const matrix = `translate(${x} ${y}) scale(${zoom})`;
    for (const el of [this.layer, this.transient]) {
      el.setAttribute("transform", matrix);
      (el as SVGElement).style.display = this.contentHidden ? "none" : "";
    }
    this.handles.replaceChildren();
    this.layer.classList.toggle("erasing", this.tool === "eraser");
    const rendered = this.hooks.projectScene?.(scene) ?? scene;
    this.syncLayer(rendered, scene, view);
    if (!this.contentHidden && !this.editing) this.drawSelection(scene, rendered);
    if (!preview) this.hooks.changed();
  }

  private syncLayer(rendered: BoardObject[], scene: BoardObject[], view: Box): void {
    const background = this.transparent ? null : this.log.state.paper.color;
    let byId: Map<string, BoardObject> | undefined;
    // Hidden anchor targets still define the connector's original path.
    const target = (ref?: AnchorRef | null) =>
      ref ? (byId ??= new Map(scene.map(o => [o.id, o]))).get(ref.id) : undefined;
    const shown = new Set<Painted>();
    const nodes = new Set<Node>();
    for (const o of rendered) {
      const start = o.type === "arrow" ? target(o.start) : undefined;
      const end = o.type === "arrow" ? target(o.end) : undefined;
      let item = this.painted.get(o);
      if (!item || item.start !== start || item.end !== end) {
        item = { start, end, box: bounds([o], scene) };
        this.painted.set(o, item);
      }
      if (!overlaps(item.box, view)) continue;
      const editing = o.id === this.editing;
      if (editing || !item.node || item.background !== background) {
        const node = this.render(o, scene, editing);
        if (!canErase(o)) node.classList.add("wb-eraser-protected");
        item.node = node;
        // The label is missing while its text is being edited.
        item.background = editing ? undefined : background;
      }
      shown.add(item);
      nodes.add(item.node);
    }
    for (const item of this.shown) if (!shown.has(item)) item.node = undefined;
    this.shown = shown;
    // Preserve unchanged nodes in place, including animated images.
    for (const child of [...this.layer.childNodes]) if (!nodes.has(child)) child.remove();
    let cursor = this.layer.firstChild;
    for (const node of nodes) {
      // A single object that moved back or forth must not shift all of the others.
      if (cursor && cursor !== node && cursor.nextSibling === node) {
        cursor.remove();
        cursor = node as ChildNode;
      }
      if (node === cursor) cursor = cursor.nextSibling;
      else this.layer.insertBefore(node, cursor);
    }
  }

  drawSelection(scene: BoardObject[], rendered = scene): void {
    if (!this.ids.length) return;
    const items = rendered.filter(o => this.ids.includes(o.id));
    if (!items.length) return;
    const b = selectionFrame(items, scene, this.drag?.groupAngle ?? this.groupAngle);
    if (!b) return;
    const o = items[0];
    const nodes = this.handles;
    const corners = outlineBox(b).map(p => client(p, this.v));
    const [[x, y], [x2], [, y2]] = corners;
    const center: Point2 = [(x + x2) / 2, (y + y2) / 2];
    const orient = (p: Point2) => rotate(p, center, b.angle);
    const handle = (p: Point2, k: string, round = false) => {
      const [a, cy] = orient(p);
      nodes.append(
        svg("circle", {
          cx: a,
          cy,
          r: round ? 6 : k.startsWith("run-") ? 3.5 : 5,
          fill: k.startsWith("joint-") ? "#a4f0df" : "#fff",
          stroke: "#147c77",
          "stroke-width": 2,
          "data-handle": k,
          cursor: handleCursor(k, b.angle),
        }),
      );
    };
    if (items.length === 1 && o.type === "arrow") {
      if (o.locked) return;
      const pts = route(o, scene);
      handle(client(pts[0], this.v), "start");
      handle(client(pts[pts.length - 1], this.v), "end");
      if (o.path === "curve") handle(client(bendPoint(o, scene), this.v), "bend", true);
      if (o.path === "elbow") {
        if (this.drag?.handle?.match(/^(run|joint)-/) && this.drag.q) {
          const point: Point2 = [this.drag.q[0], this.drag.q[1]];
          if (this.drag.handle.startsWith("run-") && this.selected[0]?.type === "arrow") {
            const index = Number(this.drag.handle.slice(4));
            const original = elbowVertices(this.selected[0], this.objects);
            const k: 0 | 1 = original[index][0] === original[index + 1][0] ? 0 : 1;
            point[1 - k] = this.drag.p[1 - k];
          }
          handle(client(point, this.v), this.drag.handle, true);
          return;
        }
        const vertices = elbowVertices(o, scene);
        for (let i = 1; i < vertices.length; i++) {
          const a = vertices[i - 1];
          const p = vertices[i];
          if (vertices.length === 2 || distance(a, p) * this.v.zoom >= 48) {
            handle(client([(a[0] + p[0]) / 2, (a[1] + p[1]) / 2], this.v), `run-${i - 1}`, vertices.length === 2);
          }
          if (i < vertices.length - 1) {
            const next = vertices[i + 1];
            const r = Math.min(o.radius ?? 8, distance(a, p) / 2, distance(p, next) / 2);
            const offset = (k: 0 | 1) => p[k] + ((Math.sign(a[k] - p[k]) + Math.sign(next[k] - p[k])) * r) / 4;
            handle(client([offset(0), offset(1)], this.v), `joint-${i}`, true);
          }
        }
      }
      return;
    }
    const poly = corners.map(orient);
    nodes.append(
      svg("polygon", {
        points: poly.join(" "),
        fill: "#187bdd08",
        stroke: "#2277e3",
        "stroke-width": 1.4,
        "stroke-dasharray": "3 4",
        cursor: "move",
      }),
    );
    if (items.every(item => item.locked)) return;
    corners.forEach((p, i) => handle(p, `corner${i}`));
    if (items.length === 1 && (o.type === "text" || o.type === "note")) {
      handle([x, (y + y2) / 2], "left");
      handle([x2, (y + y2) / 2], "right");
    }
    const [x1, y1] = orient([center[0], y]);
    const end = orient([center[0], y - 23]);
    nodes.append(svg("line", { x1, x2: end[0], y1, y2: end[1], stroke: "#157972" }));
    handle([(x + x2) / 2, y - 23], "rotate", true);
  }

  private setStrokeActive(active: boolean): void {
    if (this.strokeActive === active) return;
    this.strokeActive = active;
    this.hooks.onStrokeActive?.(active);
  }

  cancel(): void {
    window.clearTimeout(this.timer);
    if (this.drag?.tool === "pan") this.flushViewport();
    this.drag?.badge?.remove();
    this.clearAnchors();
    this.drag = null;
    this.preview = null;
    this.setStrokeActive(false);
  }

  undo(redo = false): void {
    const before = this.log.state;
    this.merge = null;
    this.cancel();
    this.select();
    this.log[redo ? "redo" : "undo"]();
    this.paint();
    if (this.log.state !== before) {
      this.rememberViewport();
      this.hooks.onMutated?.();
    }
  }

  hitAt(p: Point2, tolerance = 5): BoardObject | null {
    return hit(this.visibleObjects, p, tolerance / this.v.zoom, this.objects);
  }

  overSelection(p: Point2, target: BoardObject | null): boolean {
    if (!this.ids.length) return false;
    if (target && this.ids.includes(target.id)) return true;
    const items = this.selected;
    if (items.length === 1 && items[0].type === "arrow") return false;
    const frame = this.selectionFrame;
    return Boolean(frame && insidePolygon(p, boxCorners(frame)));
  }

  editTarget(p: Point2, target: BoardObject | null): ShapeObject | TextObject | NoteObject | null {
    if (this.tool === "note" && target?.type === "note") return target;
    if (this.tool !== "text") return null;
    if (this.ids.length === 1 && this.selected[0]?.type === "text" && this.overSelection(p, target)) {
      return this.selected[0];
    }
    return target?.type === "text" || target?.type === "shape" ? target : null;
  }

  down(
    pt: Point2,
    handle?: string | null,
    pan = false,
    additive = false,
    doubleTap: ShapeObject | TextObject | NoteObject | null = null,
  ): void {
    if (this.transparent && pan) return;
    const p = world(pt, this.v);
    if (this.contentHidden && !pan && this.tool !== "pan") return;
    const target = pan || this.contentHidden ? null : this.hitAt(p);
    const hand = !this.transparent && !pan && this.tool === "pan" && this.styles.pan.clickSelect && !this.contentHidden;
    const selectedDrawing =
      (this.tool === "shape" || this.tool === "arrow") &&
      Boolean(handle || (target?.type === this.tool && this.ids.includes(target.id)));
    const editable = doubleTap || this.editTarget(p, target);
    const interact =
      selectedDrawing ||
      Boolean(editable) ||
      ((this.tool === "text" || this.tool === "note") && Boolean(handle)) ||
      (hand && (Boolean(handle) || this.overSelection(p, target)));
    const tool: EditorTool = pan ? "pan" : interact ? "select" : this.tool;
    if (this.transparent && tool === "pan") return;

    const d: DragState = {
      tool,
      origin: pt,
      p,
      points: [],
      travel: 0,
      v: this.v,
      handle,
      id: uid(),
      createdSeq: this.allocSeq(),
    };
    this.drag = d;
    this.setStrokeActive(true);

    if (tool === "pan") {
      d.selectOnTap = hand;
      d.clickTarget = target;
      return;
    }
    if (
      target?.type === "tape" &&
      !handle &&
      !target.locked &&
      tool !== "eraser" &&
      tool !== "select" &&
      tool !== "laser" &&
      tool !== "focus"
    ) {
      d.tape = target;
    }
    if (tool === "select") {
      const b = this.selectionFrame;
      const singleLine = this.ids.length === 1 && this.selected[0]?.type === "arrow";
      const inGroup = Boolean(b && !singleLine && insidePolygon(p, boxCorners(b)));
      if (handle) {
        d.b = b;
        d.tool = "modify";
      } else if (additive && target) {
        this.groupAngle = 0;
        const members = new Set(selectionIds([target], this.visibleObjects));
        this.ids = this.ids.includes(target.id)
          ? this.ids.filter(id => !members.has(id))
          : [...this.ids, ...members];
        this.cancel();
        this.paint();
        return;
      } else if (inGroup || target) {
        if (!inGroup && target && !this.ids.includes(target.id)) this.select([target]);
        if (selectedDrawing) d.clickTarget = target;
        if (editable) {
          d.clickTarget = editable;
          d.editOnTap = true;
        }
        d.tool = "move";
        d.b = bounds(this.selected, this.objects);
        if (target?.type === "tape" && !target.locked) d.tape = target;
      } else {
        this.select();
      }
      this.paint();
    }
    if (tool === "shape" || tool === "arrow") {
      d.clickTarget = target?.type === tool ? target : null;
      if (tool === "arrow") {
        d.start = this.arrowAnchor(p);
        this.markAnchor("start", d.start);
        this.sample(d, p);
      }
      return;
    }
    this.move(pt);
  }

  /** Keep strokes compact: hundredths of a unit, or finer when zoomed in, and tenths of a millisecond. */
  private sample(d: DragState, [x, y]: Point2, pressure = 0, time = performance.now()): void {
    d.began ??= time;
    const scale = 10 ** Math.max(2, Math.ceil(Math.log10(d.v.zoom)) + 1);
    const round = (n: number, unit: number) => Math.round(n * unit) / unit;
    d.points.push([round(x, scale), round(y, scale), round(pressure, 100), round(time - d.began, 10)]);
  }

  move(pt: Point2, shift = false, pressure = 0, time = performance.now()): void {
    const d = this.drag;
    if (!d) return;
    d.travel = Math.max(d.travel, distance(d.origin, pt));
    let q = world(pt, d.v);
    const { tool, p, b, handle } = d;
    const dx = q[0] - p[0];
    const dy = q[1] - p[1];
    const z = d.v.zoom;
    if (tool === "pan") {
      if (this.transparent) return;
      if (d.selectOnTap && distance(d.origin, pt) < 4) return;
      d.selectOnTap = false;
      this.setViewport({ ...d.v, x: d.v.x + pt[0] - d.origin[0], y: d.v.y + pt[1] - d.origin[1] }, true);
      return;
    }
    if ((tool === "shape" || tool === "arrow") && !d.item) {
      if (distance(d.origin, pt) < 4) return;
      if (this.ids.length) {
        this.select();
        this.paint();
      }
    }
    if (shift && tool === "shape") {
      const side = Math.max(Math.abs(dx), Math.abs(dy));
      q = [p[0] + Math.sign(dx || 1) * side, p[1] + Math.sign(dy || 1) * side];
    }
    if (shift && tool === "arrow") {
      const a = (Math.round((Math.atan2(dy, dx) * 4) / Math.PI) * Math.PI) / 4;
      q = [p[0] + Math.cos(a) * distance(p, q), p[1] + Math.sin(a) * distance(p, q)];
    }
    if (!d.points.length || distance(d.points[d.points.length - 1], q) * z > 0.35) {
      this.sample(d, q, pressure, time);
    }
    d.q = q;
    const points = d.points;

    if (tool === "move" || tool === "modify") {
      if (distance(q, p) * z < (d.clickTarget ? 4 : 1) && !d.scene) return;
      if (!b) return;
      if (this.selected.every(o => o.locked)) return;
      let changed: BoardObject[];
      const angle = "angle" in b ? b.angle : 0;
      if (tool === "move") {
        changed = dx || dy ? transform(this.selected, b, { ...b, x: b.x + dx, y: b.y + dy }) : this.selected;
      } else if (handle === "rotate") {
        const center: Point2 = [b.x + b.w / 2, b.y + b.h / 2];
        const ang = (v: Point2) => Math.atan2(v[1] - center[1], v[0] - center[0]);
        const a = ((ang(q) - ang(p)) * 180) / Math.PI;
        const degrees = shift ? Math.round(a / 15) * 15 : a;
        changed = transform(this.selected, b, b, degrees);
        if (changed.length > 1 && !changed.some(o => o.locked)) d.groupAngle = angle + degrees;
        showDegrees(d, angle + degrees, pt);
      } else if (handle && (handle.startsWith("corner") || handle === "left" || handle === "right")) {
        const center: Point2 = [b.x + b.w / 2, b.y + b.h / 2];
        const local = rotate(q, center, -angle);
        let to: Box;
        if (handle.startsWith("corner")) {
          to = boxFromPoints(outlineBox(b)[(+handle.slice(-1) + 2) % 4], local);
          if (to.w * z < 4 || to.h * z < 4) return;
        } else {
          const delta = local[0] - rotate(p, center, -angle)[0];
          const w = Math.max(30, b.w + (handle === "left" ? -delta : delta));
          to = { ...b, w, x: handle === "left" ? b.x + b.w - w : b.x };
        }
        const aligned = angle ? transform(this.selected, b, b, -angle) : this.selected;
        const upward = handle === "corner0" || handle === "corner1";
        changed = transform(aligned, b, to).map(o => (o.locked ? o : growText(o, upward)));
        if (angle) changed = transform(changed, b, b, angle);
      } else {
        const o = this.selected[0];
        if (!o || o.type !== "arrow" || !handle) return;
        if (handle.startsWith("joint-") || handle.startsWith("run-")) {
          changed = [editElbow(o, this.objects, handle, [dx, dy], z)];
        } else if (handle === "bend") {
          changed = [{ ...o, bend: q }];
        } else {
          const pts = o.points.slice();
          pts[handle === "start" ? 0 : pts.length - 1] = q;
          const nextArrow: ArrowObject = { ...o, points: pts, [handle]: this.arrowAnchor(q) };
          changed = [nextArrow];
          const path = route(nextArrow, this.objects);
          this.showAnchorHint(nextArrow, handle as "start" | "end", path);
          const [x, y] = path[0];
          const [u, v] = path[path.length - 1];
          showDegrees(d, (Math.atan2(v - y, u - x) * 180) / Math.PI, pt);
        }
      }
      const byId = new Map(changed.map(o => [o.id, o]));
      d.scene = this.objects.map(o => byId.get(o.id) || o);
      this.schedule(() => this.drag === d && this.paint(d.scene, true));
      return;
    }

    if (tool === "eraser") {
      const style = this.styles.eraser;
      const radius = style.size / 2 / z;
      const scene = d.scene ?? this.objects;
      const visible = this.hooks.projectScene?.(scene) ?? scene;
      const sweep = (items: BoardObject[]) => erase(items, points.slice(-2), radius, style.partial, () => this.allocSeq());
      if (visible === scene) d.scene = sweep(scene);
      else {
        const targets = new Set(visible.map(o => o.id));
        d.scene = scene.flatMap(o => targets.has(o.id) ? sweep([o]) : [o]);
      }
      this.pointer = pt;
      this.schedule(() => this.drag === d && this.paint(d.scene, true));
      return;
    }

    if (tool === "select") {
      d.poly = this.styles.select.free ? points.map(v => [v[0], v[1]] as Point2) : outlineBox(boxFromPoints(p, q));
      this.schedule(() => {
        if (this.drag !== d || !d.poly) return;
        this.handles.replaceChildren(
          svg("polygon", {
            points: d.poly.map(v => client(v, this.v)).join(" "),
            fill: "#1e78dc0b",
            stroke: "#2277e3",
            "stroke-dasharray": "3 4",
          }),
        );
      });
      return;
    }

    let o: BoardObject;
    if (INK_TYPES.has(tool as BoardObject["type"])) {
      const inkTool = tool as InkObject["type"];
      o = {
        type: inkTool,
        id: d.id,
        createdSeq: d.createdSeq,
        ...this.styles[inkTool],
        points,
      } as InkObject;
      if (this.prefs.hold && (inkTool === "pen" || inkTool === "pencil")) {
        if (!d.rest || distance(q, d.rest) * z > 4) {
          window.clearTimeout(this.timer);
          d.rest = q;
          d.converted = null;
          this.timer = window.setTimeout(() => {
            const shape = recognize(points);
            if (!shape || d !== this.drag) return;
            d.converted = this.freeShape(o as InkObject, shape);
            this.showPreview(d.converted);
          }, 350);
        }
      }
    } else if (tool === "shape") {
      o = {
        type: "shape",
        id: d.id,
        createdSeq: d.createdSeq,
        ...this.styles.shape,
        ...this.snapBox(boxFromPoints(p, q)),
        angle: 0,
      };
    } else if (tool === "arrow") {
      o = {
        type: "arrow",
        id: d.id,
        createdSeq: d.createdSeq,
        ...this.styles.arrow,
        points: this.styles.arrow.path === "free" ? points : [p, q],
        start: d.start,
        end: this.arrowAnchor(q),
      };
    } else if (tool === "text" || tool === "note") {
      const bBox = boxFromPoints(p, q);
      if (bBox.w * z < 15) {
        bBox.x = p[0];
        bBox.w = tool === "note" ? 196 : 235;
      }
      if (bBox.h * z < 15) {
        bBox.y = p[1];
        bBox.h = tool === "note" ? 196 : 46;
      }
      o = {
        type: tool,
        id: d.id,
        createdSeq: d.createdSeq,
        ...this.styles[tool],
        ...bBox,
        angle: 0,
        text: "",
      } as TextObject | NoteObject;
    } else {
      return;
    }

    d.item = o;
    this.schedule(() => {
      if (this.drag === d && d.item) this.showPreview(d.converted || d.item);
    });
    if (tool === "arrow" && o.type === "arrow") {
      if (d.start && distance(p, q) * z < 3) this.markAnchor("end", null);
      else this.showAnchorHint(o, "end");
    }
  }

  render(o: BoardObject, scene: BoardObject[] = this.objects, editing = false): SVGElement {
    return visual(o, scene, editing, this.transparent ? null : this.log.state.paper.color);
  }

  showPreview(o: BoardObject): void {
    if (o.type === "pencil" && this.preview?.isConnected && this.preview.querySelector("pattern")) {
      const path = this.preview.querySelector("g > path");
      if (path) {
        path.setAttribute("d", inkOutline(o.points, o.width, o));
        return;
      }
    }
    this.preview?.remove();
    this.preview = this.render(o);
    this.layer.append(this.preview);
  }

  hoverArrow(pt: Point2 | null): void {
    if (this.drag) return;
    const ref =
      pt && this.tool === "arrow" && !this.contentHidden && !this.editing ? this.arrowAnchor(world(pt, this.v)) : null;
    this.markAnchor("start", ref);
  }

  showAnchorHint(arrow: ArrowObject, end: "start" | "end", path?: Point2[]): void {
    const ref = arrow[end];
    if (!ref) {
      this.markAnchor(end, null);
      return;
    }
    const points = path ?? route(arrow, this.objects);
    this.markAnchor(end, ref, end === "start" ? points[0] : points[points.length - 1]);
  }

  clearAnchors(): void {
    this.markAnchor("start", null);
    this.markAnchor("end", null);
  }

  markAnchor(end: "start" | "end", ref: AnchorRef | null | undefined, routedPoint?: Point2): void {
    const hint = this.anchorHints[end];
    if (!ref) {
      if (hint.getAttribute("opacity") !== "0") hint.setAttribute("opacity", "0");
      return;
    }
    const target = anchorTarget(ref, this.objects);
    const point = target ? (routedPoint ?? anchorPoint(ref, target)) : null;
    const opacity = point ? "1" : "0";
    if (hint.getAttribute("opacity") !== opacity) hint.setAttribute("opacity", opacity);
    if (!point || !target) return;
    const [x, y] = client(point, this.v);
    hint.setAttribute("transform", `translate(${x} ${y})`);
    const frame = hint.firstElementChild;
    if (!frame) return;
    if (needsAnchorFrame(target)) {
      const corners = boxCorners(target).map(corner => {
        const [cx, cy] = client(corner, this.v);
        return [cx - x, cy - y];
      });
      frame.setAttribute("points", corners.join(" "));
    } else {
      frame.removeAttribute("points");
    }
  }

  arrowAnchor(point: Point2): AnchorRef | null {
    return anchor(point, this.visibleObjects, 12 / this.v.zoom);
  }

  snapBox(b: Box): Box {
    const axes: ["x" | "y", "w" | "h"][] = [
      ["x", "w"],
      ["y", "h"],
    ];
    for (const [axis, len] of axes) {
      const nearestEdge = (value: number) => {
        let best = value;
        let limit = 5 / this.v.zoom;
        for (const o of this.visibleObjects) {
          if (o.type !== "shape") continue;
          for (const edge of [o[axis], o[axis] + o[len]]) {
            const delta = Math.abs(value - edge);
            if (delta < limit) {
              best = edge;
              limit = delta;
            }
          }
        }
        return best;
      };
      const start = nearestEdge(b[axis]);
      const end = nearestEdge(b[axis] + b[len]);
      if (end > start) {
        b[axis] = start;
        b[len] = end - start;
      }
    }
    return b;
  }

  freeShape(o: InkObject, shape: ShapeKind): ShapeObject {
    const b = extent(o.points);
    if (shape === "rect" && Math.min(b.w, b.h) >= 0.75 * Math.max(b.w, b.h)) {
      const side = (b.w + b.h) / 2;
      b.x += (b.w - side) / 2;
      b.y += (b.h - side) / 2;
      b.w = b.h = side;
    }
    return {
      ...this.styles.shape,
      ...this.snapBox(b),
      angle: 0,
      type: "shape",
      id: o.id,
      createdSeq: o.createdSeq,
      shape,
      color: o.color,
      ...(o.colorPaper ? { colorPaper: o.colorPaper } : {}),
      fill: o.color,
      width: o.width,
      filled: this.prefs.fill,
      rawPoints: o.points,
    };
  }

  visibleText(): Map<string, TextLineBox[]> {
    const visibleText = new Map<string, TextLineBox[]>();
    for (const line of this.layer.querySelectorAll<SVGTSpanElement>("[data-lettering] tspan")) {
      const holder = line.closest<SVGElement>("[data-lettering]");
      const id = holder?.dataset.lettering;
      if (!id) continue;
      if (!visibleText.has(id)) visibleText.set(id, []);
      visibleText.get(id)!.push(line.getBBox());
    }
    return visibleText;
  }

  up(): void {
    const d = this.drag;
    if (!d) return;
    this.cancel();
    const { tool, item } = d;
    if (tool === "pan") {
      if (d.selectOnTap) {
        this.select(d.clickTarget ? [d.clickTarget] : []);
        if (d.clickTarget?.type === "tape" && !d.clickTarget.locked) {
          this.patch({ revealed: !d.clickTarget.revealed });
          return;
        }
      }
      if (d.selectOnTap || this.ids.length) this.paint();
      return;
    }
    if (d.tape && d.travel < 4) {
      this.commit(this.objects.map(o => (o === d.tape ? { ...o, revealed: !o.revealed } : o)));
      return;
    }
    const drawingTap = (tool === "shape" || tool === "arrow") && !item;
    if (drawingTap || (tool === "move" && d.clickTarget && !d.scene)) {
      if (drawingTap) this.select(d.clickTarget ? [d.clickTarget] : []);
      this.paint();
      if (
        d.editOnTap &&
        d.clickTarget &&
        !d.clickTarget.locked &&
        (d.clickTarget.type === "shape" || d.clickTarget.type === "text" || d.clickTarget.type === "note")
      ) {
        this.hooks.write(d.clickTarget);
      }
      return;
    }
    if (d.scene) {
      if (d.groupAngle !== undefined) this.groupAngle = d.groupAngle;
      if (d.scene.length === this.objects.length && d.scene.every((o, i) => o === this.objects[i])) {
        this.paint();
      } else {
        this.commit(d.scene);
        if (d.handle?.match(/^(run|joint)-/) && !window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) {
          for (const grip of this.handles.querySelectorAll('[data-handle^="run-"],[data-handle^="joint-"]')) {
            grip.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 140 });
          }
        }
      }
      return;
    }
    if (tool === "select") {
      const scene = this.visibleObjects;
      const picked = lasso(scene, d.poly ?? [], this.objects, this.visibleText());
      this.select(picked);
      this.paint();
      return;
    }
    if (!item) {
      this.paint();
      return;
    }
    if (tool === "text" || tool === "note") {
      this.hooks.write(item as TextObject | NoteObject);
      return;
    }
    if (
      (tool === "shape" && item.type === "shape" && (item.w < 0.1 || item.h < 0.1)) ||
      (tool === "arrow" && distance(d.p, d.q ?? d.p) * this.v.zoom < 3)
    ) {
      this.paint();
      return;
    }
    // Draw & Hold commits as one single undoable gesture.
    this.commit([...this.objects, d.converted || item]);
  }
}
