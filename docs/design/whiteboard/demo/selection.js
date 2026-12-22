import { arrowHeads, outline, route } from './geometry.js'

const EPS = 1e-9
const dot = (a, b) => a[0] * b[0] + a[1] * b[1]
const sub = (a, b) => [a[0] - b[0], a[1] - b[1]]
const cross = (a, b) => a[0] * b[1] - a[1] * b[0]
const clamp = (n) => Math.max(0, Math.min(1, n))
const inkTypes = new Set(['pen', 'pencil', 'highlight', 'tape'])

function interpolate(a, b, t) {
  if (t <= 0) return a
  if (t >= 1) return b
  return a.slice(0, Math.min(a.length, b.length)).map((n, i) => n + (b[i] - n) * t)
}

export function rotate(p, center, degrees) {
  if (!degrees) return p
  const a = (degrees * Math.PI) / 180
  const [x, y] = sub(p, center)
  return [
    center[0] + x * Math.cos(a) - y * Math.sin(a),
    center[1] + x * Math.sin(a) + y * Math.cos(a),
    ...p.slice(2),
  ]
}

function distanceToSegment(p, a, b) {
  const axis = sub(b, a)
  const t = clamp(dot(sub(p, a), axis) / (dot(axis, axis) || 1))
  return Math.hypot(p[0] - a[0] - axis[0] * t, p[1] - a[1] - axis[1] * t)
}

function inside(p, polygon) {
  let result = false
  for (let i = 0, prev = polygon.length - 1; i < polygon.length; prev = i++) {
    const a = polygon[prev],
      b = polygon[i]
    if (distanceToSegment(p, a, b) < EPS) return true
    if (a[1] > p[1] !== b[1] > p[1] && p[0] - a[0] < ((p[1] - a[1]) * (b[0] - a[0])) / (b[1] - a[1]))
      result = !result
  }
  return result
}

function segments(points, closed = false) {
  if (points.length < 2) return points.map((p) => [p, p])
  const edges = points.slice(1).map((p, i) => [points[i], p])
  if (closed) edges.push([points.at(-1), points[0]])
  return edges
}

// Return the parameter interval on AB covered by a disk around C.
function circleInterval(a, b, c, radius) {
  const axis = sub(b, a),
    offset = sub(c, a)
  const length2 = dot(axis, axis)
  if (!length2) return dot(offset, offset) <= radius * radius ? [0, 1] : null
  const perpendicular = cross(offset, axis) / Math.sqrt(length2)
  const gap = radius * radius - perpendicular * perpendicular
  if (gap < 0) return null
  const middle = dot(offset, axis) / length2,
    half = Math.sqrt(gap / length2)
  return [middle - half, middle + half]
}

// Intersect a parameter interval with a <= origin + velocity*t <= b.
function clipRange(range, origin, velocity, a, b) {
  if (!velocity) return origin >= a && origin <= b
  const t1 = (a - origin) / velocity,
    t2 = (b - origin) / velocity
  range[0] = Math.max(range[0], Math.min(t1, t2))
  range[1] = Math.min(range[1], Math.max(t1, t2))
  return range[0] <= range[1]
}

// A swept circular eraser is a rectangle capped by two disks. Solve the three
// intersections analytically, so widely spaced input samples never leave gaps.
function capsuleInterval(a, b, c, d, radius) {
  if (
    Math.max(a[0], b[0]) < Math.min(c[0], d[0]) - radius ||
    Math.max(c[0], d[0]) < Math.min(a[0], b[0]) - radius ||
    Math.max(a[1], b[1]) < Math.min(c[1], d[1]) - radius ||
    Math.max(c[1], d[1]) < Math.min(a[1], b[1]) - radius
  )
    return null
  const intervals = [circleInterval(a, b, c, radius)]
  const axis = sub(d, c),
    length = Math.hypot(...axis)
  if (length) {
    intervals.push(circleInterval(a, b, d, radius))
    const unit = axis.map((n) => n / length),
      position = sub(a, c),
      velocity = sub(b, a)
    const strip = [0, 1]
    if (
      clipRange(strip, dot(position, unit), dot(velocity, unit), 0, length) &&
      clipRange(strip, cross(position, unit), cross(velocity, unit), -radius, radius)
    )
      intervals.push(strip)
  }
  const touching = intervals.filter((interval) => interval && interval[1] >= 0 && interval[0] <= 1)
  if (!touching.length) return null
  return [clamp(Math.min(...touching.map((i) => i[0]))), clamp(Math.max(...touching.map((i) => i[1])))]
}

export function boxCorners(o) {
  return [
    [o.x, o.y],
    [o.x + o.w, o.y],
    [o.x + o.w, o.y + o.h],
    [o.x, o.y + o.h],
  ].map((p) => rotate(p, [o.x + o.w / 2, o.y + o.h / 2], o.angle))
}

