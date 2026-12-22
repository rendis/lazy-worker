/**
 * Shape geometry, perimeter anchoring, orthogonal/curved/straight connector routing,
 * elbow handle editing, and SVG element construction.
 *
 * All coordinates are board units. An attachment names a segment of a shape's local
 * perimeter, so its position survives movement, rotation, and nonuniform resizing.
 */
import type { AnchorRef, ArrowObject, ArrowTipKind, BoardObject, Point2, ShapeKind, ShapeObject, StrokeDash, Viewport } from "./types";

export function resizeViewport(v: Viewport, from: Point2 | undefined, to: Point2): Viewport {
  if (!Array.isArray(from) || from.length !== 2 ||
      !from.every(n => Number.isFinite(n) && n > 0 && n <= 1_000_000) ||
      !to[0] || !to[1]) return v;
  return { ...v, x: v.x + (to[0] - from[0]) / 2, y: v.y + (to[1] - from[1]) / 2 };
}

type Anchorable = Extract<BoardObject, { x: number; y: number; w: number; h: number }>;

export const foldSize = (o: { w: number; h: number }): number => Math.min(30, Math.min(o.w, o.h) * 0.16);

const boxTargets = new Set<BoardObject["type"]>(["text", "emoji", "image"]);
export const needsAnchorFrame = (o: BoardObject): boolean => boxTargets.has(o.type);
const canAnchor = (o: BoardObject): o is Anchorable =>
  o.type === "shape" || o.type === "note" || needsAnchorFrame(o);

export const anchorTarget = (ref: AnchorRef | null | undefined, objects: BoardObject[]): Anchorable | undefined =>
  ref ? objects.find((item): item is Anchorable => item.id === ref.id && canAnchor(item)) : undefined;

const TAU = 2 * Math.PI;
const lerp = (a: Point2, b: Point2, t: number): Point2 => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
export const distance = (a: readonly number[], b: readonly number[]): number => Math.hypot(a[0] - b[0], a[1] - b[1]);
export const clamp = (t: number, lo: number, hi: number): number => Math.max(lo, Math.min(hi, t));
const center = (s: { x: number; y: number; w: number; h: number }): Point2 => [s.x + s.w / 2, s.y + s.h / 2];

export function svg(tag: string, attrs: Record<string, string | number> = {}, ...children: (Node | string)[]): SVGElement {
  const el = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [key, value] of Object.entries(attrs)) el.setAttribute(key, String(value));
  el.append(...children);
  return el;
}

const safeColor = (value: string | undefined, fallback: string): string =>
  value && /^#(?:[0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i.test(value) ? value : fallback;

export function rotate<T extends readonly number[]>(p: T, center: Point2, degrees = 0): T {
  if (!degrees) return p;
  const a = (degrees * Math.PI) / 180;
  const x = p[0] - center[0];
  const y = p[1] - center[1];
  return [
    center[0] + x * Math.cos(a) - y * Math.sin(a),
    center[1] + x * Math.sin(a) + y * Math.cos(a),
    ...p.slice(2),
  ] as unknown as T;
}

function vertices(s: { x: number; y: number; w: number; h: number; shape?: ShapeKind }): Point2[] {
  const { x, y, w, h } = s;
  let unit: Point2[];
  switch (s.shape) {
    case "diamond":
      unit = [
        [0.5, 0],
        [1, 0.5],
        [0.5, 1],
        [0, 0.5],
      ];
      break;
    case "triangle":
      unit = [
        [0.5, 0],
        [1, 1],
        [0, 1],
      ];
      break;
    case "line":
      unit = [
        [0, 0],
        [1, 1],
      ];
      break;
    case "star": {
      unit = Array.from({ length: 10 }, (_, i): Point2 => {
        const a = (i * Math.PI) / 5 - Math.PI / 2;
        const r = i % 2 ? 0.44 : 1;
        return [Math.cos(a) * r, Math.sin(a) * r];
      });
      const xs = unit.map(p => p[0]);
      const ys = unit.map(p => p[1]);
      const l = Math.min(...xs);
      const r = Math.max(...xs);
      const t = Math.min(...ys);
      const b = Math.max(...ys);
      unit = unit.map(([px, py]): Point2 => [(px - l) / (r - l), (py - t) / (b - t)]);
      break;
    }
    default:
      unit = [
        [0, 0],
        [1, 0],
        [1, 1],
        [0, 1],
      ];
  }
  return unit.map(([px, py]): Point2 => [x + px * w, y + py * h]);
}

