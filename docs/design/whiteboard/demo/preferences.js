import { languages } from './code.js'
// Only explicit control choices belong here. Documents and their undo logs stay separate.
const key = 'lw.whiteboard.controls.v2'
const color = (c) => typeof c === 'string' && /^#[a-f0-9]{6}$/i.test(c)
const variants = {
  language: ['', 'auto', ...languages],
  shape: ['rect', 'round', 'ellipse', 'diamond', 'triangle', 'star'],
  path: ['straight', 'elbow', 'curve', 'free'],
  headStart: ['none', 'open', 'filled', 'dot'],
  headEnd: ['none', 'open', 'filled', 'dot'],
  dash: ['solid', 'dash', 'dot'],
  borderDash: ['solid', 'dash', 'dot'],
  align: ['left', 'center', 'right'],
  list: ['none', 'bullet', 'number'],
  font: ['system-ui', 'Georgia', 'monospace', 'Helvetica', 'Verdana'],
}
const ranges = {
  width: [0.01, 400],
  borderWidth: [0, 4],
  size: [0.25, 400],
  duration: [0.3, 5],
  lineHeight: [0, 3],
  stability: [0, 1],
  opacity: [0, 1],
  fillOpacity: [0, 1],
  dim: [0.1, 0.9],
  radius: [0, 400],
}
export function readPreferences() {
  try {
    const saved = JSON.parse(localStorage.getItem(key))
    if (saved && typeof saved === 'object' && !Array.isArray(saved)) return saved
  } catch {}
  return {}
}
export function savePreferences(patch) {
  localStorage.setItem(key, JSON.stringify({ ...readPreferences(), ...patch }))
}
export function restoreControls(e, config) {
  const text = {
    bold: false,
    italic: false,
    underline: false,
    strike: false,
    font: 'system-ui',
    align: 'left',
    lineHeight: 0,
    list: 'none',
  }
  for (const [type, style] of Object.entries(e.styles)) {
    const allowed = ['text', 'note'].includes(type) ? { ...text, ...style } : style
    if (type === 'text') allowed.language ??= ''
    for (const name of ['colorPaper', 'textPaper']) {
      const value = config.styles?.[type]?.[name]
      if (color(value)) style[name] = value
    }
    for (const [name, original] of Object.entries(allowed)) {
      const value = config.styles?.[type]?.[name] ?? (name === 'duration' ? config.laserSeconds : undefined)
      const range = ranges[name]
      if (
        typeof original === 'boolean'
          ? typeof value === 'boolean'
          : range
            ? Number.isFinite(value) && value >= range[0] && value <= range[1]
            : variants[name]
              ? variants[name].includes(value)
              : color(value) || (name === 'fill' && type === 'text' && value === 'none')
      )
        style[name] = value
    }
  }
  // Older boards stored a single eraser diameter. Keep it in the active slot.
  const eraser = e.styles.eraser,
    saved = config.styles?.eraser
  if (eraser) {
    if (
      Array.isArray(saved?.sizes) &&
      saved.sizes.length === 3 &&
      saved.sizes.every((n) => Number.isFinite(n) && n >= 0.25 && n <= 400)
    )
      eraser.sizes = [...saved.sizes]
    if ([0, 1, 2].includes(saved?.slot)) eraser.slot = saved.slot
    eraser.sizes[eraser.slot] = eraser.size
  }
  for (const name of Object.keys(e.prefs))
    if (typeof config.prefs?.[name] === 'boolean') e.prefs[name] = config.prefs[name]
  if (color(config.paper?.color) && ['plain', 'grid', 'dots'].includes(config.paper.pattern))
    e.defaultPaper = { color: config.paper.color, pattern: config.paper.pattern }
}
