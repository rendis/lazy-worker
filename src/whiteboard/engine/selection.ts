/**
 * Hit testing, rectangular & freeform lasso containment, analytic swept-capsule
 * partial erasing, whole-stroke erasing, transforms, and flat grouping.
 */
import { arrowHeads, distance, outline, rotate, route } from "./geometry";
import { INK_TYPES, isBoxObject, type ArrowObject, type BoardObject, type Box, type InkObject, type Point2, type RotatedBox, type ShapeObject, type StrokePoint } from "./types";

const EPS = 1e-9;
const dot = (a: readonly number[], b: readonly number[]): number => a[0] * b[0] + a[1] * b[1];
const sub = (a: readonly number[], b: readonly number[]): Point2 => [a[0] - b[0], a[1] - b[1]];
const cross = (a: readonly number[], b: readonly number[]): number => a[0] * b[1] - a[1] * b[0];
const clamp = (n: number): number => Math.max(0, Math.min(1, n));

function interpolate(a: StrokePoint, b: StrokePoint, t: number): StrokePoint {
  if (t <= 0) return a;
  if (t >= 1) return b;
  const len = Math.min(a.length, b.length);
  const out: number[] = [];
  for (let i = 0; i < len; i++) out.push((a[i] ?? 0) + ((b[i] ?? 0) - (a[i] ?? 0)) * t);
  return out as StrokePoint;
}

function distanceToSegment(p: readonly number[], a: readonly number[], b: readonly number[]): number {
  const axis = sub(b, a);
  const t = clamp(dot(sub(p, a), axis) / (dot(axis, axis) || 1));
  return Math.hypot(p[0] - a[0] - axis[0] * t, p[1] - a[1] - axis[1] * t);
}

export function insidePolygon(p: readonly number[], polygon: readonly (readonly number[])[]): boolean {
  let result = false;
  for (let i = 0, prev = polygon.length - 1; i < polygon.length; prev = i++) {
    const a = polygon[prev];
    const b = polygon[i];
    if (distanceToSegment(p, a, b) < EPS) return true;
    if (a[1] > p[1] !== b[1] > p[1] && p[0] - a[0] < ((p[1] - a[1]) * (b[0] - a[0])) / (b[1] - a[1])) {
      result = !result;
    }
  }
  return result;
}

function segments<T>(points: readonly T[], closed = false): [T, T][] {
  if (points.length < 2) return points.map(p => [p, p]);
  const edges: [T, T][] = points.slice(1).map((p, i) => [points[i], p]);
  if (closed) edges.push([points[points.length - 1], points[0]]);
  return edges;
}

function circleInterval(a: readonly number[], b: readonly number[], c: readonly number[], radius: number): Point2 | null {
  const axis = sub(b, a);
  const offset = sub(c, a);
  const length2 = dot(axis, axis);
  if (!length2) return dot(offset, offset) <= radius * radius ? [0, 1] : null;
  const perpendicular = cross(offset, axis) / Math.sqrt(length2);
  const gap = radius * radius - perpendicular * perpendicular;
  if (gap < 0) return null;
  const middle = dot(offset, axis) / length2;
  const half = Math.sqrt(gap / length2);
  return [middle - half, middle + half];
}

function clipRange(range: Point2, origin: number, velocity: number, a: number, b: number): boolean {
  if (!velocity) return origin >= a && origin <= b;
  const t1 = (a - origin) / velocity;
  const t2 = (b - origin) / velocity;
  range[0] = Math.max(range[0], Math.min(t1, t2));
  range[1] = Math.min(range[1], Math.max(t1, t2));
  return range[0] <= range[1];
}