const roundRadius = (s: { w: number; h: number; radius?: number }): number =>
  clamp(s.radius ?? 12, 0, Math.min(s.w, s.h) / 2);

type Segment = { a?: Point2; b?: Point2; at: (t: number) => Point2 };
const line = (a: Point2, b: Point2): Segment => ({ a, b, at: t => lerp(a, b, t) });
function arc(cx: number, cy: number, rx: number, ry: number, start: number, sweep: number): Segment {
  return { at: t => [cx + rx * Math.cos(start + sweep * t), cy + ry * Math.sin(start + sweep * t)] };
}

type PerimeterLike = { x: number; y: number; w: number; h: number; type?: BoardObject["type"]; shape?: ShapeKind; radius?: number; angle?: number };

function perimeter(s: PerimeterLike): Segment[] {
  const { x, y, w, h } = s;
  if (s.type === "note") {
    const fold = foldSize(s);
    const corners: Point2[] = [
      [x, y],
      [x + w, y],
      [x + w, y + h - fold],
      [x + w - fold, y + h],
      [x, y + h],
    ];
    return corners.map((p, i) => line(p, corners[(i + 1) % corners.length]));
  }
  if (s.shape === "ellipse") {
    return Array.from({ length: 4 }, (_, i) => arc(x + w / 2, y + h / 2, w / 2, h / 2, (i * TAU) / 4, TAU / 4));
  }
  if (s.shape === "round") {
    const r = roundRadius(s);
    const right = x + w;
    const bottom = y + h;
    return [
      line([x + r, y], [right - r, y]),
      arc(right - r, y + r, r, r, -TAU / 4, TAU / 4),
      line([right, y + r], [right, bottom - r]),
      arc(right - r, bottom - r, r, r, 0, TAU / 4),
      line([right - r, bottom], [x + r, bottom]),
      arc(x + r, bottom - r, r, r, TAU / 4, TAU / 4),
      line([x, bottom - r], [x, y + r]),
      arc(x + r, y + r, r, r, TAU / 2, TAU / 4),
    ];
  }
  const v = vertices(s);
  return v.slice(0, s.shape === "line" ? 1 : v.length).map((p, i) => line(p, v[(i + 1) % v.length]));
}

export function outline(s: PerimeterLike): Point2[] {
  const origin = center(s);
  if (s.shape === "line") return vertices(s).map(p => rotate(p, origin, s.angle));
  const points: Point2[] = [];
  for (const seg of perimeter(s)) {
    const steps = seg.a ? 1 : 24;
    for (let i = 0; i < steps; i++) points.push(rotate(seg.at(i / steps), origin, s.angle));
  }
  return points;
}

function nearest(seg: Segment, p: Point2): number {
  if (seg.a && seg.b) {
    const dx = seg.b[0] - seg.a[0];
    const dy = seg.b[1] - seg.a[1];
    return clamp(((p[0] - seg.a[0]) * dx + (p[1] - seg.a[1]) * dy) / (dx * dx + dy * dy || 1), 0, 1);
  }
  let best = 0;
  const d = (t: number) => distance(seg.at(t), p);
  for (let i = 1; i <= 8; i++) if (d(i / 8) < d(best)) best = i / 8;
  let lo = Math.max(0, best - 0.125);
  let hi = Math.min(1, best + 0.125);
  for (let i = 0; i < 28; i++) {
    const m = (hi - lo) / 3;
    if (d(lo + m) < d(hi - m)) hi -= m;
    else lo += m;
  }
  const t = (lo + hi) / 2;
  return d(t) < d(best) ? t : best;
}

export function anchor(point: Point2, objects: BoardObject[], tolerance = 10): AnchorRef | null {
  let best: AnchorRef | null = null;
  let limit = tolerance;
  for (let i = objects.length - 1; i >= 0; i--) {
    const s = objects[i];
    if (!canAnchor(s)) continue;
    const p = rotate(point, center(s), -(s.angle || 0));
    if (p[0] < s.x - limit || p[0] > s.x + s.w + limit || p[1] < s.y - limit || p[1] > s.y + s.h + limit) continue;
    for (const [edge, seg] of perimeter(s).entries()) {
      const t = nearest(seg, p);
      const dist = distance(seg.at(t), p);
      if (dist < limit || (!best && dist <= limit)) {
        limit = dist;
        best = { id: s.id, edge, t };
      }
    }
  }
  return best;
}

