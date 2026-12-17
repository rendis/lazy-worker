import type { LauncherShortcut } from "../bridge/desktop-types";

const KEY_LABELS: Record<string, string> = {
  space: "Space",
  return: "↵",
  tab: "⇥",
  minus: "-",
  equal: "=",
  leftbracket: "[",
  rightbracket: "]",
  backslash: "\\",
  semicolon: ";",
  quote: "'",
  comma: ",",
  period: ".",
  slash: "/",
  grave: "`",
  intlbackslash: "§",
};

const MODIFIER_CODES = new Set([
  "MetaLeft", "MetaRight", "AltLeft", "AltRight", "ControlLeft", "ControlRight", "ShiftLeft", "ShiftRight",
]);

export function isModifierKey(code: string): boolean {
  return MODIFIER_CODES.has(code);
}

/** Formats currently held modifier keys as individual keycap glyphs while recording a shortcut. */
export function heldModifierParts(event: KeyboardEvent): string[] {
  const parts: string[] = [];
  if (event.ctrlKey) parts.push("⌃");
  if (event.altKey) parts.push("⌥");
  if (event.shiftKey) parts.push("⇧");
  if (event.metaKey) parts.push("⌘");
  return parts;
}

/** Formats currently held modifier keys for live feedback while recording a shortcut. */
export function formatHeldModifiers(event: KeyboardEvent): string {
  return heldModifierParts(event).join("");
}

/** Maps a DOM `KeyboardEvent.code` to the canonical Rust key name accepted by `platform::global_shortcut`. */
export function keyFromEventCode(code: string): string | null {
  if (code === "Space") return "space";
  if (code === "Enter") return "return";
  if (code === "Tab") return "tab";
  if (code === "Minus") return "minus";
  if (code === "Equal") return "equal";
  if (code === "BracketLeft") return "leftbracket";
  if (code === "BracketRight") return "rightbracket";
  if (code === "Backslash") return "backslash";
  if (code === "Semicolon") return "semicolon";
  if (code === "Quote") return "quote";
  if (code === "Comma") return "comma";
  if (code === "Period") return "period";
  if (code === "Slash") return "slash";
  if (code === "Backquote") return "grave";
  if (code === "IntlBackslash") return "intlbackslash";
  const letter = /^Key([A-Z])$/.exec(code);
  if (letter) return letter[1].toLowerCase();
  const digit = /^Digit([0-9])$/.exec(code);
  if (digit) return digit[1];
  const fnKey = /^F([1-9]|1[0-2])$/.exec(code);
  if (fnKey) return `f${fnKey[1]}`;
  return null;
}

/** Splits a shortcut into individual macOS keycap tokens (e.g. `["⇧", "⌘", "L"]`). */
export function shortcutParts(shortcut: LauncherShortcut, spaceLabel = "Space"): string[] {
  const key = shortcut.key.trim().toLowerCase();
  if (!key) return [];
  const parts: string[] = [];
  if (shortcut.ctrl) parts.push("⌃");
  if (shortcut.alt) parts.push("⌥");
  if (shortcut.shift) parts.push("⇧");
  if (shortcut.cmd) parts.push("⌘");
  parts.push(key === "space" ? spaceLabel : KEY_LABELS[key] ?? key.toUpperCase());
  return parts;
}

/** Formats a shortcut into crisp macOS keycap glyphs (e.g. `⌥Space`, `⇧⌘Space`). */
export function formatShortcut(shortcut: LauncherShortcut, spaceLabel = "Space"): string {
  return shortcutParts(shortcut, spaceLabel).join("");
}

/** Captures a valid global shortcut from a `KeyboardEvent`, or returns `null` if incomplete. */
export function shortcutFromEvent(event: KeyboardEvent): LauncherShortcut | null {
  const key = keyFromEventCode(event.code);
  if (!key) return null;
  const isFn = /^f([1-9]|1[0-2])$/.test(key);
  if (!isFn && !event.altKey && !event.metaKey && !event.ctrlKey) return null;
  return {
    enabled: true,
    alt: event.altKey,
    cmd: event.metaKey,
    ctrl: event.ctrlKey,
    shift: event.shiftKey,
    key,
  };
}