export function transform(objects, from, to, degrees = 0) {
  const sx = from.w ? to.w / from.w : 1,
    sy = from.h ? to.h / from.h : 1
  const center = [to.x + to.w / 2, to.y + to.h / 2]
  const map = (p) =>
    rotate([to.x + (p[0] - from.x) * sx, to.y + (p[1] - from.y) * sy, ...p.slice(2)], center, degrees)
  return objects.map((o) => {
    if (o.locked) return o
    const result = { ...o }
    if (o.width != null) result.width = o.width * Math.sqrt(Math.abs(sx * sy))
    if (o.rawPoints) result.rawPoints = o.rawPoints.map(map)
    if (o.points) {
      result.points = o.points.map(map)
      // Points already rotate in world space. Retain only the orientation of their frame.
      if (degrees && inkTypes.has(o.type)) result.frameAngle = ((o.frameAngle || 0) + degrees) % 360
      if (o.bend) result.bend = map(o.bend)
      if (o.elbowPoints) result.elbowPoints = o.elbowPoints.map(map)
    } else {
      const [cx, cy] = map([o.x + o.w / 2, o.y + o.h / 2])
      // A rotated box can represent rotation and two side lengths. Preserve its
      // transformed baseline and area when nonuniform scaling would add shear.
      const angle = ((o.angle || 0) * Math.PI) / 180
      const dx = sx * Math.cos(angle),
        dy = sy * Math.sin(angle)
      const baselineScale = sx === sy ? Math.abs(sx) : Math.hypot(dx, dy)
      result.w = o.w * baselineScale
      result.h =
        o.h *
        (baselineScale
          ? Math.abs(sx * sy) / baselineScale
          : Math.hypot(sx * Math.sin(angle), sy * Math.cos(angle)))
      result.x = cx - result.w / 2
      result.y = cy - result.h / 2
      result.angle = (sx === sy ? o.angle || 0 : (Math.atan2(dy, dx) * 180) / Math.PI) + degrees
    }
    return result
  })
}

function inkPoints(o) {
  if (o.straight && (o.type === 'tape' || o.type === 'highlight') && o.points.length > 1) {
    return [o.points[0], o.points.at(-1)]
  }
  return o.points
}

// Square tape caps extend past the terminal samples along the strip direction.
function tapeParts(points, radius) {
  if (!points.length) return []
  const parts = [{ points, radius }]
  for (const reverse of [false, true]) {
    const tip = reverse ? points.at(-1) : points[0]
    let neighbor
    for (let offset = 1; offset < points.length; offset++) {
      const p = points[reverse ? points.length - 1 - offset : offset]
      if (Math.hypot(tip[0] - p[0], tip[1] - p[1]) > EPS) {
        neighbor = p
        break
      }
    }
    if (!neighbor) {
      const [x, y] = tip
      return [
        {
          points: [
            [x - radius, y - radius],
            [x + radius, y - radius],
            [x + radius, y + radius],
            [x - radius, y + radius],
          ],
          radius: 0,
          closed: true,
        },
      ]
    }
    const axis = sub(tip, neighbor),
      scale = radius / Math.hypot(...axis)
    const along = axis.map((n) => n * scale),
      side = [-along[1], along[0]]
    const cap = [
      [0, -1],
      [1, -1],
      [1, 1],
      [0, 1],
    ].map(([u, v]) => [tip[0] + u * along[0] + v * side[0], tip[1] + u * along[1] + v * side[1]])
    parts.push({ points: cap, radius: 0, closed: true })
  }
  return parts
}

// All queries use the same outlines as the shape/connector renderer.
function parts(o, all) {
  const radius = (o.width || 0) / 2
  if (o.type === 'tape') return tapeParts(inkPoints(o), radius)
  if (inkTypes.has(o.type)) return [{ points: inkPoints(o), radius }]
  if (o.type === 'arrow') {
    const shaft = route(o, all)
    const heads = arrowHeads(o, all, shaft).map((head) =>
      head.kind === 'dot'
        ? { points: [head.center], radius: head.radius }
        : { points: head.points, radius, closed: head.kind === 'filled' },
    )
    return [{ points: shaft, radius }, ...heads]
  }
  if (o.type === 'shape') return [{ points: outline(o), radius, closed: o.shape !== 'line' }]
  return [{ points: boxCorners(o), radius: 0, closed: true }]
}

// Selection handles and the PNG crop share this frame. Culling uses axis-aligned bounds.
export function selectionFrame(objects, all, groupAngle = 0) {
  if (!objects.length) return null
  const o = objects[0]
  if (objects.length === 1 && !o.points) return { x: o.x, y: o.y, w: o.w, h: o.h, angle: o.angle || 0 }
  const angle = objects.length === 1 ? o.frameAngle || 0 : groupAngle
  return { ...bounds(objects, all, angle), angle }
}

export function bounds(objects, all = objects, angle = 0) {
  let left = Infinity,
    right = -Infinity,
    top = Infinity,
    bottom = -Infinity
  for (const o of objects)
    for (const { points, radius } of parts(o, all)) {
      for (const point of points) {
        const [x, y] = angle ? rotate(point, [0, 0], -angle) : point
        left = Math.min(left, x - radius)
        right = Math.max(right, x + radius)
        top = Math.min(top, y - radius)
        bottom = Math.max(bottom, y + radius)
      }
    }
  if (left === Infinity) return null
  const w = right - left,
    h = bottom - top
  if (!angle) return { x: left, y: top, w, h }
  const [cx, cy] = rotate([left + w / 2, top + h / 2], [0, 0], angle)
  return { x: cx - w / 2, y: cy - h / 2, w, h }
}