export function anchorPoint(ref: AnchorRef, shape: Anchorable | undefined): Point2 | null {
  const edge = shape && perimeter(shape)[ref.edge];
  return edge ? rotate(edge.at(clamp(ref.t, 0, 1)), center(shape), shape.angle) : null;
}

/** Keep connectors attached when a commit changes the outline of their target, and freeze an end whose target is gone. */
export function reanchor(before: BoardObject[], after: BoardObject[]): BoardObject[] {
  if (!after.some(o => o.type === "arrow" && (o.start || o.end))) return after;
  const old = new Map(before.map(o => [o.id, o]));
  const next = new Map(after.map(o => [o.id, o]));
  const kind = (o: BoardObject) => (o.type === "shape" ? o.shape : o.type);
  let changed = false;
  const result = after.map(o => {
    if (o.type !== "arrow") return o;
    let copy: ArrowObject = o;
    for (const end of ["start", "end"] as const) {
      const ref = o[end];
      const from = ref && old.get(ref.id);
      const to = ref && next.get(ref.id);
      if (!ref || !from || !canAnchor(from) || (to && kind(from) === kind(to))) continue;
      const point = to && canAnchor(to) ? anchorPoint(ref, from) : null;
      copy = point
        ? { ...copy, [end]: anchor(point, [to!], Infinity) }
        : { ...copy, [end]: null, points: route(o, before) };
    }
    if (copy !== o) changed = true;
    return copy;
  });
  return changed ? result : after;
}

type Port = {
  point: Point2;
  axis?: 0 | 1;
  dir?: number;
  box?: [number, number, number, number];
  shape?: Anchorable;
  normal?: Point2;
};

function endpoint(ref: AnchorRef | null | undefined, fallback: readonly number[], objects: BoardObject[]): Port {
  const s = anchorTarget(ref, objects);
  const seg = s && ref ? perimeter(s)[ref.edge] : undefined;
  if (!s || !ref || !seg) return { point: [fallback[0], fallback[1]] };
  const t = clamp(ref.t, 0, 1);
  const origin = center(s);
  const point = rotate(seg.at(t), origin, s.angle);
  const before = rotate(seg.at(Math.max(0, t - 0.001)), origin, s.angle);
  const after = rotate(seg.at(Math.min(1, t + 0.001)), origin, s.angle);
  let nx = after[1] - before[1];
  let ny = before[0] - after[0];
  if (nx === 0 && ny === 0) [nx, ny] = [point[0] - origin[0], point[1] - origin[1]];
  const axis: 0 | 1 = Math.abs(nx) >= Math.abs(ny) ? 0 : 1;
  const dir = Math.sign(axis === 0 ? nx : ny) || 1;
  const corners = vertices({ ...s, shape: "rect" }).map(p => rotate(p, origin, s.angle));
  const box: [number, number, number, number] = [
    Math.min(...corners.map(p => p[0])),
    Math.min(...corners.map(p => p[1])),
    Math.max(...corners.map(p => p[0])),
    Math.max(...corners.map(p => p[1])),
  ];
  return { point, axis, dir, box, shape: s, normal: [nx, ny] };
}

function crosses(a: Point2, b: Point2, box: [number, number, number, number]): boolean {
  if (a[0] === b[0]) {
    return a[0] > box[0] && a[0] < box[2] && Math.min(a[1], b[1]) < box[3] && Math.max(a[1], b[1]) > box[1];
  }
  return a[1] > box[1] && a[1] < box[3] && Math.min(a[0], b[0]) < box[2] && Math.max(a[0], b[0]) > box[0];
}

