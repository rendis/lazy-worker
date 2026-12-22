/**
 * Rendering in document coordinates, viewport projection, undo/redo history,
 * and CSP-safe Canvas2D PNG rasterization (omitting paper on Screen).
 */
import { bandPath, graphitePattern, inkOutline, stroke } from "./brush";
import { codeBackground, lineHighlight } from "./code";
import { contrast, displayStyle, opposite } from "./contrast";
import { arrowHeads, arrowPath, foldSize, geometry, outline, strokePattern, svg } from "./geometry";
import { showMedia } from "./media";
import { narratedInk, narrationPhases, partialPath, revealedLines, revealVisual } from "./narration-visual";
import { bounds } from "./selection";
import { lookupSticker, renderStickerSvg } from "./stickers";
import {
  hasTextFields,
  type BoardObject,
  type BoardState,
  type Box,
  type NoteObject,
  type PaperStyle,
  type Point2,
  type RotatedBox,
  type Viewport,
} from "./types";
import { canvasFont, codeRows, fontStack, layoutTextLines, lettering, textBorder, typography } from "./writing";

function stickyNote({ x, y, w, h, fill }: NoteObject): SVGElement {
  const fold = foldSize({ w, h });
  const edge = w - fold;
  const base = h - fold;
  const paperEl = svg("g", { transform: `translate(${x} ${y})` });
  const sheet = `M0 0H${w}V${base}L${edge} ${h}H0Z`;
  const corner = `M${edge} ${h}Q${edge + fold * 0.18} ${h - fold * 0.42} ${edge} ${base}Q${w - fold * 0.42} ${base + fold * 0.18} ${w} ${base}Z`;
  paperEl.append(
    svg("path", {
      d: sheet,
      fill,
      style: "filter:drop-shadow(0 1px 1px #24180524) drop-shadow(1px 5px 5px #24180526)",
    }),
    svg("path", { d: corner, fill, style: "filter:drop-shadow(-1px -2px 2px #36210438)" }),
    svg("path", { d: corner, fill: "#ffffff", opacity: 0.46 }),
  );
  return paperEl;
}

export function visual(o: BoardObject, all: BoardObject[], editing = false, background: string | null = null): SVGElement {
  const styled = displayStyle(o, background);
  const g = svg("g", { "data-object": styled.id });
  const progress = styled.type === "tape" ? 1 : styled.narrationProgress ?? 1;
  if (progress <= 0) return g;
  if (!("points" in styled) && styled.angle) {
    g.setAttribute("transform", `rotate(${styled.angle} ${styled.x + styled.w / 2} ${styled.y + styled.h / 2})`);
  }
  if (styled.type === "shape" || styled.type === "arrow") {
    g.append(geometry(styled, all));
  } else if (styled.type === "emoji") {
    const size = Math.min(styled.w, styled.h) * 0.78;
    g.append(
      svg(
        "text",
        {
          x: styled.x + styled.w / 2,
          y: styled.y + styled.h / 2 + size * 0.33,
          "text-anchor": "middle",
          "font-size": size,
          "font-family": "Apple Color Emoji, Segoe UI Emoji, Noto Color Emoji, sans-serif",
        },
        styled.glyph,
      ),
    );
  } else if (styled.type === "image") {
    const sticker = lookupSticker(styled.src);
    if (sticker) {
      g.append(renderStickerSvg(sticker, { x: styled.x, y: styled.y, w: styled.w, h: styled.h }));
    } else {
      const image = svg("image", {
        x: styled.x,
        y: styled.y,
        width: styled.w,
        height: styled.h,
        preserveAspectRatio: "none",
      }) as SVGImageElement;
      showMedia(image, styled.src, Boolean(styled.animated));
      g.append(image);
    }
  } else if (styled.type === "note") {
    g.append(stickyNote(styled));
  } else if ("points" in styled) {
    const ink = stroke(progress < 1 ? narratedInk(styled, progress) : styled);
    if (styled.type === "highlight" && styled.color && background && contrast(styled.color, background) < 1.15) {
      const target = opposite(background) === "#000000" ? 0 : 255;
      const tint = (styled.color.slice(1).match(/../g) ?? ["ff", "f1", "00"]).map(pair =>
        Math.round(0.68 * parseInt(pair, 16) + 0.32 * target),
      );
      const mark = ink.firstElementChild;
      if (mark) mark.setAttribute(mark.localName === "circle" ? "fill" : "stroke", `rgb(${tint.join(",")})`);
    }
    g.append(ink);
  }
  if (!editing && hasTextFields(styled) && styled.text) {
    g.append(lettering(styled));
  }
  if (progress < 1) revealVisual(g, styled, progress, all);
  return g;
}

