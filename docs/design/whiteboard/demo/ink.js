import { getStroke } from 'perfect-freehand'

const distance = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1])
const midpoint = (a, b) => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2]

export function free(points, width) {
  const outline = getStroke(points, { size: width, thinning: 0.38, smoothing: 0.65, last: true })
  if (!outline.length) return ''
  const segments = outline.map((point, i) =>
    `Q ${point} ${midpoint(point, outline[(i + 1) % outline.length])}`)
  return `M ${midpoint(outline.at(-1), outline[0])} ${segments.join(' ')} Z`
}

function edgeDistance(p, a, b) {
  const dx = b[0] - a[0]
  const dy = b[1] - a[1]
  const t = Math.max(0, Math.min(1, ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy || 1)))
  return distance(p, [a[0] + dx * t, a[1] + dy * t])
}

export function recognize(points) {
  if (points.length < 4) return null
  let left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity
  for (const [x, y] of points) {
    left = Math.min(left, x)
    right = Math.max(right, x)
    top = Math.min(top, y)
    bottom = Math.max(bottom, y)
  }
  const w = right - left, h = bottom - top
  if (Math.min(w, h) < 10) return null
  const ring = points.map(([x, y]) => [(x - left) / w, (y - top) / h])
  if (distance(ring[0], ring.at(-1)) > 0.23) return null
  let area = 0, perimeter = 0, radialError = 0, edgeError = 0
  for (let i = 0; i < ring.length; i++) {
    const a = ring[i], b = ring[(i + 1) % ring.length]
    const length = distance(a, b)
    const [x, y] = midpoint(a, b)
    area += (a[0] * b[1] - a[1] * b[0]) / 2
    perimeter += length
    radialError += length * Math.abs(Math.hypot(x - 0.5, y - 0.5) - 0.5)
    edgeError += length * Math.min(x, 1 - x, y, 1 - y)
  }
  area = Math.abs(area)
  if (perimeter > 4.8 || perimeter < 2.7) return null
  if (area > 0.84 && edgeError / perimeter < 0.045) return 'rect'
  if (area > 0.67 && area < 0.87 && radialError / perimeter < 0.044) return 'ellipse'
  if (area < 0.37 || area > 0.61) return null

  // Fit three sides from corner candidates, independent of where the gesture began.
  const farthest = (from) => ring.reduce((best, p) => distance(p, from) > distance(best, from) ? p : best)
  const a = farthest(ring[0]), b = farthest(a)
  const c = ring.reduce((best, p) => edgeDistance(p, a, b) > edgeDistance(best, a, b) ? p : best)
  const fits = ring.every(p => Math.min(edgeDistance(p, a, b), edgeDistance(p, b, c), edgeDistance(p, c, a)) < 0.10)
  return fits ? 'triangle' : null
}

export function arrow(start, end, width, curve, both) {
  const [dx, dy] = [end[0] - start[0], end[1] - start[1]]
  const length = Math.hypot(dx, dy)
  if (!length) return ''
  const mid = midpoint(start, end)
  const control = [mid[0] + dy * 0.28, mid[1] - dx * 0.28]
  const headLength = Math.min(length * 0.4, Math.max(10, width * 4))
  function head(tip, from) {
    const angle = Math.atan2(from[1] - tip[1], from[0] - tip[0])
    const wing = offset => [tip[0] + headLength * Math.cos(angle + offset), tip[1] + headLength * Math.sin(angle + offset)]
    return `M ${wing(-0.49)} L ${tip} L ${wing(0.49)}`
  }
  const shaft = curve ? `Q ${control} ${end}` : `L ${end}`
  return [`M ${start} ${shaft}`, head(end, curve ? control : start), both ? head(start, curve ? control : end) : ''].join(' ').trim()
}