function elbows(start: Port, end: Port, bend?: Point2 | null, curved = false): Point2[] {
  const reach = curved ? clamp(distance(start.point, end.point) * 0.3, 12, 96) : 12;
  function lead(port: Port, other: Port): Point2 {
    if (!port.box || port.axis === undefined || port.dir === undefined) return port.point;
    const { axis, dir: sign } = port;
    const result: Point2 = [port.point[0], port.point[1]];
    const edge = port.box[axis + (sign > 0 ? 2 : 0)];
    const gap = other.box ? (other.box[axis + (sign > 0 ? 0 : 2)] - edge) * sign : Infinity;
    const manualGap = bend ? (bend[axis] - edge) * sign : Infinity;
    result[axis] =
      edge + sign * Math.min(reach, gap > 0 ? gap / 2 : Infinity, manualGap > 0 ? manualGap : Infinity);
    return result;
  }
  const a = lead(start, end);
  const b = lead(end, start);
  const boxes = [start.box, end.box].filter((box): box is [number, number, number, number] => Boolean(box));
  if (bend) {
    if (!boxes.length) return [a, [bend[0], a[1]], bend, [b[0], bend[1]], b];
    const choices: [Point2, Point2][] = [
      [[a[0], bend[1]], [b[0], bend[1]]],
      [[bend[0], a[1]], [bend[0], b[1]]],
      [[bend[0], a[1]], [b[0], bend[1]]],
      [[a[0], bend[1]], [bend[0], b[1]]],
    ];
    for (const [left, right] of choices) {
      const manual: Point2[] = [start.point, a, left, bend, right, b, end.point];
      const clean = simplify(manual);
      const reverses = clean.some(
        ([x, y], i) =>
          i > 1 &&
          (x - clean[i - 1][0]) * (clean[i - 1][0] - clean[i - 2][0]) +
            (y - clean[i - 1][1]) * (clean[i - 1][1] - clean[i - 2][1]) <
            0,
      );
      if (!reverses && !manual.some((p, i) => i && boxes.some(box => crosses(manual[i - 1], p, box)))) {
        return manual;
      }
    }
  }
  const candidates: Point2[][] = [[[b[0], a[1]]], [[a[0], b[1]]]];
  const mid = lerp(a, b, 0.5);
  const xs = [mid[0]];
  const ys = [mid[1]];
  for (const box of boxes) {
    xs.push(box[0] - 12, box[2] + 12);
    ys.push(box[1] - 12, box[3] + 12);
  }
  for (const x of xs) candidates.push([[x, a[1]], [x, b[1]]]);
  for (const y of ys) candidates.push([[a[0], y], [b[0], y]]);
  let best: Point2[] = [a, b];
  let minHits = Infinity;
  let minLength = Infinity;
  for (const corners of candidates) {
    const pts: Point2[] = [a, ...corners, b];
    let hits = 0;
    let length = 0;
    for (let i = 1; i < pts.length; i++) {
      length += distance(pts[i - 1], pts[i]);
      for (const box of boxes) if (crosses(pts[i - 1], pts[i], box)) hits++;
    }
    if (hits < minHits || (hits === minHits && length < minLength)) {
      best = pts;
      minHits = hits;
      minLength = length;
    }
  }
  return [start.point, ...best, end.point];
}

function simplify(points: Point2[]): Point2[] {
  const result: Point2[] = [];
  for (const p of points) {
    const last = result[result.length - 1];
    const prev = result[result.length - 2];
    if (last && distance(p, last) < 1e-8) continue;
    if (
      prev &&
      ((prev[0] === last[0] && last[0] === p[0]) || (prev[1] === last[1] && last[1] === p[1])) &&
      distance(prev, p) >= distance(prev, last) + distance(last, p) - 1e-8
    ) {
      result.pop();
    }
    result.push(p);
  }
  return result;
}

function endpoints(o: ArrowObject, objects: BoardObject[]): [Port, Port] {
  const points = o.points || [];
  return [
    endpoint(o.start, points[0] || [0, 0], objects),
    endpoint(o.end, points[points.length - 1] || [0, 0], objects),
  ];
}

function faces(port: Port, toward: Point2): boolean {
  if (!port.normal || (port.shape?.type === "shape" && port.shape.shape === "line")) return true;
  const [nx, ny] = port.normal;
  const dx = toward[0] - port.point[0];
  const dy = toward[1] - port.point[1];
  return dx * nx + dy * ny >= Math.sin(0.48) * Math.hypot(nx, ny) * Math.hypot(dx, dy);
}