export function paper(surface: SVGElement, p: PaperStyle, view: Viewport): void {
  const { x, y, zoom } = view;
  const space = 20 * zoom;
  const step = space * 2 ** Math.max(0, Math.ceil(Math.log2(7 / space)));
  const color = p.color;
  const light = [1, 3, 5].reduce((sum, k) => sum + parseInt(color.slice(k, k + 2), 16), 0) > 380;
  const line = light ? "#48412d29" : "#ffffff40";
  const pattern = svg("pattern", {
    id: "page-pattern",
    x: x % step,
    y: y % step,
    width: step,
    height: step,
    patternUnits: "userSpaceOnUse",
  });
  if (p.pattern === "dots") {
    pattern.append(svg("circle", { cx: step / 2, cy: step / 2, r: Math.min(2, Math.max(0.75, zoom)), fill: line }));
  }
  if (p.pattern === "grid") {
    pattern.append(svg("path", { d: `M0 ${step}V0H${step}`, stroke: line, fill: "none", "stroke-width": 1.4 }));
  }
  surface.replaceChildren(
    svg("defs", {}, pattern),
    svg("rect", { width: "100%", height: "100%", fill: color }),
    svg("rect", { width: "100%", height: "100%", fill: "url(#page-pattern)" }),
  );
}

export function world([x, y]: readonly [number, number], v: Viewport): Point2 {
  return [(x - v.x) / v.zoom, (y - v.y) / v.zoom];
}

export function client([x, y]: readonly [number, number], v: Viewport): Point2 {
  return [x * v.zoom + v.x, y * v.zoom + v.y];
}

export function visible(o: BoardObject, all: BoardObject[], box: Box): boolean {
  return overlaps(bounds([o], all), box);
}

export const overlaps = (b: Box | null, box: Box): boolean =>
  Boolean(b && b.x + b.w >= box.x && b.y + b.h >= box.y && b.x <= box.x + box.w && b.y <= box.y + box.h);

export function zoomAt(v: Viewport, p: Point2, level: number): Viewport {
  const [x, y] = world(p, v);
  const zoom = Math.max(0.00001, Math.min(64, level));
  return { zoom, x: p[0] - x * zoom, y: p[1] - y * zoom };
}

export type HistoryStack<T> = {
  readonly state: T;
  readonly dirty: boolean;
  readonly undoable: boolean;
  readonly redoable: boolean;
  push(next: T): void;
  /** Replace the current state without adding a step. */
  amend(next: T): void;
  undo(): boolean;
  redo(): boolean;
  markSaved(snapshot?: T): void;
};

export function history<T>(initial: T): HistoryStack<T> {
  let now = initial;
  let saved = initial;
  const past: T[] = [];
  const future: T[] = [];
  function swap(src: T[], dest: T[]): boolean {
    if (!src.length) return false;
    dest.push(now);
    now = src.pop()!;
    return true;
  }
  return {
    get state() {
      return now;
    },
    get dirty() {
      return now !== saved;
    },
    get undoable() {
      return past.length > 0;
    },
    get redoable() {
      return future.length > 0;
    },
    push(next: T) {
      if (now === next) return;
      past.push(now);
      if (past.length > 150) past.shift();
      future.length = 0;
      now = next;
    },
    amend(next: T) {
      now = next;
    },
    undo: () => swap(past, future),
    redo: () => swap(future, past),
    markSaved(snapshot: T = now) {
      saved = snapshot;
    },
  };
}

