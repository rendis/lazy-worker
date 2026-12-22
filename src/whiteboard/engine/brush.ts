/**
 * Tapered pen, textured graphite pencil, highlighter/tape bands, and Draw & Hold
 * closed-shape recognition built on `perfect-freehand`.
 */
import { getStroke, getStrokePoints } from "perfect-freehand";
import { distance, outline, svg } from "./geometry";
import type { InkObject, Point2, ShapeKind, StrokePoint } from "./types";

const clamp = (value: number | undefined, fallback = 0.5): number =>
  Math.max(0, Math.min(1, Number.isFinite(value) ? value! : fallback));
const midpoint = (a: readonly number[], b: readonly number[]): Point2 => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
const xy = (p: readonly number[]): string =>
  p
    .slice(0, 2)
    .map(v => Math.round(v * 1000) / 1000)
    .join(" ");

function perimeterPath(ring: number[][]): string {
  if (!ring.length) return "";
  const start = midpoint(ring[ring.length - 1], ring[0]);
  const edges = ring.map((p, i) => `Q${xy(p)} ${xy(midpoint(p, ring[(i + 1) % ring.length]))}`);
  return `M${xy(start)} ${edges.join(" ")} Z`;
}

let nextPattern = 0;
const grain = Array.from({ length: 90 }, (_, i) => {
  const x = ((i * 67 + (i % 7) * 21) % 127) / 12;
  const y = ((i * 37 + (i % 5) * 11) % 131) / 12;
  return `M${xy([x, y])}l.4 -.23`;
}).join(" ");

function graphite(group: SVGElement, color: string, origin: readonly number[]): string {
  const id = `wb-graphite-${++nextPattern}`;
  const defs = svg("defs", {});
  const pattern = svg("pattern", {
    id,
    patternUnits: "userSpaceOnUse",
    x: origin[0],
    y: origin[1],
    width: 11,
    height: 11,
  });
  pattern.append(
    svg("rect", { width: 11, height: 11, fill: color, opacity: 0.34 }),
    svg("path", { d: grain, stroke: color, opacity: 0.84, "stroke-width": 0.69, "stroke-linecap": "round" }),
  );
  defs.append(pattern);
  group.append(defs);
  return `url(#${id})`;
}

/** The same grain as `graphite`, for the canvas renderer. */
export function graphitePattern(ctx: CanvasRenderingContext2D, color: string, [x, y]: readonly number[]): CanvasPattern | string {
  const { a, b } = ctx.getTransform();
  const scale = Math.max(1, Math.min(16, Math.ceil(Math.hypot(a, b))));
  const tile = document.createElement("canvas");
  tile.width = tile.height = 11 * scale;
  const grit = tile.getContext("2d");
  const pattern = grit && (() => {
    grit.scale(scale, scale);
    grit.fillStyle = grit.strokeStyle = color;
    grit.globalAlpha = 0.34;
    grit.fillRect(0, 0, 11, 11);
    grit.globalAlpha = 0.84;
    grit.lineWidth = 0.69;
    grit.lineCap = "round";
    grit.stroke(new Path2D(grain));
    return ctx.createPattern(tile, "repeat");
  })();
  if (!pattern) return color;
  pattern.setTransform(new DOMMatrix([1 / scale, 0, 0, 1 / scale, x, y]));
  return pattern;
}

export function bandPath(points: StrokePoint[], width: number, straight: boolean, stability: number): string {
  const ends = [points[0], points[points.length - 1]];
  if (!straight && points.length > 2) {
    const spine = getStrokePoints(points as number[][], { size: width, streamline: stability * 0.75, last: true }).map(
      p => p.point,
    );
    const curves = spine.slice(1, -1).map((p, i) => `Q${xy(p)} ${xy(midpoint(p, spine[i + 2]))}`);
    return `M${xy(ends[0])} ${curves.join(" ")} L${xy(ends[1])}`;
  }
  return `M${xy(ends[0])} L${xy(ends[1])}`;
}

function band(points: StrokePoint[], width: number, color: string, straight: boolean, stability: number, tape: boolean): SVGElement {
  return svg("path", {
    d: bandPath(points, width, straight, stability),
    fill: "none",
    stroke: color,
    "stroke-width": width,
    "stroke-linejoin": "round",
    "stroke-linecap": tape ? "square" : "round",
  });
}

