import { bounds } from "./selection";
import type { InkObject } from "./types";

export type RecognizeInk = (width: number, height: number, pixels: Uint8Array) => Promise<string>;

// Match the demo's normalized centerlines. No paper, colors, nearby marks or desktop pixels.
export function recognizeHandwriting(items: InkObject[], recognize: RecognizeInk): Promise<string> {
  const box = bounds(items);
  if (!box) throw new Error("Empty ink");
  const heights = items.map(o => bounds([o])?.h ?? 0).sort((a, b) => a - b);
  const height = Math.max(1, heights[Math.floor(heights.length * 0.8)]);
  const scale = Math.min(4, 1900 / box.w, 900 / box.h, 64 / height);
  const canvas = document.createElement("canvas");
  canvas.width = Math.ceil(box.w * scale) + 48;
  canvas.height = Math.ceil(box.h * scale) + 48;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("Canvas unavailable");
  ctx.fillStyle = "white";
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.lineJoin = ctx.lineCap = "round";
  ctx.lineWidth = Math.max(2, Math.min(10, height * scale * 0.08));
  for (const { points } of items) {
    ctx.beginPath();
    const x = (v: number) => (v - box.x) * scale + 24;
    const y = (v: number) => (v - box.y) * scale + 24;
    ctx.moveTo(x(points[0][0]), y(points[0][1]));
    for (const [px, py] of points) ctx.lineTo(x(px), y(py));
    ctx.stroke();
  }
  const rgba = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
  const pixels = new Uint8Array(canvas.width * canvas.height);
  for (let i = 0; i < pixels.length; i++) pixels[i] = rgba[i * 4];
  return recognize(canvas.width, canvas.height, pixels);
}
