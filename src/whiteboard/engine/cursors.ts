/**
 * CSP-safe SVG cursor URLs resolved from static files under `src/assets/whiteboard/cursors/`.
 * Uses `new URL(..., import.meta.url)` so Vite emits real asset files (`'self'`) with zero `data:` URIs
 * and Node tests can import this module without a custom SVG loader.
 */
import type { ShapeKind } from "./types";

function cursorUrl(file: string, hotX: number, hotY: number): string {
  const url = new URL(`../../assets/whiteboard/cursors/${file}`, import.meta.url).href;
  return `url("${url}") ${hotX} ${hotY}, crosshair`;
}

export const rotateCursor = cursorUrl("rotate.svg", 13, 13);

export const creationCursors: Record<"arrow" | "text" | "note" | ShapeKind, string> = {
  arrow: cursorUrl("arrow.svg", 7, 7),
  text: cursorUrl("text.svg", 7, 7),
  note: cursorUrl("note.svg", 7, 7),
  rect: cursorUrl("rect.svg", 7, 7),
  round: cursorUrl("round.svg", 7, 7),
  ellipse: cursorUrl("ellipse.svg", 7, 7),
  diamond: cursorUrl("diamond.svg", 7, 7),
  triangle: cursorUrl("triangle.svg", 7, 7),
  star: cursorUrl("star.svg", 7, 7),
  line: cursorUrl("arrow.svg", 7, 7),
};

export function handleCursor(k: string, angle: number): string {
  if (k === "rotate" || k === "start" || k === "end") return rotateCursor;
  const corner = k.startsWith("corner");
  if (!corner && k !== "right" && k !== "left") return "grab";
  const axis = angle + (corner ? (Number(k.slice(-1)) % 2 ? -45 : 45) : 0);
  return ["ew-resize", "nwse-resize", "ns-resize", "nesw-resize"][((Math.round(axis / 45) % 4) + 4) % 4];
}