type CaptureOptions = {
  includePaper: boolean;
  /** Keep hidden narration targets available to connector routing. */
  anchorScene?: BoardObject[];
};

const MAX_PIXELS = 16_000_000;
const MAX_SIDE = 8192;

/** The requested scale, or the largest one that still produces an image. */
export function fitScale({ w, h }: Box, scale: number): number {
  // The margin covers rounding each side up to a whole pixel.
  const limit = 0.998 * Math.min(MAX_SIDE / Math.max(w, h), Math.sqrt(MAX_PIXELS / (w * h)));
  return Math.min(scale, limit);
}

/**
 * Renders the document region directly onto a 2D canvas without creating any
 * `blob:` or `data:` image URLs (100% compliant with Lazy Worker's strict CSP).
 * Pass `includePaper: false` on Screen so captures stay transparent over desktop pixels.
 */
export async function renderToCanvas(
  doc: BoardState,
  box: Box & { angle?: number },
  scale: number,
  options: CaptureOptions = { includePaper: true },
): Promise<HTMLCanvasElement> {
  const w = Math.ceil(box.w * scale);
  const h = Math.ceil(box.h * scale);
  if (!(w > 0 && h > 0) || w * h > MAX_PIXELS || Math.max(w, h) > MAX_SIDE) {
    throw new Error("exportRegionTooLarge");
  }
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("canvasUnavailable");

  const background = options.includePaper ? doc.paper.color : null;
  if (options.includePaper) {
    ctx.fillStyle = doc.paper.color;
    ctx.fillRect(0, 0, w, h);
    drawPaperPattern(ctx, doc.paper, box, scale, w, h);
  }

  ctx.save();
  if (box.angle) {
    ctx.translate(w / 2, h / 2);
    ctx.rotate((-box.angle * Math.PI) / 180);
    ctx.translate(-w / 2, -h / 2);
  }
  ctx.scale(scale, scale);
  ctx.translate(-box.x, -box.y);

  const region: Box = box.angle ? (bounds([box as unknown as BoardObject]) ?? box) : box;
  const scene = options.anchorScene ?? doc.objects;
  for (const raw of doc.objects) {
    if (!visible(raw, scene, region)) continue;
    await drawObjectToCanvas(ctx, displayStyle(raw, background), scene, background);
  }
  ctx.restore();
  return canvas;
}

export async function rasterPngBytes(
  doc: BoardState,
  box: Box & { angle?: number },
  scale: number,
  options: CaptureOptions = { includePaper: true },
): Promise<Uint8Array> {
  const canvas = await renderToCanvas(doc, box, scale, options);
  const blob = await new Promise<Blob>((resolve, reject) =>
    canvas.toBlob(result => (result ? resolve(result) : reject(new Error("pngEncodeFailed"))), "image/png"),
  );
  return new Uint8Array(await blob.arrayBuffer());
}

function drawPaperPattern(
  ctx: CanvasRenderingContext2D,
  p: PaperStyle,
  box: Box & { angle?: number },
  scale: number,
  w: number,
  h: number,
): void {
  if (p.pattern === "plain") return;
  const space = 20 * scale;
  const step = space * 2 ** Math.max(0, Math.ceil(Math.log2(7 / space)));
  const light = [1, 3, 5].reduce((sum, k) => sum + parseInt(p.color.slice(k, k + 2), 16), 0) > 380;
  const line = light ? "#48412d29" : "#ffffff40";
  ctx.save();
  if (box.angle) {
    ctx.translate(w / 2, h / 2);
    ctx.rotate((-box.angle * Math.PI) / 180);
    ctx.translate(-w / 2, -h / 2);
  }
  // A turned page needs its pattern to reach past the corners.
  const reach = box.angle ? Math.hypot(w, h) / 2 : 0;
  const first = -step * (1 + Math.ceil(reach / step));
  const right = w + step + reach;
  const bottom = h + step + reach;
  const ox = ((-box.x * scale) % step + step) % step + first;
  const oy = ((-box.y * scale) % step + step) % step + first;
  if (p.pattern === "dots") {
    ctx.fillStyle = line;
    const r = Math.min(2, Math.max(0.75, scale));
    for (let x = ox; x < right; x += step) {
      for (let y = oy; y < bottom; y += step) {
        ctx.beginPath();
        ctx.arc(x + step / 2, y + step / 2, r, 0, Math.PI * 2);
        ctx.fill();
      }
    }
  } else if (p.pattern === "grid") {
    ctx.strokeStyle = line;
    ctx.lineWidth = 1.4;
    ctx.beginPath();
    for (let x = ox; x < right; x += step) {
      ctx.moveTo(x, first);
      ctx.lineTo(x, bottom);
    }
    for (let y = oy; y < bottom; y += step) {
      ctx.moveTo(first, y);
      ctx.lineTo(right, y);
    }
    ctx.stroke();
  }
  ctx.restore();
}