function capsuleInterval(
  a: readonly number[],
  b: readonly number[],
  c: readonly number[],
  d: readonly number[],
  radius: number,
): Point2 | null {
  if (
    Math.max(a[0], b[0]) < Math.min(c[0], d[0]) - radius ||
    Math.max(c[0], d[0]) < Math.min(a[0], b[0]) - radius ||
    Math.max(a[1], b[1]) < Math.min(c[1], d[1]) - radius ||
    Math.max(c[1], d[1]) < Math.min(a[1], b[1]) - radius
  ) {
    return null;
  }
  const intervals: (Point2 | null)[] = [circleInterval(a, b, c, radius)];
  const axis = sub(d, c);
  const length = Math.hypot(axis[0], axis[1]);
  if (length) {
    intervals.push(circleInterval(a, b, d, radius));
    const unit: Point2 = [axis[0] / length, axis[1] / length];
    const position = sub(a, c);
    const velocity = sub(b, a);
    const strip: Point2 = [0, 1];
    if (
      clipRange(strip, dot(position, unit), dot(velocity, unit), 0, length) &&
      clipRange(strip, cross(position, unit), cross(velocity, unit), -radius, radius)
    ) {
      intervals.push(strip);
    }
  }
  const touching = intervals.filter((interval): interval is Point2 => Boolean(interval && interval[1] >= 0 && interval[0] <= 1));
  if (!touching.length) return null;
  return [clamp(Math.min(...touching.map(i => i[0]))), clamp(Math.max(...touching.map(i => i[1])))];
}

export function boxCorners(o: { x: number; y: number; w: number; h: number; angle?: number }): Point2[] {
  const c: Point2 = [o.x + o.w / 2, o.y + o.h / 2];
  return (
    [
      [o.x, o.y],
      [o.x + o.w, o.y],
      [o.x + o.w, o.y + o.h],
      [o.x, o.y + o.h],
    ] as Point2[]
  ).map(p => rotate(p, c, o.angle));
}

/** Float noise from moving a stroke would triple its stored size. */
const round = (n: number): number => Math.round(n * 1e4) / 1e4;

export function transform<T extends BoardObject>(objects: T[], from: Box, to: Box, degrees = 0): T[] {
  const sx = from.w ? to.w / from.w : 1;
  const sy = from.h ? to.h / from.h : 1;
  const center: Point2 = [to.x + to.w / 2, to.y + to.h / 2];
  const map = <P extends readonly number[]>(p: P): P => {
    const [x, y, ...rest] = rotate(
      [to.x + (p[0] - from.x) * sx, to.y + (p[1] - from.y) * sy, ...p.slice(2)] as readonly number[],
      center,
      degrees,
    );
    return [round(x), round(y), ...rest] as unknown as P;
  };
  return objects.map(o => {
    if (o.locked) return o;
    if (!isBoxObject(o)) {
      if (o.type === "arrow") {
        const result: ArrowObject = {
          ...o,
          width: o.width * Math.sqrt(Math.abs(sx * sy)),
          points: o.points.map(map),
        };
        if (o.bend) result.bend = map(o.bend);
        if (o.elbowPoints) result.elbowPoints = o.elbowPoints.map(map);
        return result as unknown as T;
      }
      const result: InkObject = {
        ...o,
        width: o.width * Math.sqrt(Math.abs(sx * sy)),
        points: o.points.map(map),
      };
      if (degrees) result.frameAngle = ((o.frameAngle || 0) + degrees) % 360;
      return result as unknown as T;
    }
    const result = { ...o };
    if (o.type === "shape") {
      (result as ShapeObject).width = o.width * Math.sqrt(Math.abs(sx * sy));
      if (o.rawPoints) (result as ShapeObject).rawPoints = o.rawPoints.map(map);
    }
    const [cx, cy] = map<Point2>([o.x + o.w / 2, o.y + o.h / 2]);
    const angle = ((o.angle || 0) * Math.PI) / 180;
    const dx = sx * Math.cos(angle);
    const dy = sy * Math.sin(angle);
    const baselineScale = sx === sy ? Math.abs(sx) : Math.hypot(dx, dy);
    result.w = o.w * baselineScale;
    result.h =
      o.h *
      (baselineScale
        ? Math.abs(sx * sy) / baselineScale
        : Math.hypot(sx * Math.sin(angle), sy * Math.cos(angle)));
    result.x = cx - result.w / 2;
    result.y = cy - result.h / 2;
    result.angle = (sx === sy ? o.angle || 0 : (Math.atan2(dy, dx) * 180) / Math.PI) + degrees;
    return result as unknown as T;
  });
}

/** Move a whole display layer in logical points, including locked objects. Keep UUIDs
 * for groups, links and arrow anchors. Assign a fresh creation range independent of z-order. */