function facingPoint(port: Port, toward: Point2): Point2 {
  if (!port.shape || faces(port, toward)) return port.point;
  const s = port.shape;
  const ref = anchor(toward, [s], Infinity);
  return endpoint(ref, port.point, [s]).point;
}

function sideCurve(o: ArrowObject, start: Port, end: Port): { bend: Point2; points: Point2[] } | undefined {
  if (start.axis === undefined || start.axis !== end.axis || start.dir === undefined || start.dir !== end.dir) return;
  const axis = start.axis;
  const dir = start.dir;
  const a = start.point;
  const b = end.point;
  const other: 0 | 1 = axis === 0 ? 1 : 0;
  const [low, high] = a[other] < b[other] ? [start, end] : [end, start];
  if (!low.box || !high.box) return;
  const lo = low.box[other + 2];
  const hi = high.box[other];
  if (lo >= hi) return;
  const bend: Point2 = o.bend ? [o.bend[0], o.bend[1]] : lerp(a, b, 0.5);
  const margin = Math.min(8, (hi - lo) / 4);
  bend[other] = clamp(bend[other], lo + margin, hi - margin);
  if (!o.bend) {
    bend[axis] = dir * Math.max(dir * a[axis], dir * b[axis]) + dir * clamp(distance(a, b) * 0.3, 12, 96);
  }

  function leg(port: Port): Point2[] {
    const edge = port.box![axis + (dir > 0 ? 2 : 0)];
    const control: Point2 = [port.point[0], port.point[1]];
    control[axis] = dir * Math.max(dir * bend[axis], dir * edge + 24);
    if (control[axis] === bend[axis]) return [port.point, control, bend];
    const turn: Point2 = [control[0], control[1]];
    const limit = port === low ? lo : hi;
    const reach = Math.min(Math.abs(bend[axis] - control[axis]), Math.abs(bend[other] - limit));
    turn[other] = bend[other] + (port === low ? -reach : reach);
    const mid = lerp(turn, bend, 0.5);
    const out: Point2 = [turn[0], turn[1]];
    const back: Point2 = [bend[0], bend[1]];
    out[other] = back[other] = mid[other];
    return [port.point, control, turn, out, mid, back, bend];
  }
  return { bend, points: [...leg(start), ...leg(end).reverse().slice(1)] };
}

function curveControl(o: ArrowObject, a: Port, b: Port): Point2 | null {
  const mid = lerp(a.point, b.point, 0.5);
  const bend: Point2 = o.bend || [mid[0] + (b.point[1] - a.point[1]) * 0.14, mid[1] - (b.point[0] - a.point[0]) * 0.14];
  const control = lerp(mid, bend, 2);
  if (!faces(a, control) || !faces(b, control)) return null;
  if (!faces(a, b.point) || !faces(b, a.point)) return null;
  return control;
}

export function bendPoint(o: ArrowObject, objects: BoardObject[]): Point2 {
  if (o.path === "curve" || o.bend) {
    const { points: pts, bend } = arrowPath(o, objects);
    if (bend) return bend;
    if (o.bend) {
      let best = pts[0];
      for (let i = 1; i < pts.length; i++) {
        const seg = line(pts[i - 1], pts[i]);
        const p = seg.at(nearest(seg, o.bend));
        if (distance(p, o.bend) < distance(best, o.bend)) best = p;
      }
      return best;
    }
    let remaining = pts.reduce((sum, p, i) => (i ? sum + distance(pts[i - 1], p) : 0), 0) / 2;
    for (let i = 1; i < pts.length; i++) {
      const length = distance(pts[i - 1], pts[i]);
      if (length && remaining <= length) return lerp(pts[i - 1], pts[i], remaining / length);
      remaining -= length;
    }
    return pts[0];
  }
  const [a, b] = endpoints(o, objects);
  const mid = lerp(a.point, b.point, 0.5);
  const corners = simplify(elbows(a, b));
  return corners.length > 2 ? corners[Math.floor(corners.length / 2)] : mid;
}

function cleanElbow(points: Point2[]): Point2[] {
  const result: Point2[] = [];
  for (const p of points) {
    while (
      result.length >= 2 &&
      ([0, 1] as const).some(k => result[result.length - 2][k] === result[result.length - 1][k] && result[result.length - 1][k] === p[k])
    ) {
      result.pop();
    }
    if (!result.length || distance(result[result.length - 1], p) > 1e-8) result.push(p);
  }
  return result;
}

