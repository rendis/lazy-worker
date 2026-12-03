/**
 * How lines of a transcript read as paragraphs. Pure, with no imports, so a test runs it in Node
 * (`npm run test:web`). `export.rs` (`paragraphs`) follows the same rules for the copied and exported text:
 * change both together.
 *
 * - A new paragraph starts when the speaker changes, or after a pause longer than `PAUSE_MS`.
 * - A provisional line (a phrase still being said) is one more line, with a `slot` that its final line keeps, so the paragraph
 *   and the line keep their place when the text changes layer.
 * - A short fragment (`SHORT_WORDS` words or fewer) of the same speaker never starts a paragraph: it joins the open one.
 * - Lines join with one space, none before closing punctuation or after an opening mark, and a line that follows a
 *   sentence end starts with a capital when the model gave it a lowercase one.
 */

export type Line = {
  id: number; startMs: number; endMs: number; speaker: string | null; text: string;
  /**
   * The place that the line keeps on screen while its text changes layer (provisional, final, formatted). A phrase that
   * is still being said has a slot of its own (negative), and the final line that replaces it takes the same slot, so a
   * view keeps one element for the phrase. A line with no slot is at its `id`.
   */
  slot?: number;
};
/** A paragraph of one speaker. `key` is the place of its first line (`slot`, or `id`), so it keeps one element while its first line goes from provisional to final. `texts[i]` is how `segments[i]` shows: with its join space and its capital. */
export type Paragraph<T extends Line = Line> = { key: number; speaker: string | null; startMs: number; segments: T[]; texts: string[] };

/** A pause longer than this between two lines of one speaker starts a new paragraph. */
export const PAUSE_MS = 4000;
/** A line of this many words or fewer is a fragment. */
export const SHORT_WORDS = 2;

const CLOSING = /^[,.;:!?…)\]}»”’%]/;
const OPENING = /[(\[{¿¡«“‘]$/;
const SENTENCE_END = /[.!?…]["')\]»”’]*$/;

const words = (text: string): number => text.split(/\s+/).filter(Boolean).length;

/** `next` as it shows after `previous` (the text before it in the paragraph, or "" at its start). */
export function joinText(previous: string, next: string): string {
  const text = next.trim();
  if (previous === "" || text === "") return text;
  let shown = text;
  if (SENTENCE_END.test(previous.trimEnd())) shown = shown.replace(/^(\P{L}*)(\p{Ll})/u, (_, lead: string, letter: string) => lead + letter.toUpperCase());
  return CLOSING.test(shown) || OPENING.test(previous.trimEnd()) ? shown : ` ${shown}`;
}

export function paragraphsOf<T extends Line>(lines: Iterable<T>, pauseMs = PAUSE_MS): Paragraph<T>[] {
  const ordered = [...lines].filter(line => line.text.trim() !== "").sort((a, b) => a.startMs - b.startMs || a.id - b.id);
  const out: Paragraph<T>[] = [];
  let shown = "";
  for (const line of ordered) {
    const last = out[out.length - 1];
    const previous = last?.segments[last.segments.length - 1];
    const pause = previous ? line.startMs - previous.endMs > pauseMs : false;
    if (last && last.speaker === line.speaker && !(pause && words(line.text) > SHORT_WORDS)) {
      const text = joinText(shown, line.text);
      last.segments.push(line);
      last.texts.push(text);
      shown += text;
    } else {
      const text = line.text.trim();
      out.push({ key: line.slot ?? line.id, speaker: line.speaker, startMs: line.startMs, segments: [line], texts: [text] });
      shown = text;
    }
  }
  return out;
}