export function fitDisplayMarks(
  objects: BoardObject[],
  { scale, offsetX, offsetY }: { scale: number; offsetX: number; offsetY: number },
  allocate: () => number,
): BoardObject[] {
  const sequence = new Map([...objects].sort((a, b) => a.createdSeq - b.createdSeq).map(o => [o.id, allocate()]));
  const fitted = transform(
    objects.map(o => ({ ...o, locked: false })),
    { x: 0, y: 0, w: 1, h: 1 },
    { x: offsetX, y: offsetY, w: scale, h: scale },
  );
  return fitted.map((o, i) => {
    if ("size" in o && o.size !== undefined) o.size *= scale;
    if ("radius" in o) o.radius *= scale;
    if (o.type === "text" && o.borderWidth !== undefined) o.borderWidth *= scale;
    return { ...o, locked: objects[i].locked, createdSeq: sequence.get(o.id)! };
  });
}

function inkPoints(o: InkObject): StrokePoint[] {
  if (o.straight && (o.type === "tape" || o.type === "highlight") && o.points.length > 1) {
    return [o.points[0], o.points[o.points.length - 1]];
  }
  return o.points;
}

type HitPart = { points: readonly (readonly number[])[]; radius: number; closed?: boolean };

function tapeParts(points: StrokePoint[], radius: number): HitPart[] {
  if (!points.length) return [];
  const parts: HitPart[] = [{ points, radius }];
  for (const reverse of [false, true]) {
    const tip = reverse ? points[points.length - 1] : points[0];
    let neighbor: StrokePoint | undefined;
    for (let offset = 1; offset < points.length; offset++) {
      const p = points[reverse ? points.length - 1 - offset : offset];
      if (distance(tip, p) > EPS) {
        neighbor = p;
        break;
      }
    }
    if (!neighbor) {
      const [x, y] = tip;
      return [
        {
          points: [
            [x - radius, y - radius],
            [x + radius, y - radius],
            [x + radius, y + radius],
            [x - radius, y + radius],
          ],
          radius: 0,
          closed: true,
        },
      ];
    }
    const axis = sub(tip, neighbor);
    const scale = radius / Math.hypot(axis[0], axis[1]);
    const along: Point2 = [axis[0] * scale, axis[1] * scale];
    const side: Point2 = [-along[1], along[0]];
    const cap: Point2[] = (
      [
        [0, -1],
        [1, -1],
        [1, 1],
        [0, 1],
      ] as Point2[]
    ).map(([u, v]) => [tip[0] + u * along[0] + v * side[0], tip[1] + u * along[1] + v * side[1]]);
    parts.push({ points: cap, radius: 0, closed: true });
  }
  return parts;
}

function parts(o: BoardObject, all: BoardObject[]): HitPart[] {
  const radius = ("width" in o ? o.width || 0 : 0) / 2;
  if (o.type === "tape") return tapeParts(inkPoints(o), radius);
  if (INK_TYPES.has(o.type)) return [{ points: inkPoints(o as InkObject), radius }];
  if (o.type === "arrow") {
    const shaft = route(o, all);
    const heads: HitPart[] = arrowHeads(o, all, shaft).map(head =>
      head.kind === "dot"
        ? { points: [head.center], radius: head.radius }
        : { points: head.points, radius, closed: head.kind === "filled" },
    );
    return [{ points: shaft, radius }, ...heads];
  }
  if (o.type === "shape") return [{ points: outline(o), radius, closed: o.shape !== "line" }];
  if (!isBoxObject(o)) return [{ points: o.points, radius }];
  return [{ points: boxCorners(o), radius: 0, closed: true }];
}

export function selectionFrame(objects: BoardObject[], all: BoardObject[], groupAngle = 0): RotatedBox | null {
  if (!objects.length) return null;
  const o = objects[0];
  if (objects.length === 1 && !("points" in o)) return { x: o.x, y: o.y, w: o.w, h: o.h, angle: o.angle || 0 };
  const angle = objects.length === 1 ? ("frameAngle" in o ? o.frameAngle || 0 : 0) : groupAngle;
  const b = bounds(objects, all, angle);
  return b ? { ...b, angle } : null;
}

// Objects are immutable, so a box holds for as long as the object does. Connectors depend on their targets.
const boxes = new WeakMap<BoardObject, Box | null>();

