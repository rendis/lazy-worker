/** Words that sound the same in Spanish, or differ in a doubled letter, become the same word. */
function sound(word: string): string {
  return word
    .replace(/ll/g, "y")
    .replace(/h/g, "")
    .replace(/v/g, "b")
    .replace(/z|c(?=[ei])/g, "s")
    .replace(/g(?=[ei])/g, "j")
    .replace(/(.)\1+/g, "$1");
}

/** Insertions, deletions, replacements and swaps of two neighbor letters that turn one word into the other. */
function distance(a: string, b: string): number {
  let beforeLast: number[] = [];
  let last = Array.from({ length: b.length + 1 }, (_, j) => j);
  for (let i = 1; i <= a.length; i++) {
    const row = [i];
    for (let j = 1; j <= b.length; j++) {
      row[j] = Math.min(last[j] + 1, row[j - 1] + 1, last[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) row[j] = Math.min(row[j], beforeLast[j - 2] + 1);
    }
    beforeLast = last;
    last = row;
  }
  return last[b.length];
}

const SHORTEST = 4;
/** Words that are equally near all count, up to this many. */
const MOST = 3;

/**
 * The words of `vocabulary` nearest to a misspelled one: one mistake away, or two in a long word, counted on how they
 * sound or on how they are written, whichever is nearer. All the words are normalized: no accents, in lower case. Short words and
 * those with digits or signs are names or numbers, which are never guessed.
 */
export function nearestWords(word: string, vocabulary: Iterable<string>): string[] {
  if (word.length < SHORTEST || !/^\p{L}+$/u.test(word)) return [];
  const heard = sound(word);
  let limit = word.length >= 8 ? 2 : 1;
  let written = Infinity;
  let nearest: string[] = [];
  for (const candidate of vocabulary) {
    if (candidate.length < SHORTEST) continue;
    const other = sound(candidate);
    const near = Math.abs(other.length - heard.length) <= limit || Math.abs(candidate.length - word.length) <= limit;
    if (!near) continue;
    const letters = distance(word, candidate);
    // A swapped letter can change how its neighbors sound ("pencli"), so the nearer of the two counts.
    const apart = Math.min(letters, distance(heard, other));
    if (apart > limit) continue;
    if (apart < limit || letters < written) nearest = [];
    else if (letters > written) continue;
    limit = apart;
    written = letters;
    nearest.push(candidate);
  }
  // A search finds every word that starts with what is searched, so "apaga" already covers "apagar".
  return nearest.filter(one => !nearest.some(other => other !== one && one.startsWith(other))).slice(0, MOST);
}
