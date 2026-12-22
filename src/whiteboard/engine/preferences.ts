/**
 * Validated control preference persistence ported from `docs/design/whiteboard/demo/preferences.js`.
 * Only explicit control choices belong here; documents and their undo logs stay strictly in the encrypted store.
 */
import { toolSize } from "./tool-size";
import { CODE_LANGUAGES } from "./code";
import type { Editor } from "./editor";
import type { EditorTool, PaperPattern } from "./types";

export const PREFS_STORAGE_KEY = "lw.whiteboard.controls.v2";

const HEX_COLOR = (value: unknown): value is string =>
  typeof value === "string" && /^#[a-f0-9]{6}$/i.test(value);

const VARIANTS: Record<string, readonly string[]> = {
  language: ["", "auto", ...CODE_LANGUAGES],
  shape: ["rect", "round", "ellipse", "diamond", "triangle", "star"],
  path: ["straight", "elbow", "curve", "free"],
  headStart: ["none", "open", "filled", "dot"],
  headEnd: ["none", "open", "filled", "dot"],
  dash: ["solid", "dash", "dot"],
  borderDash: ["solid", "dash", "dot"],
  align: ["left", "center", "right"],
  list: ["none", "bullet", "number"],
  font: ["system-ui", "Georgia", "monospace", "Helvetica", "Verdana"],
};

const RANGES: Record<string, readonly [number, number]> = {
  width: [0.01, 400],
  borderWidth: [0, 4],
  size: [0.25, 400],
  duration: [0.3, 5],
  lineHeight: [0, 3],
  stability: [0, 1],
  opacity: [0, 1],
  fillOpacity: [0, 1],
  dim: [0.1, 0.9],
  radius: [0, 400],
};

export type SavedControlPreferences = {
  tool?: EditorTool;
  lastInk?: EditorTool;
  recent?: string[];
  pins?: Record<string, string[]>;
  styles?: Record<string, Record<string, unknown>>;
  prefs?: Record<string, boolean>;
  paper?: { color: string; pattern: PaperPattern };
  bar?: [number, number];
  ruler?: { width: number; angle: number };
  laserSeconds?: number;
  playback?: { speed: number; loop: boolean };
};

export function readPreferences(): SavedControlPreferences {
  try {
    const raw = window.localStorage.getItem(PREFS_STORAGE_KEY);
    if (!raw) return {};
    const saved = JSON.parse(raw) as unknown;
    if (saved && typeof saved === "object" && !Array.isArray(saved)) {
      return saved as SavedControlPreferences;
    }
  } catch {
    // Ignore storage unavailability in restricted or incognito webviews.
  }
  return {};
}

export function defaultBoardPaper(config = readPreferences()): SavedControlPreferences["paper"] {
  const paper = config.paper;
  if (paper && HEX_COLOR(paper.color) && ["plain", "grid", "dots"].includes(paper.pattern)) {
    return { color: paper.color, pattern: paper.pattern };
  }
  return undefined;
}

// A parked board and each monitor have their own editor, but share one settings key.
// Apply only local changes so a delayed storage event cannot undo a different tool's settings.
export function mergeControlChanges(
  latest: SavedControlPreferences,
  previous: SavedControlPreferences,
  next: SavedControlPreferences,
): SavedControlPreferences {
  const changes = <T>(base: Record<string, T> = {}, values: Record<string, T> = {}) =>
    Object.fromEntries(Object.entries(values).filter(([key, value]) => JSON.stringify(value) !== JSON.stringify(base[key])));
  const styles = { ...latest.styles };
  for (const [tool, style] of Object.entries(next.styles ?? {})) {
    const delta = changes(previous.styles?.[tool], style);
    if (Object.keys(delta).length) styles[tool] = { ...styles[tool], ...delta };
  }
  const merged = {
    ...latest,
    styles,
    pins: { ...latest.pins, ...changes(previous.pins, next.pins) },
    prefs: { ...latest.prefs, ...changes(previous.prefs, next.prefs) },
  };
  if (next.lastInk !== previous.lastInk) merged.lastInk = next.lastInk;
  if (next.recent && JSON.stringify(next.recent) !== JSON.stringify(previous.recent)) {
    const recent = Array.isArray(latest.recent) ? latest.recent : [];
    merged.recent = [...new Set([next.recent[0], ...recent, ...next.recent].filter(HEX_COLOR))].slice(0, 6);
  }
  return merged;
}

export function savePreferences(patch: SavedControlPreferences): void {
  window.localStorage.setItem(PREFS_STORAGE_KEY, JSON.stringify({ ...readPreferences(), ...patch }));
}

export function restoreControls(editor: Editor, config: SavedControlPreferences): void {
  const textDefaults: Record<string, unknown> = {
    bold: false,
    italic: false,
    underline: false,
    strike: false,
    font: "system-ui",
    align: "left",
    lineHeight: 0,
    list: "none",
  };

  for (const [type, rawStyle] of Object.entries(editor.styles)) {
    const style = rawStyle as Record<string, unknown>;
    const allowed: Record<string, unknown> =
      type === "text" || type === "note" ? { ...textDefaults, ...style } : { ...style };
    if (type === "text") allowed.language ??= "";

    for (const paperKey of ["colorPaper", "textPaper"]) {
      const value = config.styles?.[type]?.[paperKey];
      if (HEX_COLOR(value)) style[paperKey] = value;
    }

    for (const [name, original] of Object.entries(allowed)) {
      const value =
        config.styles?.[type]?.[name] ?? (name === "duration" ? config.laserSeconds : undefined);
      const range = RANGES[name];
      const valid =
        typeof original === "boolean"
          ? typeof value === "boolean"
          : range
            ? typeof value === "number" && Number.isFinite(value) && value >= range[0] && value <= range[1]
            : VARIANTS[name]
              ? typeof value === "string" && VARIANTS[name].includes(value)
              : HEX_COLOR(value) || (name === "fill" && type === "text" && value === "none");
      if (valid) {
        const measure = name === "width" || (type === "focus" && name === "radius") || (type === "eraser" && name === "size");
        style[name] = measure && typeof value === "number" ? toolSize(type, value).pixels : value;
      }
    }
  }

  // Keep older single-diameter eraser preferences synchronized with the active slot.
  const eraser = editor.styles.eraser;
  const savedEraser = config.styles?.eraser;
  if (eraser) {
    if (
      Array.isArray(savedEraser?.sizes) &&
      savedEraser.sizes.length === 3 &&
      savedEraser.sizes.every((n): n is number => typeof n === "number" && Number.isFinite(n) && n >= 0.25 && n <= 400)
    ) {
      const [small, medium, large] = savedEraser.sizes.map(n => toolSize("eraser", n).pixels);
      eraser.sizes = [small, medium, large];
    }
    if (savedEraser?.slot === 0 || savedEraser?.slot === 1 || savedEraser?.slot === 2) {
      eraser.slot = savedEraser.slot;
    }
    eraser.sizes[eraser.slot] = eraser.size;
  }

  for (const name of Object.keys(editor.prefs) as (keyof typeof editor.prefs)[]) {
    if (typeof config.prefs?.[name] === "boolean") editor.prefs[name] = config.prefs[name];
  }

  const paper = defaultBoardPaper(config);
  if (paper) editor.defaultPaper = paper;
}