export function inkOutline(points: StrokePoint[], width: number, options: { type: InkObject["type"] }): string {
  const pencil = options.type === "pencil";
  const [ox, oy] = points[0];
  const stylus = points.some(p => (p[2] ?? 0) > 0);
  let velocity = 0.5;
  const samples = points.map((p, i) => {
    if (i) {
      const dt = Math.max(1, (p[3] ?? 0) - (points[i - 1][3] ?? 0) || 16);
      const mix = 1 - Math.exp(-dt / 24);
      velocity += (distance(p, points[i - 1]) / dt - velocity) * mix;
    }
    const force = stylus ? (clamp(p[2], 0) - 0.5) * 0.65 : 0;
    const movement = (0.65 - Math.min(1.5, velocity)) * 0.252;
    return [p[0] - ox, p[1] - oy, clamp(0.5 + force + movement)];
  });
  const taper = width * 3.32;
  const ring = getStroke(samples, {
    size: width,
    thinning: pencil ? 0.24 : 0.56,
    smoothing: 0.58,
    streamline: pencil ? 0.304 : 0.29,
    simulatePressure: false,
    last: true,
    start: { taper },
    end: pencil ? { taper: 0, cap: false } : { taper: taper * 1.4 },
  });
  return perimeterPath(ring.map(([x, y]) => [x + ox, y + oy]));
}

export function stroke(o: InkObject): SVGElement {
  const { points = [], type } = o;
  const tape = type === "tape";
  const highlight = type === "highlight";
  const pencil = type === "pencil";
  const defaultWidth = tape ? 24 : highlight ? 17 : pencil ? 2 : 2.6;
  const width = Number.isFinite(o.width) && o.width > 0 ? o.width : defaultWidth;
  const fallback = highlight ? "#ffdc41" : tape ? "#6aa59b" : pencil ? "#474641" : "#cd413d";
  const color = /^#(?:[a-f\d]{3}|[a-f\d]{6})$/i.test(o.color) ? o.color : fallback;
  const opacity = tape ? (o.revealed ? 0.15 : 1) : clamp(o.opacity, highlight ? 0.38 : pencil ? 0.9 : 1);
  const group = svg("g", { opacity });
  if (!points.length) return group;

  if (points.length === 1 || points.every(p => distance(p, points[0]) < 0.01)) {
    const [x, y] = points[0];
    const fill = pencil ? graphite(group, color, points[0]) : color;
    group.append(
      tape
        ? svg("rect", { x: x - width / 2, y: y - width / 2, width, height: width, fill })
        : svg("circle", { cx: x, cy: y, r: width / 2, fill }),
    );
  } else if (tape || highlight) {
    group.append(band(points, width, color, Boolean(o.straight), clamp(o.stability, 0.38), tape));
  } else {
    const fill = pencil ? graphite(group, color, points[0]) : color;
    group.append(svg("path", { d: inkOutline(points, width, o), fill }));
  }
  return group;
}

function edgeDistance(p: Point2, a: Point2, b: Point2): number {
  const dx = b[0] - a[0];
  const dy = b[1] - a[1];
  const t = Math.max(0, Math.min(1, ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy || 1)));
  return distance(p, [a[0] + dx * t, a[1] + dy * t]);
}