function manualElbow(o: ArrowObject, start: Port, end: Port): Point2[] {
  const stored = o.elbowPoints;
  if (stored && stored.length >= 3) {
    const points: Point2[] = stored.map(p => [p[0], p[1]]);
    const pairs: [number, number, Port][] = [
      [0, 1, start],
      [points.length - 1, points.length - 2, end],
    ];
    for (const [i, j, port] of pairs) {
      const ax: 0 | 1 = points[i][0] === points[j][0] ? 0 : 1;
      points[i] = [port.point[0], port.point[1]];
      points[j][ax] = port.point[ax];
    }
    const path = cleanElbow(points);
    const valid = path.every((p, i) => {
      if (!i) return true;
      const prev = path[i - 1];
      if (p[0] !== prev[0] && p[1] !== prev[1]) return false;
      return ![start, end].some(port => port.box && crosses(prev, p, port.box));
    });
    if (valid && path.length > 1 && faces(start, path[1]) && faces(end, path[path.length - 2])) return path;
  }
  return simplify(elbows(start, end, o.bend));
}

export function elbowVertices(o: ArrowObject, objects: BoardObject[]): Point2[] {
  const [start, end] = endpoints(o, objects);
  return manualElbow(o, start, end);
}

const runAxis = (a: Point2, b: Point2): 0 | 1 => (Math.abs(a[0] - b[0]) >= Math.abs(a[1] - b[1]) ? 1 : 0);

export function editElbow(o: ArrowObject, objects: BoardObject[], handle: string, delta: Point2, zoom: number): ArrowObject {
  const [kind, index] = handle.split("-");
  const i = Number(index);
  const source = elbowVertices(o, objects);
  const last = source.length - 1;
  const next: Point2[] = source.map(p => [p[0], p[1]]);
  function shift(segmentIndex: number, k: 0 | 1): void {
    const mid = (source[segmentIndex][k] + source[segmentIndex + 1][k]) / 2;
    let value = mid + delta[k];
    if (last > 1) {
      const targets = [segmentIndex - 1, segmentIndex + 2, 0, last]
        .map(j => source[j]?.[k])
        .filter((v): v is number => v !== undefined && v !== mid);
      const nearestTarget = targets.sort((a, b) => Math.abs(a - value) - Math.abs(b - value))[0];
      if (nearestTarget !== undefined) {
        const gap = Math.abs(value - nearestTarget) * zoom;
        const t = clamp((gap - 3) / 9, 0, 1);
        value = nearestTarget + (value - nearestTarget) * t * t * (3 - 2 * t);
      }
    }
    next[segmentIndex][k] = next[segmentIndex + 1][k] = value;
  }
  if (kind === "joint") {
    for (const j of [i - 1, i]) shift(j, runAxis(source[j], source[j + 1]));
  } else {
    const k = runAxis(source[i], source[i + 1]);
    if (last === 1 && Math.abs(delta[k]) * zoom < 1) return o;
    shift(i, k);
  }
  const points = cleanElbow([source[0], ...next, source[last]]);
  const candidate: ArrowObject = { ...o, elbowPoints: points.length > 2 ? points : [] };
  if (points.length > 2 && (o.start || o.end)) {
    const routed = elbowVertices(candidate, objects);
    if (routed.length !== points.length || routed.some((p, idx) => distance(p, points[idx]) > 1e-6)) {
      const [start, end] = endpoints(o, objects);
      const mid = kind === "joint" ? source[i] : lerp(source[i], source[i + 1], 0.5);
      candidate.elbowPoints = simplify(elbows(start, end, [mid[0] + delta[0], mid[1] + delta[1]]));
    }
  }
  return candidate;
}

