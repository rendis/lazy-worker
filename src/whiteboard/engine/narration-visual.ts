import { bounds } from "./selection";
import type { BoardObject, Box, InkObject, StrokePoint } from "./types";

/** Interpolate the moving tip by distance, including sparse two-point strokes. */
export function narratedInk(o: InkObject, progress: number): InkObject {
  if (o.points.length < 2) return o;
  const points = o.straight && o.type === "highlight" ? [o.points[0], o.points[o.points.length - 1]] : o.points;
  return { ...o, points: partialPath(points, progress) };
}

export function partialPath(points: StrokePoint[], progress: number): StrokePoint[] {
  const distance = (a: StrokePoint, b: StrokePoint) => Math.hypot(b[0] - a[0], b[1] - a[1]);
  let remaining = progress * points.reduce((sum, p, i) => i ? sum + distance(points[i - 1], p) : sum, 0);
  for (let i = 1; i < points.length; i++) {
    const a = points[i - 1];
    const b = points[i];
    const length = distance(a, b);
    if (length && remaining <= length) {
      const t = remaining / length;
      const tip = b.map((value, k) => (a[k] ?? value) * (1 - t) + value * t) as StrokePoint;
      return [...points.slice(0, i), tip];
    }
    remaining -= length;
  }
  return points;
}

export function revealedLines(lines: string[], progress: number): string[] {
  if (progress >= 1) return lines;
  const counts = lines.map(line => line.match(/\S+/g)?.length ?? 0);
  let left = Math.ceil(progress * counts.reduce((sum, count) => sum + count, 0));
  return lines.map((line, i) => {
    const available = left;
    left -= counts[i];
    if (available <= 0) return "";
    if (available >= counts[i]) return line;
    return line.slice(0, Array.from(line.matchAll(/\S+/g))[available].index);
  });
}

/** Shared phase boundaries for SVG playback and still image capture. */
export function narrationPhases(o: BoardObject, progress: number) {
  const phase = (start: number, end: number) => Math.max(0, Math.min(1, (progress - start) / (end - start)));
  if (o.type === "shape") {
    const edge = o.text ? 0.55 : o.filled ? 0.8 : 1;
    const fill = o.text ? 0.75 : 1;
    return { contour: phase(0, edge), opacity: o.filled ? phase(edge, fill) : 0, words: o.text ? phase(fill, 1) : 0 };
  }
  if (o.type === "arrow") return { contour: phase(0, 0.85), opacity: phase(0.85, 1), words: 0 };
  if (o.type === "note") return { contour: 1, opacity: phase(0, 0.25), words: phase(0.25, 1) };
  return { contour: 1, opacity: progress, words: progress };
}

// Keep the hidden suffix in layout so centered and wrapped lines never jump.
function revealWords(label: Element, progress: number): void {
  if (progress <= 0) {
    label.setAttribute("opacity", "0");
    return;
  }
  const spans = Array.from(label.querySelectorAll("tspan"));
  const lines = spans.map(span => span.textContent ?? "");
  const visible = revealedLines(lines, progress);
  spans.forEach((span, i) => {
    if (!visible[i]) span.setAttribute("opacity", "0");
    else if (visible[i] !== lines[i]) {
      const end = visible[i].length;
      const suffix = document.createElementNS(span.namespaceURI, "tspan");
      suffix.setAttribute("opacity", "0");
      suffix.textContent = lines[i].slice(end);
      span.textContent = lines[i].slice(0, end);
      span.append(suffix);
    }
  });
}

let maskId = 0;

// A mask preserves the original dash pattern as the contour advances.
function maskedTrace(group: SVGElement, contour: Element, box: Box | null, width: number): Element {
  if (!box) return contour;
  const mask = document.createElementNS(group.namespaceURI, "mask");
  mask.id = `narration-mask-${++maskId}`;
  mask.setAttribute("maskUnits", "userSpaceOnUse");
  mask.setAttribute("x", String(box.x - width));
  mask.setAttribute("y", String(box.y - width));
  mask.setAttribute("width", String(box.w + width * 2));
  mask.setAttribute("height", String(box.h + width * 2));
  const trace = contour.cloneNode(false) as Element;
  trace.setAttribute("stroke", "white");
  trace.setAttribute("stroke-width", String(width + 2));
  trace.setAttribute("fill", "none");
  mask.append(trace);
  group.append(mask);
  contour.setAttribute("mask", `url(#${mask.id})`);
  return trace;
}

export function revealVisual(group: SVGElement, o: BoardObject, progress: number, all: BoardObject[]): void {
  const body = group.firstElementChild;
  if (!body) return;
  const phases = narrationPhases(o, progress);
  if (o.type === "image" || o.type === "emoji") {
    group.setAttribute("opacity", String(progress));
  } else if (o.type === "note") {
    body.setAttribute("opacity", String(phases.opacity));
    if (body.nextElementSibling) revealWords(body.nextElementSibling, phases.words);
  } else if (o.type === "text") {
    revealWords(body, progress);
  } else if (o.type === "shape" || o.type === "arrow") {
    const label = body.nextElementSibling;
    const contour = o.type === "arrow" ? body.firstElementChild : body;
    if (contour && phases.contour < 1) {
      const trace = contour.hasAttribute("stroke-dasharray")
        ? maskedTrace(group, contour, o.type === "shape" ? o : bounds([o], all), o.width)
        : contour;
      trace.setAttribute("pathLength", "1");
      trace.setAttribute("stroke-dasharray", `${phases.contour} 1`);
    }
    if (o.type === "arrow") {
      for (const head of body.querySelectorAll("[data-tip]")) {
        head.setAttribute("opacity", String(phases.opacity));
      }
    } else {
      if (o.filled) body.setAttribute("fill-opacity", String(phases.opacity * (o.fillOpacity ?? 1)));
      if (label) revealWords(label, phases.words);
    }
  }
}