function ownBounds(o: BoardObject, all: BoardObject[]): Box | null {
  if (o.type === "arrow") return measure([o], all);
  let box = boxes.get(o);
  if (box === undefined) boxes.set(o, (box = measure([o], all)));
  return box;
}

/** True when a segment stays further than `gap` from the box. */
const misses = (b: Box | null, p: readonly number[], q: readonly number[], gap: number): boolean =>
  !b ||
  Math.max(p[0], q[0]) < b.x - gap ||
  Math.min(p[0], q[0]) > b.x + b.w + gap ||
  Math.max(p[1], q[1]) < b.y - gap ||
  Math.min(p[1], q[1]) > b.y + b.h + gap;

export function bounds(objects: BoardObject[], all: BoardObject[] = objects, angle = 0): Box | null {
  if (angle) return measure(objects, all, angle);
  let left = Infinity;
  let right = -Infinity;
  let top = Infinity;
  let bottom = -Infinity;
  for (const o of objects) {
    const b = ownBounds(o, all);
    if (!b) continue;
    left = Math.min(left, b.x);
    right = Math.max(right, b.x + b.w);
    top = Math.min(top, b.y);
    bottom = Math.max(bottom, b.y + b.h);
  }
  return left === Infinity ? null : { x: left, y: top, w: right - left, h: bottom - top };
}

function measure(objects: BoardObject[], all: BoardObject[], angle = 0): Box | null {
  let left = Infinity;
  let right = -Infinity;
  let top = Infinity;
  let bottom = -Infinity;
  for (const o of objects) {
    for (const { points, radius } of parts(o, all)) {
      for (const point of points) {
        const [x, y] = angle ? rotate([point[0], point[1]] as Point2, [0, 0], -angle) : point;
        left = Math.min(left, x - radius);
        right = Math.max(right, x + radius);
        top = Math.min(top, y - radius);
        bottom = Math.max(bottom, y + radius);
      }
    }
  }
  if (left === Infinity) return null;
  const w = right - left;
  const h = bottom - top;
  if (!angle) return { x: left, y: top, w, h };
  const [cx, cy] = rotate([left + w / 2, top + h / 2] as Point2, [0, 0], angle);
  return { x: cx - w / 2, y: cy - h / 2, w, h };
}

export function hit(objects: BoardObject[], p: Point2, tolerance = 0, scene = objects): BoardObject | null {
  for (let i = objects.length - 1; i >= 0; i--) {
    if (objects[i].type !== "arrow" && misses(ownBounds(objects[i], scene), p, p, tolerance)) continue;
    for (const part of parts(objects[i], scene)) {
      if (part.closed && insidePolygon(p, part.points)) return objects[i];
      if (segments(part.points, part.closed).some(([a, b]) => distanceToSegment(p, a, b) <= part.radius + tolerance)) {
        return objects[i];
      }
    }
  }
  return null;
}

function enclosed(
  a: readonly number[],
  b: readonly number[],
  radius: number,
  polygon: readonly Point2[],
  edges: [Point2, Point2][],
): boolean {
  if (!insidePolygon(a, polygon) || !insidePolygon(b, polygon)) return false;
  const axis = sub(b, a);
  const cuts = [0, 1];
  for (const [c, d] of edges) {
    if (radius > EPS && capsuleInterval(a, b, c, d, radius - EPS)) return false;
    const side = sub(d, c);
    const offset = sub(c, a);
    const determinant = cross(axis, side);
    if (!determinant) continue;
    const t = cross(offset, side) / determinant;
    const u = cross(offset, axis) / determinant;
    if (t > 0 && t < 1 && u >= 0 && u <= 1) cuts.push(t);
  }
  if (cuts.length === 2) return insidePolygon(interpolate(a as StrokePoint, b as StrokePoint, 0.5), polygon);
  cuts.sort((x, y) => x - y);
  return cuts.slice(1).every((t, i) => insidePolygon(interpolate(a as StrokePoint, b as StrokePoint, (cuts[i] + t) / 2), polygon));
}

export type TextLineBox = { x: number; y: number; width: number; height: number };