export function arrowPath(o: ArrowObject, objects: BoardObject[]): { d: string; points: Point2[]; bend?: Point2 } {
  const [start, end] = endpoints(o, objects);
  const a = start.point;
  const b = end.point;
  if (o.path === "straight" && (!faces(start, b) || !faces(end, a))) {
    let p = facingPoint(start, b);
    let q = facingPoint(end, p);
    if (p === a) p = facingPoint(start, q);
    if (q === b) q = facingPoint(end, p);
    return { d: `M ${p} L ${q}`, points: [p, q] };
  }
  const pts: Point2[] = [a];
  const commands: string[] = [`M ${a}`];
  function to(p: Point2): void {
    commands.push(`L ${p}`);
    pts.push(p);
  }
  function quad(c: Point2, p: Point2): void {
    const from = pts[pts.length - 1];
    commands.push(`Q ${c} ${p}`);
    const deviation = distance(c, lerp(from, p, 0.5));
    const steps = clamp(Math.ceil(Math.sqrt(2 * deviation)), 4, 256);
    for (let i = 1; i <= steps; i++) {
      const t = i / steps;
      pts.push(lerp(lerp(from, c, t), lerp(c, p, t), t));
    }
  }
  const curved = o.path === "curve";
  const control = curved ? curveControl(o, start, end) : null;
  const side = curved && !control ? sideCurve(o, start, end) : undefined;
  if (side) {
    for (let i = 1; i < side.points.length; i += 2) quad(side.points[i], side.points[i + 1]);
  } else if (control) {
    quad(control, b);
  } else if (o.path === "elbow" || curved) {
    const corners = curved ? simplify(elbows(start, end, o.bend, true)) : manualElbow(o, start, end);
    for (let i = 1; i < corners.length - 1; i++) {
      const prev = corners[i - 1];
      const p = corners[i];
      const next = corners[i + 1];
      const d1 = distance(p, prev);
      const d2 = distance(p, next);
      let r = clamp(curved ? Infinity : (o.radius ?? 8), 0, Math.min(d1, d2) / 2);
      for (const box of [start.box, end.box]) {
        if (!box) continue;
        const gap = Math.max(box[0] - p[0], p[0] - box[2], box[1] - p[1], p[1] - box[3]);
        r = Math.min(r, Math.max(0, gap));
      }
      if (r) {
        let u = lerp(p, prev, r / d1);
        let v = lerp(p, next, r / d2);
        if (curved) {
          const from = lerp(p, prev, 0.5);
          const dest = lerp(p, next, 0.5);
          const blocked = [start.box, end.box].some(
            box =>
              box &&
              Math.max(from[0], dest[0]) > box[0] &&
              Math.min(from[0], dest[0]) < box[2] &&
              Math.max(from[1], dest[1]) > box[1] &&
              Math.min(from[1], dest[1]) < box[3],
          );
          if (!blocked) {
            u = from;
            v = dest;
          }
        }
        if (o.bend && (curved || !o.elbowPoints)) {
          const onRun = (q: Point2) => Math.abs(distance(p, o.bend!) + distance(o.bend!, q) - distance(p, q)) < 1e-7;
          if (onRun(u)) u = o.bend;
          if (onRun(v)) v = o.bend;
        }
        if (distance(pts[pts.length - 1], u) > 1e-8) to(u);
        quad(p, v);
      } else {
        to(p);
      }
    }
    to(b);
  } else {
    if (o.path === "free") for (const [x, y] of o.points.slice(1, -1)) to([x, y]);
    to(b);
  }
  return { d: commands.join(" "), points: pts, bend: control ? (o.bend ?? undefined) : side?.bend };
}

export function routeTween(from: Point2[], to: Point2[]): (t: number) => Point2[] {
  function measure(points: Point2[]): number[] {
    const lengths = [0];
    for (let i = 1; i < points.length; i++) lengths.push(lengths[i - 1] + distance(points[i - 1], points[i]));
    const total = lengths[lengths.length - 1];
    return lengths.map(n => (total ? n / total : 0));
  }
  const a = measure(from);
  const b = measure(to);
  const times =
    a.length + b.length > 256
      ? Array.from({ length: 257 }, (_, i) => i / 256)
      : [...new Set([...a, ...b])].sort((x, y) => x - y);
  function sample(points: Point2[], lengths: number[]): Point2[] {
    let i = 1;
    return times.map(t => {
      while (i < lengths.length && lengths[i] < t) i++;
      if (i === lengths.length) return points[points.length - 1];
      return lerp(points[i - 1], points[i], (t - lengths[i - 1]) / (lengths[i] - lengths[i - 1] || 1));
    });
  }
  const start = sample(from, a);
  const end = sample(to, b);
  return t => start.map((p, i) => lerp(p, end[i], t));
}

