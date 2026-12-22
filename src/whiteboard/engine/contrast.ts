/**
 * Board color readability adaptation at render time.
 * Keeps stored user colors intact while ensuring legibility on any paper color.
 */
import type { BoardObject } from "./types";

function luminance(hex: string): number {
  const pairs = hex.slice(1).match(/../g);
  if (!pairs || pairs.length < 3) return 0;
  const [r, g, b] = pairs.slice(0, 3).map(pair => {
    const v = parseInt(pair, 16) / 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

export function contrast(a: string, b: string): number {
  const x = luminance(a);
  const y = luminance(b);
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

export function opposite(color: string): "#000000" | "#ffffff" {
  return luminance(color) > 0.179 ? "#000000" : "#ffffff";
}

function mix(a: string, b: string, t: number): string {
  return (
    "#" +
    [1, 3, 5]
      .map(i =>
        Math.round(parseInt(a.slice(i, i + 2), 16) * (1 - t) + parseInt(b.slice(i, i + 2), 16) * t)
          .toString(16)
          .padStart(2, "0"),
      )
      .join("")
  );
}

function readable(color: string, paper: string, min: number): string {
  if (contrast(color, paper) >= min) return color;
  const target = opposite(paper);
  const channels = (color.slice(1).match(/../g) ?? ["00", "00", "00"]).slice(0, 3).map(c => parseInt(c, 16));
  if (Math.max(...channels) - Math.min(...channels) < 20) return target;
  for (let step = 1; step < 10; step++) {
    const tint = mix(color, target, step / 10);
    if (contrast(tint, paper) >= min) return tint;
  }
  return target;
}

export function textPaper(o: Partial<BoardObject> & { fill?: string; filled?: boolean; fillOpacity?: number }, paper: string): string {
  if (!o.fill || o.fill === "none") return paper;
  if (o.type === "shape") return o.filled ? mix(paper, o.fill, o.fillOpacity ?? 1) : paper;
  return o.fill;
}

export function displayStyle<T extends BoardObject>(o: T, paper: string | null): T {
  if (!paper) return o;
  let result: BoardObject = o;
  if (
    "color" in o &&
    o.color &&
    (o.type === "pen" || o.type === "pencil" || o.type === "arrow" || o.type === "shape") &&
    o.colorPaper !== paper
  ) {
    result = { ...o, color: readable(o.color, paper, 2) };
  }
  if ("text" in o && o.text && !o.language) {
    const background = textPaper(o, paper);
    if (o.textPaper !== background) {
      result = { ...result, textColor: readable(o.textColor || "#292923", background, 4.5) } as BoardObject;
    }
  }
  return result as T;
}
