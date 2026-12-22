type SegmenterCtor = new (locale?: string, options?: { granularity: "grapheme" }) => {
  segment(input: string): Iterable<{ segment: string }>;
};

const Segmenter = (Intl as unknown as { Segmenter?: SegmenterCtor }).Segmenter;
const segmenter = Segmenter ? new Segmenter(undefined, { granularity: "grapheme" }) : null;

/**
 * Splits a direct Unicode emoji paste into validated grapheme glyphs (up to 32).
 * Returns an empty array if the string contains ordinary non-emoji text.
 */
export function emojis(text: string): string[] {
  if (!text || text.length > 1024) return [];
  const raw = segmenter
    ? Array.from(segmenter.segment(text.trim()), s => s.segment)
    : [...text.trim()];
  const glyphs = raw.filter(s => s.trim());
  return glyphs.length <= 32 &&
    glyphs.every(s => s.length <= 64 && /\p{Extended_Pictographic}|^\p{Regional_Indicator}{2}$|\u20e3/u.test(s))
    ? glyphs
    : [];
}

export const CURATED_EMOJIS: readonly string[] = [
  "😀", "😃", "😁", "😂", "🥹", "😊",
  "😍", "😎", "🤩", "🤓", "🤔", "🧐",
  "🤯", "😅", "😴", "😬", "😢", "😡",
  "👍", "👎", "👏", "🙌", "💪", "🤝",
  "👉", "👀", "❤️", "💚", "💙", "💜",
  "🔥", "✨", "🎉", "🚀", "💡", "🎯",
  "📌", "📝", "📣", "⏰", "🐛", "🧩",
  "🛠️", "💻", "🌍", "☀️", "🌈", "🌱",
  "✅", "❌", "⚠️", "❓", "💯", "🏆",
  "👩‍💻", "🧑🏽‍🚀", "🥳", "🤖", "🐱", "🐶",
  "❗", "⭐", "📎", "📊", "📈", "🗓️",
  "🔔", "😮", "💬",
];
