import { getStroke, getStrokePoints } from 'perfect-freehand'
import { outline } from './geometry.js'
import { recognize as recognizeBasic } from './ink.js'

const clamp = (value, fallback = 0.5) => Math.max(0, Math.min(1, Number.isFinite(value) ? value : fallback))
const distance = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1])
const midpoint = (a, b) => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2]
const xy = (p) =>
  p
    .slice(0, 2)
    .map((v) => Math.round(v * 1000) / 1000)
    .join(' ')

function svg(tag, attributes) {
  const node = document.createElementNS('http://www.w3.org/2000/svg', tag)
  for (const [key, value] of Object.entries(attributes)) node.setAttribute(key, value)
  return node
}

function perimeterPath(ring) {
  const start = midpoint(ring.at(-1), ring[0])
  const edges = ring.map((p, i) => `Q${xy(p)} ${xy(midpoint(p, ring[(i + 1) % ring.length]))}`)
  return `M${xy(start)} ${edges.join(' ')} Z`
}

// Small tile in world units. The grain moves with the mark and survives vector export.
let nextPattern = 0
const grain = Array.from({ length: 90 }, (_, i) => {
  const x = ((i * 67 + (i % 7) * 21) % 127) / 12
  const y = ((i * 37 + (i % 5) * 11) % 131) / 12
  return `M${xy([x, y])}l.4 -.23`
}).join(' ')

function graphite(group, color, origin) {
  const id = `wb-graphite-${++nextPattern}`
  const defs = svg('defs', {})
  const pattern = svg('pattern', {
    id,
    patternUnits: 'userSpaceOnUse',
    x: origin[0],
    y: origin[1],
    width: 11,
    height: 11,
  })
  pattern.append(
    svg('rect', { width: 11, height: 11, fill: color, opacity: 0.34 }),
    svg('path', { d: grain, stroke: color, opacity: 0.84, 'stroke-width': 0.69, 'stroke-linecap': 'round' }),
  )
  defs.append(pattern)
  group.append(defs)
  return `url(#${id})`
}

function band(points, width, color, straight, stability, tape) {
  const ends = [points[0], points.at(-1)]
  let d = `M${xy(ends[0])} L${xy(ends[1])}`
  if (!straight && points.length > 2) {
    const spine = getStrokePoints(points, { size: width, streamline: stability * 0.75, last: true }).map(
      (p) => p.point,
    )
    const curves = spine.slice(1, -1).map((p, i) => `Q${xy(p)} ${xy(midpoint(p, spine[i + 2]))}`)
    d = `M${xy(ends[0])} ${curves.join(' ')} L${xy(ends[1])}`
  }
  return svg('path', {
    d,
    fill: 'none',
    stroke: color,
    'stroke-width': width,
    'stroke-linejoin': 'round',
    'stroke-linecap': tape ? 'square' : 'round',
  })
}

export function inkOutline(points, width, options) {
  const pencil = options.type === 'pencil'
  const [ox, oy] = points[0]
  const stylus = points.some((p) => p[2] > 0)
  let velocity = 0.5
  const samples = points.map((p, i) => {
    if (i) {
      const dt = Math.max(1, p[3] - points[i - 1][3] || 16)
      const mix = 1 - Math.exp(-dt / 24)
      velocity += (distance(p, points[i - 1]) / dt - velocity) * mix
    }
    const force = stylus ? (clamp(p[2], 0) - 0.5) * 0.65 : 0
    const movement = (0.65 - Math.min(1.5, velocity)) * 0.252
    return [p[0] - ox, p[1] - oy, clamp(0.5 + force + movement)]
  })
  const taper = width * 3.32
  const ring = getStroke(samples, {
    size: width,
    thinning: pencil ? 0.24 : 0.56,
    smoothing: 0.58,
    streamline: pencil ? 0.304 : 0.29,
    simulatePressure: false,
    last: true,
    start: { taper },
    // Sparse samples stretch a tapered graphite tip until it fades well before release.
    // Keep the nib width at the final sample without extending the cap past it.
    end: pencil ? { taper: 0, cap: false } : { taper: taper * 1.4 },
  })
  return perimeterPath(ring.map(([x, y]) => [x + ox, y + oy]))
}