function tracePartial(ctx: CanvasRenderingContext2D, points: Point2[], progress: number): void {
  ctx.beginPath();
  partialPath(points, progress).forEach(([x, y], i) => i ? ctx.lineTo(x, y) : ctx.moveTo(x, y));
  ctx.stroke();
}

async function drawObjectToCanvas(
  ctx: CanvasRenderingContext2D,
  o: BoardObject,
  all: BoardObject[],
  background: string | null,
): Promise<void> {
  const progress = o.type === "tape" ? 1 : o.narrationProgress ?? 1;
  if (progress <= 0) return;
  const phases = narrationPhases(o, progress);
  ctx.save();
  if (!("points" in o) && o.angle) {
    ctx.translate(o.x + o.w / 2, o.y + o.h / 2);
    ctx.rotate((o.angle * Math.PI) / 180);
    ctx.translate(-(o.x + o.w / 2), -(o.y + o.h / 2));
  }
  if (o.type === "image" || o.type === "emoji") ctx.globalAlpha = progress;
  if (o.type === "shape") {
    const dash = strokePattern(o.dash, o.width);
    ctx.lineWidth = o.width;
    ctx.lineCap = "round";
    ctx.lineJoin = "round";
    if (dash !== "none") ctx.setLineDash(dash.split(" ").map(Number));
    ctx.beginPath();
    if (o.shape === "rect" || o.shape === "round") {
      const r = o.shape === "round" ? Math.min(o.radius ?? 12, Math.min(o.w, o.h) / 2) : 0;
      ctx.roundRect(o.x, o.y, o.w, o.h, r);
    } else if (o.shape === "ellipse") {
      ctx.ellipse(o.x + o.w / 2, o.y + o.h / 2, o.w / 2, o.h / 2, 0, 0, Math.PI * 2);
    } else {
      const pts = outline({ ...o, angle: 0 });
      pts.forEach(([px, py], i) => (i === 0 ? ctx.moveTo(px, py) : ctx.lineTo(px, py)));
      if (o.shape !== "line") ctx.closePath();
    }
    if (o.filled && o.shape !== "line") {
      ctx.save();
      ctx.globalAlpha = phases.opacity * (o.fillOpacity ?? 1);
      ctx.fillStyle = o.fill || o.color;
      ctx.fill();
      ctx.restore();
    }
    ctx.strokeStyle = o.color;
    if (phases.contour < 1) {
      const perimeter = outline({ ...o, angle: 0 });
      if (o.shape !== "line") perimeter.push(perimeter[0]);
      tracePartial(ctx, perimeter, phases.contour);
    } else ctx.stroke();
  } else if (o.type === "arrow") {
    const path = arrowPath(o, all);
    const dash = strokePattern(o.dash, o.width);
    ctx.strokeStyle = o.color;
    ctx.fillStyle = o.color;
    ctx.lineWidth = o.width;
    ctx.lineCap = "round";
    ctx.lineJoin = "round";
    if (dash !== "none") ctx.setLineDash(dash.split(" ").map(Number));
    if (phases.contour < 1) tracePartial(ctx, path.points, phases.contour);
    else ctx.stroke(new Path2D(path.d));
    ctx.globalAlpha = phases.opacity;
    ctx.setLineDash([]);
    for (const head of arrowHeads(o, all, path.points)) {
      ctx.beginPath();
      if (head.kind === "dot") {
        ctx.arc(head.center[0], head.center[1], head.radius, 0, Math.PI * 2);
        ctx.fill();
      } else {
        ctx.moveTo(head.points[0][0], head.points[0][1]);
        ctx.lineTo(head.points[1][0], head.points[1][1]);
        ctx.lineTo(head.points[2][0], head.points[2][1]);
        if (head.kind === "filled") {
          ctx.closePath();
          ctx.fill();
        }
        ctx.stroke();
      }
    }
  } else if (o.type === "note") {
    const fold = foldSize(o);
    const edge = o.w - fold;
    const base = o.h - fold;
    ctx.save();
    ctx.globalAlpha = phases.opacity;
    ctx.translate(o.x, o.y);
    ctx.shadowColor = "rgba(36, 24, 5, 0.16)";
    ctx.shadowBlur = 5;
    ctx.shadowOffsetX = 1;
    ctx.shadowOffsetY = 4;
    ctx.fillStyle = o.fill;
    ctx.fill(new Path2D(`M0 0H${o.w}V${base}L${edge} ${o.h}H0Z`));
    ctx.shadowColor = "transparent";
    const corner = new Path2D(
      `M${edge} ${o.h}Q${edge + fold * 0.18} ${o.h - fold * 0.42} ${edge} ${base}Q${o.w - fold * 0.42} ${base + fold * 0.18} ${o.w} ${base}Z`,
    );
    ctx.fill(corner);
    ctx.fillStyle = "rgba(255,255,255,0.46)";
    ctx.fill(corner);
    ctx.restore();
  } else if (o.type === "emoji") {
    const size = Math.min(o.w, o.h) * 0.78;
    ctx.font = `${size}px "Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji", sans-serif`;
    ctx.textAlign = "center";
    ctx.fillText(o.glyph, o.x + o.w / 2, o.y + o.h / 2 + size * 0.33);
  } else if (o.type === "image") {
    const sticker = lookupSticker(o.src);
    if (sticker) {
      ctx.save();
      ctx.translate(o.x, o.y);
      ctx.scale(o.w / 96, o.h / 96);
      ctx.lineWidth = 3;
      ctx.lineCap = "round";
      ctx.lineJoin = "round";
      ctx.strokeStyle = "#303e38";
      ctx.fillStyle = sticker.fill;
      const out = new Path2D(sticker.outline);
      ctx.fill(out);
      ctx.stroke(out);
      if (sticker.detail) ctx.stroke(new Path2D(sticker.detail));
      ctx.restore();
    } else {
      const img = new Image();
      if (o.src.startsWith("board-asset://")) img.crossOrigin = "anonymous";
      img.src = o.src;
      await img.decode();
      ctx.drawImage(img, o.x, o.y, o.w, o.h);
    }
  } else if ("points" in o && o.points.length > 0) {
    if (progress < 1) o = narratedInk(o, progress);
    const tape = o.type === "tape";
    const highlight = o.type === "highlight";
    const pencil = o.type === "pencil";
    const opacity = tape ? (o.revealed ? 0.15 : 1) : (o.opacity ?? (highlight ? 0.38 : pencil ? 0.9 : 1));
    ctx.globalAlpha = opacity;
    let color = o.color;
    const ink = pencil ? graphitePattern(ctx, color, o.points[0]) : color;
    if (highlight && background && contrast(color, background) < 1.15) {
      const target = opposite(background) === "#000000" ? 0 : 255;
      const tint = (color.slice(1).match(/../g) ?? ["ff", "f1", "00"]).map(pair =>
        Math.round(0.68 * parseInt(pair, 16) + 0.32 * target),
      );
      color = `rgb(${tint.join(",")})`;
    }
    if (o.points.length === 1) {
      ctx.fillStyle = highlight ? color : ink;
      if (tape) ctx.fillRect(o.points[0][0] - o.width / 2, o.points[0][1] - o.width / 2, o.width, o.width);
      else {
        ctx.beginPath();
        ctx.arc(o.points[0][0], o.points[0][1], o.width / 2, 0, Math.PI * 2);
        ctx.fill();
      }
    } else if (tape || highlight) {
      ctx.strokeStyle = color;
      ctx.lineWidth = o.width;
      ctx.lineCap = tape ? "square" : "round";
      ctx.lineJoin = "round";
      ctx.stroke(new Path2D(bandPath(o.points, o.width, Boolean(o.straight), o.stability ?? 0.38)));
    } else {
      ctx.fillStyle = ink;
      ctx.fill(new Path2D(inkOutline(o.points, o.width, o)));
    }
  }

  if (hasTextFields(o) && o.text && phases.words > 0) {
    const style = typography(o);
    ctx.save();
    ctx.beginPath();
    ctx.rect(o.x, o.y, o.w, o.h);
    ctx.clip();
    if (o.language) {
      ctx.fillStyle = codeBackground;
      ctx.beginPath();
      ctx.roundRect(o.x, o.y, o.w, o.h, 8);
      ctx.fill();
      const step = style.size * style.lineHeight;
      ctx.font = `${style.size}px ${fontStack("monospace")}`;
      const rows = codeRows(o, style);
      const words = phases.words < 1 ? revealedLines(rows.flatMap(row => row.runs.map(run => run.text)), phases.words) : null;
      let index = 0;
      rows.forEach((row, i) => {
        const top = o.y + style.padding + i * step;
        if (row.marked) {
          ctx.fillStyle = lineHighlight;
          ctx.beginPath();
          ctx.roundRect(o.x + 4, top, Math.max(0, o.w - 8), step, 3);
          ctx.fill();
        }
        let cursorX = o.x + style.padding;
        for (const run of row.runs) {
          ctx.fillStyle = run.color;
          ctx.fillText(words ? words[index++] : run.text, cursorX, top + step / 2 + style.size * 0.33);
          cursorX += ctx.measureText(run.text).width;
        }
      });
    } else {
      if (o.type === "text" && o.fill && o.fill !== "none") {
        ctx.fillStyle = o.fill;
        ctx.fillRect(o.x, o.y, o.w, o.h);
      }
      const lines = layoutTextLines(o, style);
      const step = style.size * style.lineHeight;
      const top = o.type === "shape" ? Math.max(0, (o.h - lines.length * step) / 2) : style.padding;
      const x = style.align === "center" ? o.x + o.w / 2 : style.align === "right" ? o.x + o.w - style.padding : o.x + style.padding;
      ctx.font = canvasFont(o, style);
      ctx.fillStyle = style.textColor;
      ctx.textAlign = style.align;
      const ascent = ctx.measureText("x").fontBoundingBoxAscent;
      const thickness = Math.max(1, style.size / 16);
      const align = style.align === "center" ? 0.5 : style.align === "right" ? 1 : 0;
      revealedLines(lines, phases.words).forEach((line, i) => {
        if (!line) return;
        const { width } = ctx.measureText(line);
        const shift = line === lines[i] ? 0 : align * (ctx.measureText(lines[i]).width - width);
        const baseline = o.y + top + (i + 0.5) * step + style.size * 0.33;
        ctx.fillText(line, x - shift, baseline);
        const left = x - shift - align * width;
        if (o.underline) ctx.fillRect(left, baseline + thickness, width, thickness);
        if (o.strike) ctx.fillRect(left, baseline - ascent / 3, width, thickness);
      });
    }
    const border = textBorder(o);
    if (border.width > 0) {
      const inset = border.width / 2;
      const dash = strokePattern(border.dash, border.width);
      ctx.lineWidth = border.width;
      ctx.lineCap = "round";
      ctx.strokeStyle = border.stroke;
      if (dash !== "none") ctx.setLineDash(dash.split(" ").map(Number));
      ctx.beginPath();
      ctx.roundRect(o.x + inset, o.y + inset, o.w - border.width, o.h - border.width, o.language ? Math.max(0, 8 - inset) : 0);
      ctx.stroke();
    }
    ctx.restore();
  }
  ctx.restore();
}

export type { RotatedBox };
