// All coordinates are board units. An attachment names a segment of a shape's local
// perimeter, so its position survives movement, rotation and nonuniform resizing.
export const foldSize = (o) => Math.min(30, Math.min(o.w, o.h) * 0.16)
const boxTargets = new Set(['text', 'emoji', 'image'])
export const needsAnchorFrame = (o) => boxTargets.has(o.type)
const canAnchor = (o) => o.type === 'shape' || o.type === 'note' || needsAnchorFrame(o)
export const anchorTarget = (ref, objects) => ref && objects.find((item) => item.id === ref.id && canAnchor(item))
const TAU = 2 * Math.PI
const lerp = (a, b, t) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
const distance = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1])
const clamp = (t, lo, hi) => Math.max(lo, Math.min(hi, t))
const center = (s) => [s.x + s.w / 2, s.y + s.h / 2]
const svg = (name, attrs = {}) => {
  const el = document.createElementNS('http://www.w3.org/2000/svg', name)
  for (const [key, value] of Object.entries(attrs)) el.setAttribute(key, String(value))
  return el
}
const color = (value, fallback) => (/^#(?:[0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i.test(value) ? value : fallback)

function rotate(p, origin, degrees) {
  const angle = ((degrees || 0) * Math.PI) / 180
  const dx = p[0] - origin[0],
    dy = p[1] - origin[1]
  return [
    origin[0] + dx * Math.cos(angle) - dy * Math.sin(angle),
    origin[1] + dx * Math.sin(angle) + dy * Math.cos(angle),
  ]
}

function vertices(s) {
  const { x, y, w, h } = s
  let unit
  switch (s.shape) {
    case 'diamond':
      unit = [
        [0.5, 0],
        [1, 0.5],
        [0.5, 1],
        [0, 0.5],
      ]
      break
    case 'triangle':
      unit = [
        [0.5, 0],
        [1, 1],
        [0, 1],
      ]
      break
    case 'line':
      unit = [
        [0, 0],
        [1, 1],
      ]
      break
    case 'star': {
      unit = Array.from({ length: 10 }, (_, i) => {
        const a = (i * Math.PI) / 5 - Math.PI / 2,
          r = i % 2 ? 0.44 : 1
        return [Math.cos(a) * r, Math.sin(a) * r]
      })
      const xs = unit.map((p) => p[0]),
        ys = unit.map((p) => p[1])
      const l = Math.min(...xs),
        r = Math.max(...xs),
        t = Math.min(...ys),
        b = Math.max(...ys)
      unit = unit.map(([px, py]) => [(px - l) / (r - l), (py - t) / (b - t)])
      break
    }
    default:
      unit = [
        [0, 0],
        [1, 0],
        [1, 1],
        [0, 1],
      ]
  }
  return unit.map(([px, py]) => [x + px * w, y + py * h])
}

const roundRadius = (s) => clamp(s.radius ?? 12, 0, Math.min(s.w, s.h) / 2)
const line = (a, b) => ({ a, b, at: (t) => lerp(a, b, t) })
function arc(cx, cy, rx, ry, start, sweep) {
  return { at: (t) => [cx + rx * Math.cos(start + sweep * t), cy + ry * Math.sin(start + sweep * t)] }
}

function perimeter(s) {
  const { x, y, w, h } = s
  if (s.type === 'note') {
    const fold = foldSize(s)
    const corners = [
      [x, y],
      [x + w, y],
      [x + w, y + h - fold],
      [x + w - fold, y + h],
      [x, y + h],
    ]
    return corners.map((p, i) => line(p, corners[(i + 1) % corners.length]))
  }
  if (s.shape === 'ellipse') {
    return Array.from({ length: 4 }, (_, i) => arc(x + w / 2, y + h / 2, w / 2, h / 2, (i * TAU) / 4, TAU / 4))
  }
  if (s.shape === 'round') {
    const r = roundRadius(s),
      right = x + w,
      bottom = y + h
    return [
      line([x + r, y], [right - r, y]),
      arc(right - r, y + r, r, r, -TAU / 4, TAU / 4),
      line([right, y + r], [right, bottom - r]),
      arc(right - r, bottom - r, r, r, 0, TAU / 4),
      line([right - r, bottom], [x + r, bottom]),
      arc(x + r, bottom - r, r, r, TAU / 4, TAU / 4),
      line([x, bottom - r], [x, y + r]),
      arc(x + r, y + r, r, r, TAU / 2, TAU / 4),
    ]
  }
  const v = vertices(s)
  return v.slice(0, s.shape === 'line' ? 1 : v.length).map((p, i) => line(p, v[(i + 1) % v.length]))
}

export function outline(s) {
  const origin = center(s)
  if (s.shape === 'line') return vertices(s).map((p) => rotate(p, origin, s.angle))
  const points = []
  for (const seg of perimeter(s)) {
    const steps = seg.a ? 1 : 24
    for (let i = 0; i < steps; i++) points.push(rotate(seg.at(i / steps), origin, s.angle))
  }
  return points
}

function nearest(seg, p) {
  if (seg.a) {
    const dx = seg.b[0] - seg.a[0],
      dy = seg.b[1] - seg.a[1]
    return clamp(((p[0] - seg.a[0]) * dx + (p[1] - seg.a[1]) * dy) / (dx * dx + dy * dy || 1), 0, 1)
  }
  // Bracket the nearest minimum before refining, including both ends of the arc.
  let best = 0
  const d = (t) => distance(seg.at(t), p)
  for (let i = 1; i <= 8; i++) if (d(i / 8) < d(best)) best = i / 8
  let lo = Math.max(0, best - 0.125),
    hi = Math.min(1, best + 0.125)
  for (let i = 0; i < 28; i++) {
    const m = (hi - lo) / 3
    if (d(lo + m) < d(hi - m)) hi -= m
    else lo += m
  }
  const t = (lo + hi) / 2
  return d(t) < d(best) ? t : best
}

export function anchor(point, objects, tolerance = 10) {
  let best = null,
    limit = tolerance
  for (let i = objects.length - 1; i >= 0; i--) {
    const s = objects[i]
    if (!canAnchor(s)) continue
    const p = rotate(point, center(s), -s.angle)
    if (p[0] < s.x - limit || p[0] > s.x + s.w + limit || p[1] < s.y - limit || p[1] > s.y + s.h + limit) continue
    for (const [edge, seg] of perimeter(s).entries()) {
      const t = nearest(seg, p),
        dist = distance(seg.at(t), p)
      if (dist < limit || (!best && dist <= limit)) {
        limit = dist
        best = { id: s.id, edge, t }
      }
    }
  }
  return best
}

export function anchorPoint(ref, shape) {
  const edge = shape && perimeter(shape)[ref.edge]
  return edge ? rotate(edge.at(clamp(ref.t, 0, 1)), center(shape), shape.angle) : null
}

function endpoint(ref, fallback, objects) {
  const s = anchorTarget(ref, objects)
  const seg = s && perimeter(s)[ref.edge]
  if (!seg) return { point: [fallback[0], fallback[1]] }
  const t = clamp(ref.t, 0, 1),
    origin = center(s)
  const point = rotate(seg.at(t), origin, s.angle)
  const before = rotate(seg.at(Math.max(0, t - 0.001)), origin, s.angle)
  const after = rotate(seg.at(Math.min(1, t + 0.001)), origin, s.angle)
  let nx = after[1] - before[1],
    ny = before[0] - after[0]
  if (nx === 0 && ny === 0) [nx, ny] = [point[0] - origin[0], point[1] - origin[1]]
  const axis = Math.abs(nx) >= Math.abs(ny) ? 0 : 1
  const dir = Math.sign(axis === 0 ? nx : ny) || 1
  const corners = vertices({ ...s, shape: 'rect' }).map((p) => rotate(p, origin, s.angle))
  const box = [
    Math.min(...corners.map((p) => p[0])),
    Math.min(...corners.map((p) => p[1])),
    Math.max(...corners.map((p) => p[0])),
    Math.max(...corners.map((p) => p[1])),
  ]
  return { point, axis, dir, box, shape: s, normal: [nx, ny] }
}

function crosses(a, b, box) {
  if (a[0] === b[0])
    return a[0] > box[0] && a[0] < box[2] && Math.min(a[1], b[1]) < box[3] && Math.max(a[1], b[1]) > box[1]
  return a[1] > box[1] && a[1] < box[3] && Math.min(a[0], b[0]) < box[2] && Math.max(a[0], b[0]) > box[0]
}

function elbows(start, end, bend, curved = false) {
  // Leave room for a smooth turn, but stop short of the opposite node.
  const reach = curved ? clamp(distance(start.point, end.point) * 0.3, 12, 96) : 12
  function lead(port, other) {
    if (!port.box) return port.point
    const { axis, dir: sign } = port
    const result = [...port.point]
    const edge = port.box[axis + (sign > 0 ? 2 : 0)]
    const gap = other.box ? (other.box[axis + (sign > 0 ? 0 : 2)] - edge) * sign : Infinity
    const manualGap = bend ? (bend[axis] - edge) * sign : Infinity
    result[axis] =
      edge + sign * Math.min(reach, gap > 0 ? gap / 2 : Infinity, manualGap > 0 ? manualGap : Infinity)
    return result
  }
  const a = lead(start, end),
    b = lead(end, start)
  const boxes = [start.box, end.box].filter(Boolean)
  if (bend) {
    if (!boxes.length) return [a, [bend[0], a[1]], bend, [b[0], bend[1]], b]
    // Prefer a continuous run through the handle over a U-turn at either port.
    const choices = [
      [
        [a[0], bend[1]],
        [b[0], bend[1]],
      ],
      [
        [bend[0], a[1]],
        [bend[0], b[1]],
      ],
      [
        [bend[0], a[1]],
        [b[0], bend[1]],
      ],
      [
        [a[0], bend[1]],
        [bend[0], b[1]],
      ],
    ]
    for (const [left, right] of choices) {
      const manual = [start.point, a, left, bend, right, b, end.point]
      const clean = simplify(manual)
      const reverses = clean.some(
        ([x, y], i) =>
          i > 1 &&
          (x - clean[i - 1][0]) * (clean[i - 1][0] - clean[i - 2][0]) +
            (y - clean[i - 1][1]) * (clean[i - 1][1] - clean[i - 2][1]) <
            0,
      )
      if (!reverses && !manual.some((p, i) => i && boxes.some((box) => crosses(manual[i - 1], p, box))))
        return manual
    }
  }
  const candidates = [[[b[0], a[1]]], [[a[0], b[1]]]]
  const mid = lerp(a, b, 0.5)
  const xs = [mid[0]],
    ys = [mid[1]]
  for (const box of boxes) {
    xs.push(box[0] - 12, box[2] + 12)
    ys.push(box[1] - 12, box[3] + 12)
  }
  for (const x of xs)
    candidates.push([
      [x, a[1]],
      [x, b[1]],
    ])
  for (const y of ys)
    candidates.push([
      [a[0], y],
      [b[0], y],
    ])
  let best,
    minHits = Infinity,
    minLength = Infinity
  for (const corners of candidates) {
    const pts = [a, ...corners, b]
    let hits = 0,
      length = 0
    for (let i = 1; i < pts.length; i++) {
      length += distance(pts[i - 1], pts[i])
      for (const box of boxes) if (crosses(pts[i - 1], pts[i], box)) hits++
    }
    if (hits < minHits || (hits === minHits && length < minLength)) {
      best = pts
      minHits = hits
      minLength = length
    }
  }
  return [start.point, ...best, end.point]
}

function simplify(points) {
  const result = []
  for (const p of points) {
    const last = result.at(-1),
      prev = result.at(-2)
    if (last && distance(p, last) < 1e-8) continue
    if (
      prev &&
      ((prev[0] === last[0] && last[0] === p[0]) || (prev[1] === last[1] && last[1] === p[1])) &&
      distance(prev, p) >= distance(prev, last) + distance(last, p) - 1e-8
    )
      result.pop()
    result.push(p)
  }
  return result
}

function endpoints(o, objects) {
  const points = o.points || []
  return [endpoint(o.start, points[0] || [0, 0], objects), endpoint(o.end, points.at(-1) || [0, 0], objects)]
}

// The tangent must leave the perimeter, with space for both arrow wings.
function faces(port, toward) {
  if (!port.normal || port.shape.shape === 'line') return true
  const [nx, ny] = port.normal
  const dx = toward[0] - port.point[0],
    dy = toward[1] - port.point[1]
  return dx * nx + dy * ny >= Math.sin(0.48) * Math.hypot(nx, ny) * Math.hypot(dx, dy)
}

// A straight connector cannot turn around a node. Use a facing point for
// this frame only, preserving the stored attachment for a return move.
function facingPoint(port, toward) {
  if (!port.shape || faces(port, toward)) return port.point
  const s = port.shape
  const ref = anchor(toward, [s], Infinity)
  return endpoint(ref, port.point, [s]).point
}

// Both legs meet at the handle with a tangent parallel to the facing sides.
function sideCurve(o, start, end) {
  const { axis, dir, point: a } = start
  if (axis == null || axis !== end.axis || dir !== end.dir) return
  const b = end.point,
    other = 1 - axis
  const [low, high] = a[other] < b[other] ? [start, end] : [end, start]
  const lo = low.box[other + 2],
    hi = high.box[other]
  if (lo >= hi) return
  const bend = o.bend ? o.bend.slice() : lerp(a, b, 0.5)
  const margin = Math.min(8, (hi - lo) / 4)
  bend[other] = clamp(bend[other], lo + margin, hi - margin)
  if (!o.bend)
    bend[axis] = dir * Math.max(dir * a[axis], dir * b[axis]) + dir * clamp(distance(a, b) * 0.3, 12, 96)

  function leg(port) {
    const edge = port.box[axis + (dir > 0 ? 2 : 0)]
    const control = port.point.slice()
    control[axis] = dir * Math.max(dir * bend[axis], dir * edge + 24)
    if (control[axis] === bend[axis]) return [port.point, control, bend]

    // Turn inward only inside the gap. Joining at the midpoint of the
    // controls keeps the two extra quadratics tangent as the turn shrinks.
    const turn = control.slice()
    const limit = port === low ? lo : hi
    const reach = Math.min(Math.abs(bend[axis] - control[axis]), Math.abs(bend[other] - limit))
    turn[other] = bend[other] + (port === low ? -reach : reach)
    const mid = lerp(turn, bend, 0.5)
    const out = turn.slice(),
      back = bend.slice()
    out[other] = back[other] = mid[other]
    return [port.point, control, turn, out, mid, back, bend]
  }
  return { bend, points: [...leg(start), ...leg(end).reverse().slice(1)] }
}

function curveControl(o, a, b) {
  const mid = lerp(a.point, b.point, 0.5)
  const bend = o.bend || [mid[0] + (b.point[1] - a.point[1]) * 0.14, mid[1] - (b.point[0] - a.point[0]) * 0.14]
  const control = lerp(mid, bend, 2)
  if (!faces(a, control) || !faces(b, control)) return null
  // A quadratic stays in the convex hull of its three defining points.
  if (!faces(a, b.point) || !faces(b, a.point)) return null
  return control
}

export function bendPoint(o, objects) {
  if (o.path === 'curve' || o.bend) {
    const { points: pts, bend } = arrowPath(o, objects)
    if (bend) return bend
    if (o.bend) {
      let best = pts[0]
      for (let i = 1; i < pts.length; i++) {
        const seg = line(pts[i - 1], pts[i])
        const p = seg.at(nearest(seg, o.bend))
        if (distance(p, o.bend) < distance(best, o.bend)) best = p
      }
      return best
    }
    let remaining = pts.reduce((sum, p, i) => (i ? sum + distance(pts[i - 1], p) : 0), 0) / 2
    for (let i = 1; i < pts.length; i++) {
      const length = distance(pts[i - 1], pts[i])
      if (length && remaining <= length) return lerp(pts[i - 1], pts[i], remaining / length)
      remaining -= length
    }
    return pts[0]
  }
  const [a, b] = endpoints(o, objects),
    mid = lerp(a.point, b.point, 0.5)
  const corners = simplify(elbows(a, b))
  return corners.length > 2 ? corners[Math.floor(corners.length / 2)] : mid
}

// Store unrounded vertices, never the samples used for rendering a rounded path.
function cleanElbow(points) {
  const result = []
  for (const p of points) {
    while (
      result.length >= 2 &&
      [0, 1].some((k) => result.at(-2)[k] === result.at(-1)[k] && result.at(-1)[k] === p[k])
    )
      result.pop()
    if (!result.length || distance(result.at(-1), p) > 1e-8) result.push(p)
  }
  return result
}
function manualElbow(o, start, end) {
  const stored = o.elbowPoints
  if (stored?.length >= 3) {
    const points = stored.map((p) => p.slice(0, 2))
    // Extend only the first and last runs when the attached shapes move.
    for (const [i, j, port] of [
      [0, 1, start],
      [points.length - 1, points.length - 2, end],
    ]) {
      const axis = points[i][0] === points[j][0] ? 0 : 1
      points[i] = port.point
      points[j][axis] = port.point[axis]
    }
    const path = cleanElbow(points)
    const valid = path.every((p, i) => {
      if (!i) return true
      const prev = path[i - 1]
      if (p[0] !== prev[0] && p[1] !== prev[1]) return false
      return ![start, end].some((port) => port.box && crosses(prev, p, port.box))
    })
    if (valid && path.length > 1 && faces(start, path[1]) && faces(end, path.at(-2))) return path
  }
  return simplify(elbows(start, end, o.bend))
}

export function elbowVertices(o, objects) {
  return manualElbow(o, ...endpoints(o, objects))
}

// The original run fixes the drag axis even if the pointer wanders sideways.
const axis = (a, b) => (Math.abs(a[0] - b[0]) >= Math.abs(a[1] - b[1]) ? 1 : 0)
export function editElbow(o, objects, handle, delta, zoom) {
  const [kind, index] = handle.split('-')
  const i = Number(index)
  const source = elbowVertices(o, objects)
  const last = source.length - 1
  const next = source.map((p) => p.slice())
  function shift(segment, k) {
    const mid = (source[segment][k] + source[segment + 1][k]) / 2
    let value = mid + delta[k]
    // Ease into alignment instead of jumping the last five screen pixels.
    if (last > 1) {
      const targets = [segment - 1, segment + 2, 0, last]
        .map((j) => source[j]?.[k])
        .filter((v) => v != null && v !== mid)
      const nearest = targets.sort((a, b) => Math.abs(a - value) - Math.abs(b - value))[0]
      if (nearest != null) {
        const gap = Math.abs(value - nearest) * zoom
        const t = clamp((gap - 3) / 9, 0, 1)
        value = nearest + (value - nearest) * t * t * (3 - 2 * t)
      }
    }
    next[segment][k] = next[segment + 1][k] = value
  }
  if (kind === 'joint') {
    for (const j of [i - 1, i]) shift(j, axis(source[j], source[j + 1]))
  } else {
    const k = axis(source[i], source[i + 1])
    if (last === 1 && Math.abs(delta[k]) * zoom < 1) return o
    shift(i, k)
  }
  const points = cleanElbow([source[0], ...next, source[last]])
  const candidate = { ...o, elbowPoints: points.length > 2 ? points : [] }
  if (points.length > 2 && (o.start || o.end)) {
    const routed = elbowVertices(candidate, objects)
    if (routed.length !== points.length || routed.some((p, i) => distance(p, points[i]) > 1e-6)) {
      // At attached ends, keep a short outward lead before turning toward the pointer.
      const port = endpoints(o, objects)
      const mid = kind === 'joint' ? source[i] : lerp(source[i], source[i + 1], 0.5)
      candidate.elbowPoints = simplify(elbows(...port, [mid[0] + delta[0], mid[1] + delta[1]]))
    }
  }
  return candidate
}

function arrowPath(o, objects) {
  const [start, end] = endpoints(o, objects),
    a = start.point,
    b = end.point
  if (o.path === 'straight' && (!faces(start, b) || !faces(end, a))) {
    let p = facingPoint(start, b),
      q = facingPoint(end, p)
    if (p === a) p = facingPoint(start, q)
    if (q === b) q = facingPoint(end, p)
    return { d: 'M ' + p + ' L ' + q, points: [p, q] }
  }
  const pts = [a],
    commands = ['M ' + a]
  function to(p) {
    commands.push('L ' + p)
    pts.push(p)
  }
  function quad(c, p) {
    const from = pts.at(-1)
    commands.push('Q ' + c + ' ' + p)
    // Bound hit-test chord error to a quarter of a board unit for normal-size curves.
    const deviation = distance(c, lerp(from, p, 0.5))
    const steps = clamp(Math.ceil(Math.sqrt(2 * deviation)), 4, 256)
    for (let i = 1; i <= steps; i++) {
      const t = i / steps
      pts.push(lerp(lerp(from, c, t), lerp(c, p, t), t))
    }
  }
  const curved = o.path === 'curve'
  const control = curved && curveControl(o, start, end)
  const side = curved && !control && sideCurve(o, start, end)
  if (side) {
    for (let i = 1; i < side.points.length; i += 2) quad(side.points[i], side.points[i + 1])
  } else if (control) {
    quad(control, b)
  } else if (o.path === 'elbow' || curved) {
    const corners = curved ? simplify(elbows(start, end, o.bend, true)) : manualElbow(o, start, end)
    for (let i = 1; i < corners.length - 1; i++) {
      const prev = corners[i - 1],
        p = corners[i],
        next = corners[i + 1]
      const d1 = distance(p, prev),
        d2 = distance(p, next)
      let r = clamp(curved ? Infinity : (o.radius ?? 8), 0, Math.min(d1, d2) / 2)
      // A rounded corner must not cut across the node it skirts.
      for (const box of [start.box, end.box]) {
        if (!box) continue
        const gap = Math.max(box[0] - p[0], p[0] - box[2], box[1] - p[1], p[1] - box[3])
        r = Math.min(r, Math.max(0, gap))
      }
      if (r) {
        // Stretch each side of a curve independently up to the next midpoint
        // if the entire control triangle is clear of both nodes.
        let u = lerp(p, prev, r / d1),
          v = lerp(p, next, r / d2)
        if (curved) {
          const from = lerp(p, prev, 0.5),
            to = lerp(p, next, 0.5)
          const blocked = [start.box, end.box].some(
            (box) =>
              box &&
              Math.max(from[0], to[0]) > box[0] &&
              Math.min(from[0], to[0]) < box[2] &&
              Math.max(from[1], to[1]) > box[1] &&
              Math.min(from[1], to[1]) < box[3],
          )
          if (!blocked) {
            u = from
            v = to
          }
        }
        if (o.bend && (curved || !o.elbowPoints)) {
          // Do not round away a handle placed on the adjacent straight run.
          const onRun = (q) => Math.abs(distance(p, o.bend) + distance(o.bend, q) - distance(p, q)) < 1e-7
          if (onRun(u)) u = o.bend
          if (onRun(v)) v = o.bend
        }
        if (distance(pts.at(-1), u) > 1e-8) to(u)
        quad(p, v)
      } else to(p)
    }
    to(b)
  } else {
    if (o.path === 'free') for (const [x, y] of o.points.slice(1, -1)) to([x, y])
    to(b)
  }
  return { d: commands.join(' '), points: pts, bend: control ? o.bend : side?.bend }
}

// Match points by distance along each path. Keep bends from both routes and
// bound work for long freehand paths. Only presentation uses the sampled line.
export function routeTween(from, to) {
  function measure(points) {
    const lengths = [0]
    for (let i = 1; i < points.length; i++) lengths.push(lengths[i - 1] + distance(points[i - 1], points[i]))
    const total = lengths.at(-1)
    return lengths.map((n) => (total ? n / total : 0))
  }
  const a = measure(from),
    b = measure(to)
  const times =
    a.length + b.length > 256
      ? Array.from({ length: 257 }, (_, i) => i / 256)
      : [...new Set([...a, ...b])].sort((x, y) => x - y)
  function sample(points, lengths) {
    let i = 1
    return times.map((t) => {
      while (i < lengths.length && lengths[i] < t) i++
      if (i === lengths.length) return points.at(-1)
      return lerp(points[i - 1], points[i], (t - lengths[i - 1]) / (lengths[i] - lengths[i - 1] || 1))
    })
  }
  const start = sample(from, a),
    end = sample(to, b)
  return (t) => start.map((p, i) => lerp(p, end[i], t))
}

export function route(o, objects) {
  return arrowPath(o, objects).points
}

export function arrowHeads(o, objects, pts = route(o, objects)) {
  const total = pts.reduce((sum, p, i) => sum + (i ? distance(pts[i - 1], p) : 0), 0)
  if (!total) return []
  const size = Math.min(total * 0.4, Math.max(7, (o.width ?? 2) * 4))
  const heads = []
  const control = o.path === 'curve' && curveControl(o, ...endpoints(o, objects))
  for (const [kind, index, step] of [
    [o.headStart, 0, 1],
    [o.headEnd, pts.length - 1, -1],
  ]) {
    if (!kind || kind === 'none') continue
    const tip = pts[index]
    if (kind === 'dot') {
      heads.push({ kind, center: tip, radius: size * 0.32 })
      continue
    }
    let i = index + step
    while (i >= 0 && i < pts.length && distance(pts[i], tip) < 1e-8) i += step
    if (i < 0 || i >= pts.length) continue
    const from = control && distance(control, tip) > 1e-8 ? control : pts[i]
    const angle = Math.atan2(from[1] - tip[1], from[0] - tip[0])
    const wing = (offset) => [tip[0] + size * Math.cos(angle + offset), tip[1] + size * Math.sin(angle + offset)]
    heads.push({ kind, points: [wing(-0.48), tip, wing(0.48)] })
  }
  return heads
}

export function strokePattern(dash, width) {
  if (dash === 'dash') return [width * 4, width * 3].join(' ')
  if (dash === 'dot') return [0.01, width * 2.4].join(' ')
  return 'none'
}

export function geometry(o, objects) {
  const width = o.width ?? 2,
    stroke = color(o.color, '#26363c')
  const style = { stroke, 'stroke-width': width, 'stroke-linecap': 'round', 'stroke-linejoin': 'round' }
  if (o.dash === 'dash' || o.dash === 'dot') style['stroke-dasharray'] = strokePattern(o.dash, width)
  if (o.type === 'arrow') {
    const g = svg('g'),
      path = arrowPath(o, objects)
    g.append(svg('path', { ...style, d: path.d, fill: 'none' }))
    let first = o.headStart && o.headStart !== 'none'
    for (const head of arrowHeads(o, objects, path.points)) {
      if (head.kind === 'dot') {
        g.append(svg('circle', { cx: head.center[0], cy: head.center[1], r: head.radius, fill: stroke }))
      } else {
        const filled = head.kind === 'filled'
        g.append(
          svg(filled ? 'polygon' : 'polyline', {
            points: head.points.join(' '),
            stroke,
            'stroke-width': width,
            'stroke-linecap': 'round',
            'stroke-linejoin': 'round',
            fill: filled ? stroke : 'none',
          }),
        )
      }
      g.lastElementChild.dataset.tip = first ? 'headStart' : 'headEnd'
      first = false
    }
    return g
  }
  style.fill = o.filled && o.shape !== 'line' ? color(o.fill, stroke) : 'none'
  style['fill-opacity'] = o.fillOpacity ?? 1
  const { x, y, w, h } = o
  if (o.shape === 'rect' || o.shape === 'round') {
    return svg('rect', { ...style, x, y, width: w, height: h, rx: o.shape === 'round' ? roundRadius(o) : 0 })
  }
  if (o.shape === 'ellipse')
    return svg('ellipse', { ...style, cx: x + w / 2, cy: y + h / 2, rx: w / 2, ry: h / 2 })
  return svg(o.shape === 'line' ? 'polyline' : 'polygon', { ...style, points: vertices(o).join(' ') })
}
