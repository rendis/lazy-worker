import type { LauncherShortcut } from "../bridge/desktop-types";
import { system } from "../bridge/system";

/** Every system but macOS writes its shortcuts in words, and holds those of an app with Ctrl. */
const mac = system.name === "macos";
/** The modifiers as the keyboards of this system print them, as `ORDER` puts them. */
const MODIFIERS = mac
  ? { ctrl: "⌃", alt: "⌥", shift: "⇧", cmd: "⌘" }
  : { ctrl: "Ctrl", alt: "Alt", shift: "Shift", cmd: system.name === "windows" ? "Win" : "Super" };
const JOINT = mac ? "" : "+";
/** The key that goes with a letter in the shortcuts of an app. */
export const commandKey = mac ? MODIFIERS.cmd : MODIFIERS.ctrl;

/** Writes the keys of a shortcut together, as this system does. */
export const joinKeys = (...keys: string[]): string => keys.join(JOINT);
/** Whether the key of the app shortcuts is down. */
export const commandDown = (event: { metaKey: boolean; ctrlKey: boolean }): boolean => mac ? event.metaKey : event.ctrlKey;

/** The keys that run a row and go to its buttons, as the keyboards of this system print them. */
export const returnKey = mac ? "↵" : "Enter";
export const tabKey = mac ? "⇥" : "Tab";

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
  intlbackslash: mac ? "§" : "<",
};

const MODIFIER_CODES = new Set([
  "MetaLeft", "MetaRight", "AltLeft", "AltRight", "ControlLeft", "ControlRight", "ShiftLeft", "ShiftRight",
]);

export function isModifierKey(code: string): boolean {
  return MODIFIER_CODES.has(code);
}

type Modifier = keyof typeof MODIFIERS;
/** macOS puts ⌘ beside the key, and the others start with the key of the system. */
const ORDER: readonly Modifier[] = mac ? ["ctrl", "alt", "shift", "cmd"] : ["cmd", "ctrl", "alt", "shift"];
const modifierParts = (held: Record<Modifier, boolean>): string[] => ORDER.filter(name => held[name]).map(name => MODIFIERS[name]);

/** Formats currently held modifier keys as individual keycap glyphs while recording a shortcut. */
export function heldModifierParts(event: KeyboardEvent): string[] {
  return modifierParts({ ctrl: event.ctrlKey, alt: event.altKey, shift: event.shiftKey, cmd: event.metaKey });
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

/** The keys that write these marks. */
const MARKS: Record<string, string> = Object.fromEntries(Object.entries(KEY_LABELS).filter(([, label]) => label.length === 1).map(([key, label]) => [label, key]));

/**
 * The key of a shortcut. macOS holds it by its place on the keyboard, and the others by what it writes, which is not the
 * same on every keyboard: the key beside Tab writes Q on some and A on others. A keyboard without Latin letters goes by place.
 */
export function keyFromEvent({ code, key }: Pick<KeyboardEvent, "code" | "key">, byPlace = mac): string | null {
  const placed = keyFromEventCode(code);
  if (byPlace || key.length !== 1 || key === " ") return placed;
  if (/^[a-z]$/i.test(key)) return key.toLowerCase();
  // A mark on the key that writes a letter elsewhere: with Shift down it may be one that no shortcut can name.
  return MARKS[key] ?? (/^[!-~]$/.test(key) && code.startsWith("Key") ? null : placed);
}

/** Splits a shortcut into the keys of this system (e.g. `["⇧", "⌘", "L"]` on macOS). */
export function shortcutParts(shortcut: LauncherShortcut, spaceLabel = "Space"): string[] {
  const key = shortcut.key.trim().toLowerCase();
  if (!key) return [];
  return [...modifierParts(shortcut), key === "space" ? spaceLabel : KEY_LABELS[key] ?? key.toUpperCase()];
}

/** Writes a shortcut as this system does (`⌥Space` on macOS, `Alt+Space` elsewhere). */
export function formatShortcut(shortcut: LauncherShortcut, spaceLabel = "Space"): string {
  return joinKeys(...shortcutParts(shortcut, spaceLabel));
}

/** Captures a valid global shortcut from a `KeyboardEvent`, or returns `null` if incomplete. */
export function shortcutFromEvent(event: KeyboardEvent): LauncherShortcut | null {
  const key = keyFromEvent(event);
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
