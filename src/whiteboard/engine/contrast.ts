/**
 * Board color readability adaptation at render time.
 * Keeps stored user colors intact while ensuring legibility on any paper color.
 */
import type { Message } from "../../i18n/messages";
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

/** The words that name a color. A HEX code alone says nothing to a screen reader. */
export function colorName(hex: string): Message {
  const [r, g, b] = (hex.slice(1).match(/../g) ?? []).map(pair => parseInt(pair, 16) / 255);
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const light = (max + min) / 2;
  const range = max - min;
  const saturation = range / (1 - Math.abs(2 * light - 1) || 1);
  if (light > 0.97) return "wbColorWhite";
  if (light < 0.06) return "wbColorBlack";
  if (light < 0.93 && (range < 0.05 || saturation < 0.12)) {
    if (light < 0.2) return "wbColorBlack";
    if (light < 0.35) return "wbColorDarkGray";
    return light > 0.75 ? "wbColorLightGray" : "wbColorGray";
  }
  const hue =
    60 * (max === r ? ((g - b) / range + 6) % 6 : max === g ? (b - r) / range + 2 : (r - g) / range + 4);
  if (light > 0.93) return range > 0.03 && hue < 75 ? "wbColorCream" : "wbColorWhite";
  if (hue >= 12 && hue < 48 && light < 0.5 && saturation < 0.6) return "wbColorBrown";
  const names: [number, Message][] = [
    [12, "wbColorRed"],
    [42, "wbColorOrange"],
    [70, "wbColorYellow"],
    [160, "wbColorGreen"],
    [190, "wbColorTeal"],
    [255, "wbColorBlue"],
    [295, "wbColorPurple"],
    [345, "wbColorPink"],
    [361, "wbColorRed"],
  ];
  return names.find(([limit]) => hue < limit)![1];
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
