/**
 * The people inside the text of a summary, without any DOM: where the speakers are in a text, and in which state a chip
 * shows them. `speaker-chips.ts` draws what this decides.
 *
 * A summary of version 2 holds `@{v3}` for voice 3 of the meeting and `@{you}` for the person at the device. A summary
 * from before that holds the labels of the transcript the engine read ("Person 3", "Persona 3", "You", "Tú") or a name
 * ("Laura"): with `legacy` they are speakers too, so the old text renders as the same chips.
 */

export type SpeakerPart =
  | { kind: "text"; text: string }
  | { kind: "speaker"; voice: string; /** The words of the text that this speaker replaces. */ raw: string };

export type SplitOptions = {
  /** The text was written before tokens: the generic labels, the owner's "You" and the names of `names` are speakers too. */
  legacy?: boolean;
  /** The names of the voices of the meeting (voice to name), found in a legacy text as whole words. */
  names?: ReadonlyMap<string, string>;
};

/** How a model may call a voice that has no name: the word, then its number. */
const GENERIC = ["person", "persona", "speaker", "hablante", "voz", "voice", "participant", "participante"];
/** What a model wrote for the person at the device, capitalized as a name. */
const OWNER = ["You", "Tú"];
const NAME_MIN = 2;

const TOKEN = /@\{([a-z0-9]{1,14})\}/g;
const isLetter = (char: string | undefined): boolean => char !== undefined && /[\p{L}\p{N}]/u.test(char);

/** The token that stores a voice in a text. */
export const tokenOf = (voice: string): string => `@{${voice}}`;

/** The voice that a token names, or `undefined` when the text is not exactly one token. */
export function voiceOfToken(text: string): string | undefined {
  const match = /^@\{([a-z0-9]{1,14})\}$/.exec(text.trim());
  return match?.[1];
}

type Hit = { start: number; end: number; voice: string };

function legacyHits(text: string, names: ReadonlyMap<string, string> | undefined): Hit[] {
  const hits: Hit[] = [];
  const lower = text.toLowerCase();
  const whole = (start: number, end: number) => !isLetter(text[start - 1]) && !isLetter(text[end]);
  // "Person 3" and its other spellings, when the number follows.
  for (const word of GENERIC) {
    let from = 0;
    for (let at = lower.indexOf(word, from); at >= 0; at = lower.indexOf(word, from)) {
      from = at + word.length;
      const rest = /^\s+(\d{1,3})/.exec(text.slice(from));
      if (!rest || !whole(at, from + rest[0].length)) continue;
      hits.push({ start: at, end: from + rest[0].length, voice: `v${Number(rest[1])}` });
    }
  }
  // The owner of the device, as a capitalized word ("You", "Tú").
  for (const word of OWNER) {
    for (let at = text.indexOf(word); at >= 0; at = text.indexOf(word, at + word.length)) {
      if (whole(at, at + word.length)) hits.push({ start: at, end: at + word.length, voice: "you" });
    }
  }
  // The names that voices have now. A name found in a text that no longer holds tokens is the same person.
  for (const [voice, name] of names ?? []) {
    const wanted = name.trim().toLowerCase();
    if (wanted.length < NAME_MIN) continue;
    for (let at = lower.indexOf(wanted); at >= 0; at = lower.indexOf(wanted, at + wanted.length)) {
      if (whole(at, at + wanted.length)) hits.push({ start: at, end: at + wanted.length, voice });
    }
  }
  return hits;
}

/**
 * The text as parts: its own words, and each speaker in it where it stands. A token is always a speaker. Nothing is
 * dropped: joining the `raw` of the speakers and the text of the rest gives the text again.
 */
export function splitSpeakers(text: string, options: SplitOptions = {}): SpeakerPart[] {
  const hits: Hit[] = [];
  for (const match of text.matchAll(TOKEN)) hits.push({ start: match.index, end: match.index + match[0].length, voice: match[1] });
  if (options.legacy) hits.push(...legacyHits(text, options.names));
  // The first, and the longest where they meet: a name inside "Person 3" never splits it.
  hits.sort((a, b) => a.start - b.start || b.end - b.start - (a.end - a.start));
  const parts: SpeakerPart[] = [];
  let at = 0;
  for (const hit of hits) {
    if (hit.start < at) continue;
    if (hit.start > at) parts.push({ kind: "text", text: text.slice(at, hit.start) });
    parts.push({ kind: "speaker", voice: hit.voice, raw: text.slice(hit.start, hit.end) });
    at = hit.end;
  }
  if (at < text.length) parts.push({ kind: "text", text: text.slice(at) });
  return parts;
}

/** The text of a summary with its speakers as names (for a copy, a tip or a label that cannot hold a chip). */
export function speakerWords(text: string, name: (voice: string) => string, options: SplitOptions = {}): string {
  return splitSpeakers(text, options).map(part => (part.kind === "text" ? part.text : name(part.voice))).join("");
}

/**
 * How a chip shows a person. `confirmed`: a name that was given or confirmed (solid). `suggested`: a name that waits for a
 * yes (dashed, with a "?"). `progress`: a voice with no name whose speaker is still a first guess (dim, a soft pulse). `unnamed`:
 * a settled voice nobody named ("Persona 3"): plain, and a press names it. The owner of the device is always `confirmed`.
 */
export type ChipState = "confirmed" | "suggested" | "unnamed" | "progress";

export function chipState(voice: { voice: string; named: boolean; proposed: boolean; tentative: boolean }): ChipState {
  if (voice.voice === "you" || voice.named) return "confirmed";
  if (voice.proposed) return "suggested";
  return voice.tentative ? "progress" : "unnamed";
}

/** The voice that `voice` speaks as: itself, or the one it was merged into (a loop stops after a few steps). */
export function canonVoice(voice: string, merged: Readonly<Record<string, string>> | undefined): string {
  let at = voice;
  for (let step = 0; step < 32 && merged?.[at] !== undefined; step += 1) at = merged[at];
  return at;
}
