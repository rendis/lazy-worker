/**
 * The keys of Boards on each system. macOS edits with ⌘, so ⌃ shows the letters of the buttons and presses them. Windows
 * edits with Ctrl, so there Alt does it, as in any app of Windows.
 */
import { system } from "../bridge/system";
import { commandDown, commandKey, joinKeys } from "../ui/shortcut";

export { commandDown };

type Held = Pick<KeyboardEvent, "ctrlKey" | "altKey" | "shiftKey" | "metaKey">;
const windows = system.name === "windows";
const LETTER_KEY = windows ? "Alt" : "Control";

/** Whether the key that shows the letters of the buttons is down alone. Alt+Shift stays for the shortcuts that work anywhere. */
export const lettersDown = (event: Held): boolean =>
  windows ? event.altKey && !event.ctrlKey && !event.shiftKey && !event.metaKey : event.ctrlKey && !event.metaKey && !event.altKey;

/** Whether this press or release is of that key. It takes the event, or Windows gives the next key to the menu of the window. */
export function takeLetterKey(event: KeyboardEvent): boolean {
  if (event.key !== LETTER_KEY) return false;
  event.preventDefault();
  return true;
}

/** How a button writes its letter. */
export const letterKeys = (letter: string): string => joinKeys(windows ? LETTER_KEY : "⌃", letter);

const WINDOWS_KEYS: Record<string, string> = { "⌘": commandKey, "⇧": "Shift", "↵": "Enter", "⌫": "Del" };
/** `⌘ ⇧ Z` as this system writes it. */
export const shownKeys = (keys: string): string => {
  if (!windows) return keys;
  const parts = keys.split(" ").map(key => WINDOWS_KEYS[key] ?? key);
  return joinKeys(...parts.filter(key => key === commandKey), ...parts.filter(key => key !== commandKey));
};