export function hit(objects, p, tolerance = 0) {
  for (let i = objects.length - 1; i >= 0; i--) {
    for (const part of parts(objects[i], objects)) {
      if (part.closed && inside(p, part.points)) return objects[i]
      if (
        segments(part.points, part.closed).some(([a, b]) => distanceToSegment(p, a, b) <= part.radius + tolerance)
      )
        return objects[i]
    }
  }
  return null
}

// Two endpoints can both be inside a concave lasso while the edge leaves it.
// Inspect the intervals between every boundary crossing in that case.
function enclosed(a, b, radius, polygon, edges) {
  if (!inside(a, polygon) || !inside(b, polygon)) return false
  const axis = sub(b, a),
    cuts = [0, 1]
  for (const [c, d] of edges) {
    if (radius > EPS && capsuleInterval(a, b, c, d, radius - EPS)) return false
    const side = sub(d, c),
      offset = sub(c, a),
      determinant = cross(axis, side)
    if (!determinant) continue
    const t = cross(offset, side) / determinant,
      u = cross(offset, axis) / determinant
    if (t > 0 && t < 1 && u >= 0 && u <= 1) cuts.push(t)
  }
  if (cuts.length === 2) return inside(interpolate(a, b, 0.5), polygon)
  cuts.sort((x, y) => x - y)
  return cuts.slice(1).every((t, i) => inside(interpolate(a, b, (cuts[i] + t) / 2), polygon))
}

export function lasso(objects, polygon, all = objects, visibleText) {
  if (polygon.length < 3) return []
  const edges = segments(polygon, true)
  return objects.filter((o) => {
    // On unfilled labels, test the middle half of every visible line, excluding unused box space.
    if (o.type === 'text' && !o.language && (!o.fill || o.fill === 'none') && visibleText?.has(o.id)) {
      const lines = visibleText.get(o.id).filter((b) => b.width && b.y < o.h && b.y + b.height > 0)
      if (lines.length)
        return lines.every((b) => {
          const center = [o.x + o.w / 2, o.y + o.h / 2]
          const at = (t) => rotate([o.x + b.x + b.width * t, o.y + b.y + b.height / 2], center, o.angle)
          return enclosed(at(0.25), at(0.75), 0, polygon, edges)
        })
    }
    return parts(o, all).every(
      (part) =>
        part.points.length &&
        segments(part.points, part.closed).every(([a, b]) => enclosed(a, b, part.radius, polygon, edges)),
    )
  })
}

function touched(part, sweep, radius, filled) {
  if (filled && part.closed && sweep.some(([p]) => inside(p, part.points))) return true
  return segments(part.points, part.closed).some(([a, b]) =>
    sweep.some(([c, d]) => capsuleInterval(a, b, c, d, radius + part.radius)),
  )
}

// Split the centerline at both boundaries of the swept disk. Account for the
// width of the new end caps and retain pressure and time at each cut.
export const canErase = (o) => !o.locked && inkTypes.has(o.type)

function cutStroke(o, c, d, radius) {
  if (!canErase(o)) return [o]
  const points = inkPoints(o)
  const reach = radius + (o.width || 0) / 2
  const pieces = []
  let current = [],
    changed = false
  const flush = () => {
    if (current.length > 1) pieces.push({ ...o, points: current, id: pieces.length ? crypto.randomUUID() : o.id })
    current = []
  }
  for (const [a, b] of segments(points)) {
    const cut = capsuleInterval(a, b, c, d, reach)
    if (!current.length) current.push(a)
    if (!cut || cut[1] - cut[0] < EPS) {
      current.push(b)
      continue
    }
    changed = true
    if (cut[0] > EPS) current.push(interpolate(a, b, cut[0]))
    flush()
    if (cut[1] < 1 - EPS) current.push(interpolate(a, b, cut[1]), b)
  }
  if (!changed) return [o]
  flush()
  return pieces
}

export function erase(objects, points, radius, partial = false) {
  const sweep = segments(points)
  if (partial)
    return sweep.reduce((scene, [a, b]) => scene.flatMap((o) => cutStroke(o, a, b, Math.max(0, radius))), objects)
  return objects.filter(
    (o) => !canErase(o) || !parts(o, objects).some((part) => touched(part, sweep, Math.max(0, radius), true)),
  )
}

// Flat groups keep each member in its original layer and coordinate system.
export function groupCommand(items) {
  if (items.length < 2 || items.some((o) => o.locked)) return null
  return items[0].groupId && items.every((o) => o.groupId === items[0].groupId) ? 'ungroup' : 'group'
}

export function selectionIds(items, scene) {
  const ids = new Set(items.map((o) => o.id))
  const groups = new Set(items.map((o) => o.groupId).filter(Boolean))
  if (groups.size) for (const o of scene) if (groups.has(o.groupId)) ids.add(o.id)
  return [...ids]
}
