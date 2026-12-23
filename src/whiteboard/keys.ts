/**
 * The keys of Boards on each system. macOS edits with ⌘, so ⌃ shows the letters of the buttons and presses them. Windows
 * and Linux edit with Ctrl, so there Alt does it, as in any of their apps.
 */
import { system } from "../bridge/system";

/** What a picker of exported boards offers. The one of Linux knows no endings, only kinds, and a board has none there. */
export const BOARD_FILES = system.name === "linux" ? "" : ".lwboard,application/json";
import { commandDown, commandKey, joinKeys } from "../ui/shortcut";

export { commandDown };

type Held = Pick<KeyboardEvent, "ctrlKey" | "altKey" | "shiftKey" | "metaKey">;
const mac = system.name === "macos";
const LETTER_KEY = mac ? "Control" : "Alt";

/** Whether the key that shows the letters of the buttons is down alone. Alt+Shift stays for the shortcuts that work anywhere. */
export const lettersDown = (event: Held): boolean =>
  mac ? event.ctrlKey && !event.metaKey && !event.altKey : event.altKey && !event.ctrlKey && !event.shiftKey && !event.metaKey;

/** Whether this press or release is of that key. It takes the event, or Windows gives the next key to the menu of the window. */
export function takeLetterKey(event: KeyboardEvent): boolean {
  if (event.key !== LETTER_KEY) return false;
  event.preventDefault();
  return true;
}

/** How a button writes its letter. */
export const letterKeys = (letter: string): string => joinKeys(mac ? "⌃" : LETTER_KEY, letter);

const PC_KEYS: Record<string, string> = { "⌘": commandKey, "⇧": "Shift", "↵": "Enter", "⌫": "Del" };
/** `⌘ ⇧ Z` as this system writes it. */
export const shownKeys = (keys: string): string => {
  if (mac) return keys;
  const parts = keys.split(" ").map(key => PC_KEYS[key] ?? key);
  return joinKeys(...parts.filter(key => key === commandKey), ...parts.filter(key => key !== commandKey));
};