export function route(o: ArrowObject, objects: BoardObject[]): Point2[] {
  return arrowPath(o, objects).points;
}

export type ArrowHead =
  | { kind: "dot"; center: Point2; radius: number }
  | { kind: "open" | "filled"; points: [Point2, Point2, Point2] };

export function arrowHeads(o: ArrowObject, objects: BoardObject[], pts = route(o, objects)): ArrowHead[] {
  const total = pts.reduce((sum, p, i) => (i ? sum + distance(pts[i - 1], p) : 0), 0);
  if (!total) return [];
  const size = Math.min(total * 0.4, Math.max(7, (o.width ?? 2) * 4));
  const heads: ArrowHead[] = [];
  const [startPort, endPort] = endpoints(o, objects);
  const control = o.path === "curve" ? curveControl(o, startPort, endPort) : null;
  const specs: [ArrowTipKind | undefined, number, number][] = [
    [o.headStart, 0, 1],
    [o.headEnd, pts.length - 1, -1],
  ];
  for (const [kind, index, step] of specs) {
    if (!kind || kind === "none") continue;
    const tip = pts[index];
    if (kind === "dot") {
      heads.push({ kind, center: tip, radius: size * 0.32 });
      continue;
    }
    let i = index + step;
    while (i >= 0 && i < pts.length && distance(pts[i], tip) < 1e-8) i += step;
    if (i < 0 || i >= pts.length) continue;
    const from = control && distance(control, tip) > 1e-8 ? control : pts[i];
    const angle = Math.atan2(from[1] - tip[1], from[0] - tip[0]);
    const wing = (offset: number): Point2 => [
      tip[0] + size * Math.cos(angle + offset),
      tip[1] + size * Math.sin(angle + offset),
    ];
    heads.push({ kind, points: [wing(-0.48), tip, wing(0.48)] });
  }
  return heads;
}

export function strokePattern(dash: StrokeDash | undefined, width: number): string {
  if (dash === "dash") return `${width * 4} ${width * 3}`;
  if (dash === "dot") return `0.01 ${width * 2.4}`;
  return "none";
}

export function geometry(o: ShapeObject | ArrowObject, objects: BoardObject[]): SVGElement {
  const width = o.width ?? 2;
  const stroke = safeColor(o.color, "#26363c");
  const style: Record<string, string | number> = {
    stroke,
    "stroke-width": width,
    "stroke-linecap": "round",
    "stroke-linejoin": "round",
  };
  if (o.dash === "dash" || o.dash === "dot") style["stroke-dasharray"] = strokePattern(o.dash, width);
  if (o.type === "arrow") {
    const g = svg("g");
    const path = arrowPath(o, objects);
    g.append(svg("path", { ...style, d: path.d, fill: "none" }));
    let first = Boolean(o.headStart && o.headStart !== "none");
    for (const head of arrowHeads(o, objects, path.points)) {
      if (head.kind === "dot") {
        g.append(svg("circle", { cx: head.center[0], cy: head.center[1], r: head.radius, fill: stroke }));
      } else {
        const filled = head.kind === "filled";
        g.append(
          svg(filled ? "polygon" : "polyline", {
            points: head.points.join(" "),
            stroke,
            "stroke-width": width,
            "stroke-linecap": "round",
            "stroke-linejoin": "round",
            fill: filled ? stroke : "none",
          }),
        );
      }
      const last = g.lastElementChild as SVGElement | null;
      if (last) last.dataset.tip = first ? "headStart" : "headEnd";
      first = false;
    }
    return g;
  }
  style.fill = o.filled && o.shape !== "line" ? safeColor(o.fill, stroke) : "none";
  style["fill-opacity"] = o.fillOpacity ?? 1;
  const { x, y, w, h } = o;
  if (o.shape === "rect" || o.shape === "round") {
    return svg("rect", { ...style, x, y, width: w, height: h, rx: o.shape === "round" ? roundRadius(o) : 0 });
  }
  if (o.shape === "ellipse") {
    return svg("ellipse", { ...style, cx: x + w / 2, cy: y + h / 2, rx: w / 2, ry: h / 2 });
  }
  return svg(o.shape === "line" ? "polyline" : "polygon", { ...style, points: vertices(o).join(" ") });
}
