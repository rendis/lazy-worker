/**
 * How far the person has read the text of "Tu voz", from the words the speech model heard in the last seconds. The model
 * hears a moving window, so most of what it hears was read already: only the words that go on from the place reached so
 * far count. The place only moves forward. A word counts when it is the next one, or a few words further on when the
 * next heard word confirms it too (the model may miss a word, but two words in a row are rarely a coincidence). Further
 * on, three words in a row move the place, so a person who skipped a line, or began before the model heard them, goes on.
 */

/** A word of the text: as it shows, and in the plain form that is compared. */
export type TextWord = { shown: string; key: string };

/** How far ahead a skipped word may be found with two words in a row. Further on, three are needed. */
const LOOKAHEAD = 6;
/** The share of the text that lets the person finish by hand. */
export const ENOUGH = 0.6;

/** Lower case, no accents, letters and digits only: "Días," and "dias" are one word. */
export function plain(word: string): string {
  return word.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");
}

/** The words of a text, with the punctuation that shows. */
export function textWords(text: string): TextWord[] {
  return text.split(/\s+/).filter(Boolean).map(shown => ({ shown, key: plain(shown) })).filter(word => word.key !== "");
}

/** The words that the model heard, in their plain form. */
export function heardWords(text: string): string[] {
  return text.split(/\s+/).map(plain).filter(Boolean);
}

/** The edit distance of two short words, stopping early once it is above `most`. */
function distance(a: string, b: string, most: number): number {
  if (Math.abs(a.length - b.length) > most) return most + 1;
  let row = Array.from({ length: b.length + 1 }, (_, j) => j);
  for (let i = 1; i <= a.length; i++) {
    const next = [i];
    for (let j = 1; j <= b.length; j++) next.push(Math.min(row[j] + 1, next[j - 1] + 1, row[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1)));
    row = next;
  }
  return row[b.length];
}

/**
 * Whether a heard word is this word of the text. Short words must be equal; longer ones may differ by a letter (two from
 * eight letters), and a word the model is still hearing may be cut ("presupues" for "presupuesto").
 */
export function same(text: string, heard: string): boolean {
  if (text === heard) return true;
  if (text.length < 4 || heard.length < 4) return false;
  if (heard.length >= 5 && text.startsWith(heard)) return true;
  return distance(text, heard, text.length >= 8 ? 2 : 1) <= (text.length >= 8 ? 2 : 1);
}

/** The place in the text after these heard words: the number of words read from the start. It never goes back. */
export function advance(text: TextWord[], place: number, heard: string[]): number {
  /** How many heard words from `i` match the text from `j`, up to `most`. */
  const run = (i: number, j: number, most: number): number => {
    let n = 0;
    while (n < most && i + n < heard.length && j + n < text.length && same(text[j + n].key, heard[i + n])) n += 1;
    return n;
  };
  let at = place;
  for (let i = 0; i < heard.length && at < text.length; i++) {
    if (same(text[at].key, heard[i])) {
      at += 1;
      continue;
    }
    for (let j = at + 1; j < text.length; j++) {
      const need = j < at + LOOKAHEAD ? 2 : 3;
      if (run(i, j, need) === need) {
        at = j + need;
        i += need - 1;
        break;
      }
    }
  }
  return at;
}

/** Whether the reading reached the end: the last word may be lost while the model still hears it. */
export function reachedEnd(text: TextWord[], place: number): boolean {
  return text.length > 0 && place >= text.length - 1;
}

/** Whether enough of the text was read to finish by hand. */
export function readEnough(text: TextWord[], place: number): boolean {
  return text.length > 0 && place >= Math.ceil(text.length * ENOUGH);
}