export function lasso(
  objects: BoardObject[],
  polygon: readonly Point2[],
  all: BoardObject[] = objects,
  visibleText?: Map<string, TextLineBox[]>,
): BoardObject[] {
  if (polygon.length < 3) return [];
  const edges = segments(polygon, true);
  return objects.filter(o => {
    if (o.type === "text" && !o.language && (!o.fill || o.fill === "none") && visibleText?.has(o.id)) {
      const lines = (visibleText.get(o.id) ?? []).filter(b => b.width && b.y < o.h && b.y + b.height > 0);
      if (lines.length) {
        return lines.every(b => {
          const c: Point2 = [o.x + o.w / 2, o.y + o.h / 2];
          const at = (t: number): Point2 => rotate([o.x + b.x + b.width * t, o.y + b.y + b.height / 2], c, o.angle);
          return enclosed(at(0.25), at(0.75), 0, polygon, edges);
        });
      }
    }
    return parts(o, all).every(
      part =>
        part.points.length > 0 &&
        segments(part.points, part.closed).every(([a, b]) => enclosed(a, b, part.radius, polygon, edges)),
    );
  });
}

function touched(part: HitPart, sweep: [readonly number[], readonly number[]][], radius: number, filled: boolean): boolean {
  if (filled && part.closed && sweep.some(([p]) => insidePolygon(p, part.points))) return true;
  return segments(part.points, part.closed).some(([a, b]) =>
    sweep.some(([c, d]) => capsuleInterval(a, b, c, d, radius + part.radius) !== null),
  );
}

export const canErase = (o: BoardObject): boolean => !o.locked && INK_TYPES.has(o.type);

function cutStroke(
  o: BoardObject,
  c: readonly number[],
  d: readonly number[],
  radius: number,
  allocSeq?: () => number,
): BoardObject[] {
  if (!canErase(o)) return [o];
  const inkObj = o as InkObject;
  if (misses(ownBounds(o, []), c, d, radius)) return [o];
  const points = inkPoints(inkObj);
  const reach = radius + (inkObj.width || 0) / 2;
  const pieces: BoardObject[] = [];
  let current: StrokePoint[] = [];
  let changed = false;
  const flush = () => {
    if (current.length > 1) {
      const isSplitTail = pieces.length > 0;
      pieces.push({
        ...inkObj,
        points: current,
        id: isSplitTail ? crypto.randomUUID() : inkObj.id,
        createdSeq: isSplitTail && allocSeq ? allocSeq() : inkObj.createdSeq,
      });
    }
    current = [];
  };
  for (const [a, b] of segments(points)) {
    const cut = capsuleInterval(a, b, c, d, reach);
    if (!current.length) current.push(a);
    if (!cut || cut[1] - cut[0] < EPS) {
      current.push(b);
      continue;
    }
    changed = true;
    if (cut[0] > EPS) current.push(interpolate(a, b, cut[0]));
    flush();
    if (cut[1] < 1 - EPS) current.push(interpolate(a, b, cut[1]), b);
  }
  if (!changed) return [o];
  flush();
  return pieces;
}

export function erase(
  objects: BoardObject[],
  points: readonly (readonly number[])[],
  radius: number,
  partial = false,
  allocSeq?: () => number,
): BoardObject[] {
  const sweep = segments(points);
  if (partial) {
    return sweep.reduce(
      (scene, [a, b]) => scene.flatMap(o => cutStroke(o, a, b, Math.max(0, radius), allocSeq)),
      objects,
    );
  }
  return objects.filter(
    o => !canErase(o) || !parts(o, objects).some(part => touched(part, sweep, Math.max(0, radius), true)),
  );
}

export function groupCommand(items: BoardObject[]): "group" | "ungroup" | null {
  if (items.length < 2 || items.some(o => o.locked)) return null;
  return items[0].groupId && items.every(o => o.groupId === items[0].groupId) ? "ungroup" : "group";
}

export function selectionIds(items: BoardObject[], scene: BoardObject[]): string[] {
  const ids = new Set(items.map(o => o.id));
  const groups = new Set(items.map(o => o.groupId).filter((g): g is string => Boolean(g)));
  if (groups.size) for (const o of scene) if (o.groupId && groups.has(o.groupId)) ids.add(o.id);
  return [...ids];
}
