import type { LauncherShortcut } from "../bridge/desktop-types";
import { system } from "../bridge/system";

const windows = system.name === "windows";
/** The modifiers as the keyboards of this system print them, in the order that it writes them. */
const MODIFIERS = windows ? { ctrl: "Ctrl", alt: "Alt", shift: "Shift", cmd: "Win" } : { ctrl: "⌃", alt: "⌥", shift: "⇧", cmd: "⌘" };
/** Windows writes a shortcut with a plus between its keys, and macOS with nothing. */
const JOINT = windows ? "+" : "";
/** The key that goes with a letter in the shortcuts of an app. */
export const commandKey = windows ? MODIFIERS.ctrl : MODIFIERS.cmd;

/** Writes the keys of a shortcut together, as this system does. */
export const joinKeys = (...keys: string[]): string => keys.join(JOINT);
/** Whether the key of the app shortcuts is down. */
export const commandDown = (event: { metaKey: boolean; ctrlKey: boolean }): boolean => windows ? event.ctrlKey : event.metaKey;

/** The keys that run a row and go to its buttons, as the keyboards of this system print them. */
export const returnKey = windows ? "Enter" : "↵";
export const tabKey = windows ? "Tab" : "⇥";

const KEY_LABELS: Record<string, string> = {
  space: "Space",
  return: returnKey,
  tab: tabKey,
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
  if (event.ctrlKey) parts.push(MODIFIERS.ctrl);
  if (event.altKey) parts.push(MODIFIERS.alt);
  if (event.shiftKey) parts.push(MODIFIERS.shift);
  if (event.metaKey) parts.push(MODIFIERS.cmd);
  return parts;
}

/** Formats currently held modifier keys for live feedback while recording a shortcut. */
export function formatHeldModifiers(event: KeyboardEvent): string {
  return joinKeys(...heldModifierParts(event));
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

/** Splits a shortcut into the keys of this system (e.g. `["⇧", "⌘", "L"]` on macOS). */
export function shortcutParts(shortcut: LauncherShortcut, spaceLabel = "Space"): string[] {
  const key = shortcut.key.trim().toLowerCase();
  if (!key) return [];
  const parts: string[] = [];
  if (shortcut.ctrl) parts.push(MODIFIERS.ctrl);
  if (shortcut.alt) parts.push(MODIFIERS.alt);
  if (shortcut.shift) parts.push(MODIFIERS.shift);
  if (shortcut.cmd) parts.push(MODIFIERS.cmd);
  parts.push(key === "space" ? spaceLabel : KEY_LABELS[key] ?? key.toUpperCase());
  return parts;
}

/** Writes a shortcut as this system does (`⌥Space` on macOS, `Alt+Space` on Windows). */
export function formatShortcut(shortcut: LauncherShortcut, spaceLabel = "Space"): string {
  return joinKeys(...shortcutParts(shortcut, spaceLabel));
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
