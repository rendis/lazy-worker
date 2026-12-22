const segmenter = new Intl.Segmenter(undefined, { granularity: 'grapheme' })
export function emojis(text) {
  if (!text || text.length > 1024) return []
  const glyphs = Array.from(segmenter.segment(text.trim()), (s) => s.segment).filter((s) => s.trim())
  return glyphs.length <= 32 &&
    glyphs.every((s) => s.length <= 64 && /\p{Extended_Pictographic}|^\p{Regional_Indicator}{2}$|\u20e3/u.test(s))
    ? glyphs
    : []
}