export function stroke(o) {
  const { points = [], type } = o
  const tape = type === 'tape',
    highlight = type === 'highlight',
    pencil = type === 'pencil'
  const defaultWidth = tape ? 24 : highlight ? 17 : pencil ? 2 : 2.6
  const width = Number.isFinite(o.width) && o.width > 0 ? o.width : defaultWidth
  const fallback = highlight ? '#ffdc41' : tape ? '#6aa59b' : pencil ? '#474641' : '#cd413d'
  const color = /^#(?:[a-f\d]{3}|[a-f\d]{6})$/i.test(o.color) ? o.color : fallback
  const opacity = tape ? (o.revealed ? 0.15 : 1) : clamp(o.opacity, highlight ? 0.38 : pencil ? 0.9 : 1)
  const group = svg('g', { opacity })
  if (!points.length) return group

  if (points.length === 1 || points.every((p) => distance(p, points[0]) < 0.01)) {
    const [x, y] = points[0]
    const fill = pencil ? graphite(group, color, points[0]) : color
    group.append(
      tape
        ? svg('rect', { x: x - width / 2, y: y - width / 2, width, height: width, fill })
        : svg('circle', { cx: x, cy: y, r: width / 2, fill }),
    )
  } else if (tape || highlight) {
    group.append(band(points, width, color, o.straight, clamp(o.stability, 0.38), tape))
  } else {
    const fill = pencil ? graphite(group, color, points[0]) : color
    group.append(svg('path', { d: inkOutline(points, width, o), fill }))
  }
  return group
}

function bounds(points) {
  let left = Infinity,
    right = -Infinity,
    top = Infinity,
    bottom = -Infinity
  for (const [x, y] of points) {
    left = Math.min(left, x)
    right = Math.max(right, x)
    top = Math.min(top, y)
    bottom = Math.max(bottom, y)
  }
  return { left, top, w: right - left, h: bottom - top }
}

// Sample by distance so a slow corner carries no more weight than a fast one.
function samples(points) {
  const lengths = [0]
  for (let i = 1; i < points.length; i++) lengths.push(lengths[i - 1] + distance(points[i - 1], points[i]))
  const length = lengths.at(-1)
  if (length < 2.35 || length > 6) return null
  let i = 1
  const path = Array.from({ length: 65 }, (_, k) => {
    const at = (length * k) / 64
    while (i < points.length - 1 && lengths[i] < at) i++
    const t = (at - lengths[i - 1]) / (lengths[i] - lengths[i - 1] || 1)
    return points[i - 1].map((v, j) => v + t * (points[i][j] - v))
  })
  return { path, length }
}

const models = ['rect', 'ellipse', 'triangle', 'diamond', 'star'].map((shape) => {
  const edge = outline({ x: 0, y: 0, w: 1, h: 1, shape })
  return [shape, samples([...edge, edge[0]])]
})

// Score both directions. A retraced side is fine, a missing side is not.
function error(from, to) {
  let sum = 0
  for (const [x, y] of from) {
    let nearest = Infinity
    for (const [a, b] of to) nearest = Math.min(nearest, (x - a) ** 2 + (y - b) ** 2)
    if (nearest > 0.23 ** 2) return Infinity
    sum += Math.sqrt(nearest)
  }
  return sum / from.length
}
export function recognize(points) {
  if (points.length < 4) return null
  const { left, top, w, h } = bounds(points)
  if (Math.min(w, h) < 10) return null
  const sample = samples(points.map(([x, y]) => [(x - left) / w, (y - top) / h]))
  if (!sample) return null
  let match = null,
    best = 0.085
  for (const [shape, model] of models) {
    // Break close matches (slanted box vs oval) by normalized perimeter.
    const score =
      (error(sample.path, model.path) + error(model.path, sample.path)) / 2 +
      0.035 * Math.abs(sample.length / model.length - 1)
    if (score < best) {
      match = shape
      best = score
    }
  }
  return match || recognizeBasic(points)
}
