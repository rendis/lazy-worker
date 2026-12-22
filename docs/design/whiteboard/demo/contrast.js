// Board colors are six-digit sRGB. Keep readability adjustments out of saved styles.
function luminance(hex) {
  const [r, g, b] = hex
    .slice(1)
    .match(/../g)
    .map((pair) => {
      const v = parseInt(pair, 16) / 255
      return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4
    })
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}

export function contrast(a, b) {
  const x = luminance(a),
    y = luminance(b)
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05)
}

export function opposite(color) {
  return luminance(color) > 0.179 ? '#000000' : '#ffffff'
}

// Only adapt low-contrast colors at render time. Keep intentional choices on their original background.
function mix(a, b, t) {
  return (
    '#' +
    [1, 3, 5]
      .map((i) =>
        Math.round(parseInt(a.slice(i, i + 2), 16) * (1 - t) + parseInt(b.slice(i, i + 2), 16) * t)
          .toString(16)
          .padStart(2, '0'),
      )
      .join('')
  )
}
function readable(color, paper, min) {
  if (contrast(color, paper) >= min) return color
  const target = opposite(paper)
  const channels = color
    .slice(1)
    .match(/../g)
    .map((c) => parseInt(c, 16))
  if (Math.max(...channels) - Math.min(...channels) < 20) return target
  for (let step = 1; step < 10; step++) {
    const tint = mix(color, target, step / 10)
    if (contrast(tint, paper) >= min) return tint
  }
  return target
}
export function textPaper(o, paper) {
  if (!o.fill || o.fill === 'none') return paper
  if (o.type === 'shape') return o.filled ? mix(paper, o.fill, o.fillOpacity ?? 1) : paper
  return o.fill
}
export function displayStyle(o, paper) {
  if (!paper) return o
  let result = o
  if (o.color && ['pen', 'pencil', 'arrow', 'shape'].includes(o.type) && o.colorPaper !== paper)
    result = { ...o, color: readable(o.color, paper, 2) }
  if (o.text && !o.language) {
    const background = textPaper(o, paper)
    if (o.textPaper !== background)
      result = { ...result, textColor: readable(o.textColor || '#292923', background, 4.5) }
  }
  return result
}