function recognizeBasic(points: readonly StrokePoint[]): ShapeKind | null {
  if (points.length < 4) return null;
  let left = Infinity;
  let top = Infinity;
  let right = -Infinity;
  let bottom = -Infinity;
  for (const [x, y] of points) {
    left = Math.min(left, x);
    right = Math.max(right, x);
    top = Math.min(top, y);
    bottom = Math.max(bottom, y);
  }
  const w = right - left;
  const h = bottom - top;
  if (Math.min(w, h) < 10) return null;
  const ring: Point2[] = points.map(([x, y]) => [(x - left) / w, (y - top) / h]);
  if (distance(ring[0], ring[ring.length - 1]) > 0.23) return null;
  let area = 0;
  let perim = 0;
  let radialError = 0;
  let edgeError = 0;
  for (let i = 0; i < ring.length; i++) {
    const a = ring[i];
    const b = ring[(i + 1) % ring.length];
    const length = distance(a, b);
    const [x, y] = midpoint(a, b);
    area += (a[0] * b[1] - a[1] * b[0]) / 2;
    perim += length;
    radialError += length * Math.abs(Math.hypot(x - 0.5, y - 0.5) - 0.5);
    edgeError += length * Math.min(x, 1 - x, y, 1 - y);
  }
  area = Math.abs(area);
  if (perim > 4.8 || perim < 2.7) return null;
  if (area > 0.84 && edgeError / perim < 0.045) return "rect";
  if (area > 0.67 && area < 0.87 && radialError / perim < 0.044) return "ellipse";
  if (area < 0.37 || area > 0.61) return null;

  const farthest = (from: Point2) => ring.reduce((best, p) => (distance(p, from) > distance(best, from) ? p : best));
  const a = farthest(ring[0]);
  const b = farthest(a);
  const c = ring.reduce((best, p) => (edgeDistance(p, a, b) > edgeDistance(best, a, b) ? p : best));
  const fits = ring.every(p => Math.min(edgeDistance(p, a, b), edgeDistance(p, b, c), edgeDistance(p, c, a)) < 0.1);
  return fits ? "triangle" : null;
}

function pointBounds(points: readonly StrokePoint[]): { left: number; top: number; w: number; h: number } {
  let left = Infinity;
  let right = -Infinity;
  let top = Infinity;
  let bottom = -Infinity;
  for (const [x, y] of points) {
    left = Math.min(left, x);
    right = Math.max(right, x);
    top = Math.min(top, y);
    bottom = Math.max(bottom, y);
  }
  return { left, top, w: right - left, h: bottom - top };
}

function samples(points: Point2[]): { path: Point2[]; length: number } | null {
  const lengths = [0];
  for (let i = 1; i < points.length; i++) lengths.push(lengths[i - 1] + distance(points[i - 1], points[i]));
  const length = lengths[lengths.length - 1];
  if (length < 2.35 || length > 6) return null;
  let i = 1;
  const path = Array.from({ length: 65 }, (_, k): Point2 => {
    const at = (length * k) / 64;
    while (i < points.length - 1 && lengths[i] < at) i++;
    const t = (at - lengths[i - 1]) / (lengths[i] - lengths[i - 1] || 1);
    return [
      points[i - 1][0] + t * (points[i][0] - points[i - 1][0]),
      points[i - 1][1] + t * (points[i][1] - points[i - 1][1]),
    ];
  });
  return { path, length };
}

const models: [ShapeKind, { path: Point2[]; length: number }][] = (
  ["rect", "ellipse", "triangle", "diamond", "star"] as const
)
  .map((shape): [ShapeKind, { path: Point2[]; length: number } | null] => {
    const edge = outline({ x: 0, y: 0, w: 1, h: 1, shape });
    return [shape, samples([...edge, edge[0]])];
  })
  .filter((entry): entry is [ShapeKind, { path: Point2[]; length: number }] => entry[1] !== null);

function error(from: Point2[], to: Point2[]): number {
  let sum = 0;
  for (const [x, y] of from) {
    let nearestSq = Infinity;
    for (const [a, b] of to) nearestSq = Math.min(nearestSq, (x - a) ** 2 + (y - b) ** 2);
    if (nearestSq > 0.23 ** 2) return Infinity;
    sum += Math.sqrt(nearestSq);
  }
  return sum / from.length;
}

export function recognize(points: readonly StrokePoint[]): ShapeKind | null {
  if (points.length < 4) return null;
  const { left, top, w, h } = pointBounds(points);
  if (Math.min(w, h) < 10) return null;
  const sample = samples(points.map(([x, y]): Point2 => [(x - left) / w, (y - top) / h]));
  if (!sample) return null;
  let match: ShapeKind | null = null;
  let best = 0.085;
  for (const [shape, model] of models) {
    const score =
      (error(sample.path, model.path) + error(model.path, sample.path)) / 2 +
      0.035 * Math.abs(sample.length / model.length - 1);
    if (score < best) {
      match = shape;
      best = score;
    }
  }
  return match || recognizeBasic(points);
}
