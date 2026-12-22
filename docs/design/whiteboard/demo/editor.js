import { animateStyle } from './geometry-motion.js'
import { showDegrees } from './rotation.js'
import { history, world, client, svg, visual, paper, visible, zoomAt } from './drawing.js'
import {
  rotate,
  boxCorners,
  selectionFrame,
  bounds,
  hit,
  lasso,
  transform,
  erase,
  canErase,
  selectionIds,
  groupCommand,
} from './selection.js'
import {
  anchor,
  anchorPoint,
  anchorTarget,
  needsAnchorFrame,
  route,
  bendPoint,
  elbowVertices,
  editElbow,
  routeTween,
} from './geometry.js'
import { inkOutline, recognize } from './brush.js'

const arc = 'M21 12a9 9 0 1 0-3 8M14 9l7 4 3-8'
const rotateCursor =
  'url("data:image/svg+xml,' +
  encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" width="26" height="26" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="${arc}" stroke="white" stroke-width="5"/><path d="${arc}" stroke="black" stroke-width="2"/></svg>`,
  ) +
  '") 13 13, crosshair'
function handleCursor(k, angle) {
  if (['rotate', 'start', 'end'].includes(k)) return rotateCursor
  const corner = k.startsWith('corner')
  if (!corner && k !== 'right' && k !== 'left') return 'grab'
  const axis = angle + (corner ? (Number(k.at(-1)) % 2 ? -45 : 45) : 0)
  return ['ew-resize', 'nwse-resize', 'ns-resize', 'nesw-resize'][((Math.round(axis / 45) % 4) + 4) % 4]
}

export const uid = () => crypto.randomUUID()
export const defaults = () => ({
  pen: { color: '#d52e36', width: 2.4 },
  pencil: { color: '#41413e', width: 2, stability: 0.4 },
  highlight: { color: '#fff100', width: 17, opacity: 0.38, stability: 0.38, straight: false },
  tape: { color: '#fa5967', width: 26, straight: true },
  shape: {
    shape: 'rect',
    color: '#222523',
    fill: '#222523',
    width: 1.7,
    filled: true,
    fillOpacity: 0.1,
    radius: 9,
    dash: 'solid',
  },
  arrow: {
    path: 'straight',
    color: '#222523',
    width: 1.7,
    headStart: 'none',
    headEnd: 'open',
    radius: 12,
    dash: 'solid',
  },
  text: {
    textColor: '#272923',
    fill: 'none',
    size: 20,
    borderWidth: 0,
    borderColor: '#222523',
    borderDash: 'solid',
  },
  note: { fill: '#ffea83', size: 18, textColor: '#272923' },
  eraser: { size: 8, partial: true, sizes: [8, 15, 34], slot: 0 },
  select: { free: false },
  pan: { clickSelect: true },
  laser: { color: '#ff313c', line: true, fixed: false, onPress: true, duration: 1.5 },
  focus: { radius: 130, dim: 0.58, laser: true },
})
const box = (p, q) => ({
  x: Math.min(p[0], q[0]),
  y: Math.min(p[1], q[1]),
  w: Math.abs(p[0] - q[0]),
  h: Math.abs(p[1] - q[1]),
})
export const outline = (b) => [
  [b.x, b.y],
  [b.x + b.w, b.y],
  [b.x + b.w, b.y + b.h],
  [b.x, b.y + b.h],
]
export function inside(p, poly) {
  let result = false
  for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
    const [x, y] = poly[i],
      [u, v] = poly[j]
    if (y > p[1] !== v > p[1] && p[0] < ((u - x) * (p[1] - y)) / (v - y) + x) result = !result
  }
  return result
}
const ink = ['pen', 'pencil', 'highlight', 'tape']
const distance = (p, q) => Math.hypot(p[0] - q[0], p[1] - q[1])
export function extent(points) {
  let x = Infinity,
    y = Infinity,
    r = -Infinity,
    b = -Infinity
  for (const [i, j] of points) {
    x = Math.min(x, i)
    y = Math.min(y, j)
    r = Math.max(r, i)
    b = Math.max(b, j)
  }
  return { x, y, w: r - x, h: b - y }
}
export class Editor {
  constructor(root, hooks) {
    this.root = root
    this.hooks = hooks
    this.styles = defaults()
    this.prefs = {
      hold: true,
      fill: true,
    }
    this.background = svg('g')
    this.layer = svg('g', { class: 'wb-objects' })
    this.transient = svg('g')
    this.laserLayer = svg('g', {
      'data-laser': 'fixed',
      fill: 'none',
      'stroke-linecap': 'round',
      'stroke-linejoin': 'round',
      'pointer-events': 'none',
    })
    this.handles = svg('g')
    this.eraserRing = svg('circle', { class: 'eraser-ring', 'pointer-events': 'none', display: 'none' })
    const anchorHint = (end) =>
      svg(
        'g',
        { class: 'anchor-hint', 'data-end': end, opacity: 0, 'pointer-events': 'none' },
        svg('polygon', {
          fill: 'none',
          stroke: '#0b9388',
          'stroke-width': 1.5,
          'stroke-dasharray': '3 4',
          'stroke-linecap': 'round',
        }),
        svg('circle', { r: 10, fill: '#14b8a6', opacity: 0.2 }),
        svg('circle', { r: 4, fill: '#07847b', stroke: '#fff', 'stroke-width': 1.5 }),
      )
    this.anchorHints = { start: anchorHint('start'), end: anchorHint('end') }
    root.replaceChildren(
      this.background,
      this.layer,
      this.transient,
      this.handles,
      this.anchorHints.start,
      this.anchorHints.end,
      this.eraserRing,
    )
    this.reset()
  }
  reset(doc) {
    this.cancel()
    this.name = doc?.name || 'Sin título'
    this.log = history({
      objects: doc?.objects || [],
      paper: doc?.paper || this.defaultPaper || { color: '#f9f8ed', pattern: 'dots' },
    })
    this.v = doc?.viewport || { x: 0, y: 0, zoom: 1 }
    this.clearLaser()
    this.transient.replaceChildren(this.laserLayer)
    this.groupAngle = 0
    this.ids = []
    this.hidden = false
    this.tool = 'pen'
  }
  get objects() {
    return this.log.state.objects
  }
  get selected() {
    return this.objects.filter((o) => this.ids.includes(o.id))
  }
  get selectionFrame() {
    return selectionFrame(this.selected, this.objects, this.groupAngle)
  }
  get doc() {
    return { ...this.log.state, viewport: this.v, name: this.name }
  }
  get frameRect() {
    return this.frame || { x: 0, y: 0, w: this.root.clientWidth, h: this.root.clientHeight }
  }
  get viewport() {
    const { zoom, x, y } = this.v,
      b = this.frameRect
    return { x: (b.x - x) / zoom, y: (b.y - y) / zoom, w: b.w / zoom, h: b.h / zoom }
  }
  get center() {
    const b = this.frameRect
    return [b.x + b.w / 2, b.y + b.h / 2]
  }
  select(items = []) {
    this.groupAngle = 0
    this.ids = selectionIds(items, this.objects)
  }
  group(command) {
    const items = this.selected
    if (!command || groupCommand(items) !== command) return
    const groupId = command === 'group' ? uid() : null
    const members = new Set(items)
    this.commit(
      this.objects.map((o) => {
        if (!members.has(o)) return o
        const copy = { ...o }
        if (groupId) copy.groupId = groupId
        else delete copy.groupId
        return copy
      }),
    )
  }
  use(tool) {
    this.cancel()
    this.select()
    this.hidden = false
    this.tool = tool
    this.paint()
  }
  zoom(level, p = this.center) {
    this.v = zoomAt(this.v, p, level)
    this.paint()
  }
  fit(b = bounds(this.objects)) {
    if (!b) {
      this.v = { x: 0, y: 0, zoom: 1 }
      this.paint()
      return
    }
    const [cx, cy] = this.center,
      z = Math.max(
        0.00001,
        Math.min(4, (this.frameRect.w - 90) / Math.max(b.w, 1), (this.frameRect.h - 180) / Math.max(b.h, 1)),
      )
    this.v = { x: cx - z * (b.x + b.w / 2), y: cy - z * (b.y + b.h / 2), zoom: z }
    this.paint()
  }
  push(objects, p = this.log.state.paper) {
    this.log.push({ objects, paper: p })
  }
  commit(objects, p) {
    this.push(objects, p)
    this.paint()
  }
  patch(patch, force = false) {
    const old = this.ids.length === 1 && this.selected[0]
    const style =
      old &&
      ['headStart', 'headEnd', 'shape', 'filled', 'fill'].some((k) => k in patch && old[k] !== patch[k]) &&
      ['shape', 'arrow'].includes(old.type)
    const view = () => [...this.layer.children].find((n) => n.dataset.object === old.id)
    const before = style && view()
    const from =
      patch.path &&
      old &&
      old.path !== patch.path &&
      !old.locked &&
      (this.displayRoute || route(old, this.objects))
    this.commit(
      this.objects.map((o) => (this.ids.includes(o.id) && (!o.locked || force) ? { ...o, ...patch } : o)),
    )
    if (from) this.animateRoute(from)
    else if (before) animateStyle(before, view(), old, this.selected[0])
  }
  remove(ids = this.ids) {
    const keep = this.objects.filter((o) => !ids.includes(o.id) || o.locked)
    const left = new Set(keep.map((o) => o.id))
    const clean = keep.map((o) => {
      let next = o
      for (const k of ['start', 'end'])
        if (o[k] && !left.has(o[k].id)) next = { ...next, [k]: null, points: route(o, this.objects) }
      return next
    })
    this.select()
    this.commit(clean)
  }
  insert(items) {
    this.tool = 'select'
    this.hidden = false
    this.select(items)
    this.commit([...this.objects, ...items])
  }
  paste(items, offset, location) {
    if (!items.length) return
    const b = bounds(items),
      [cx, cy] =
        location ??
        (!offset && this.hooks.insertionCenter ? this.hooks.insertionCenter(b.w, b.h) : world(this.center, this.v))
    const ids = new Map(items.map((o) => [o.id, uid()]))
    const groups = new Map()
    const copies = items.map((o) => {
      const copy = { ...o, id: ids.get(o.id), locked: false }
      if (o.groupId) {
        if (!groups.has(o.groupId)) groups.set(o.groupId, uid())
        copy.groupId = groups.get(o.groupId)
      }
      if (o.link) copy.link = ids.get(o.link) || ''
      for (const k of ['start', 'end'])
        if (o[k]) copy[k] = ids.has(o[k].id) ? { ...o[k], id: ids.get(o[k].id) } : null
      return copy
    })
    this.insert(
      transform(copies, b, {
        ...b,
        x: offset ? b.x + offset : cx - b.w / 2,
        y: offset ? b.y + offset : cy - b.h / 2,
      }),
    )
  }
  clearLaser(fade = false) {
    if (fade && this.laserLayer.childElementCount && !matchMedia('(prefers-reduced-motion: reduce)').matches) {
      const old = this.laserLayer.cloneNode(false)
      old.removeAttribute('data-laser')
      old.setAttribute('data-laser-fade', '')
      old.append(...this.laserLayer.childNodes)
      this.laserLayer.before(old)
      const motion = old.animate([{ opacity: 1 }, { opacity: 0 }], {
        duration: 240,
        easing: 'ease-out',
        fill: 'forwards',
      })
      motion.onfinish = motion.oncancel = () => old.remove()
    }
    this.laserMarks = []
    this.laserEraser = false
    this.laserLayer.replaceChildren()
  }
  traceLaser(point, previous) {
    const p = world(point, this.v)
    const draw = (mark) =>
      svg('polyline', { points: mark.points.join(' '), stroke: mark.color, 'stroke-width': mark.width })
    if (this.laserEraser) {
      const from = previous ? world(previous, this.v) : p
      this.laserMarks = erase(this.laserMarks, [from, p], 10 / this.v.zoom, true)
      this.laserLayer.replaceChildren(...this.laserMarks.map(draw))
    } else if (!previous || !this.laserMarks.length) {
      const mark = { type: 'pen', points: [p, p], color: this.styles.laser.color, width: 4 / this.v.zoom }
      this.laserMarks.push(mark)
      this.laserLayer.append(draw(mark))
    } else {
      this.laserMarks.at(-1).points.push(p)
      const node = this.laserLayer.lastElementChild
      const next = this.root.createSVGPoint()
      next.x = p[0]
      next.y = p[1]
      node.points.appendItem(next)
    }
  }
  updateEraser(pt = this.pointer) {
    this.pointer = pt
    const ring = this.eraserRing
    if (!pt || this.hidden || this.tool !== 'eraser' || this.drag?.tool === 'pan') {
      ring.setAttribute('display', 'none')
      return
    }
    ring.removeAttribute('display')
    ring.setAttribute('cx', pt[0])
    ring.setAttribute('cy', pt[1])
    ring.setAttribute('r', this.styles.eraser.size / 2)
    ring.classList.toggle('rubbing', this.drag?.tool === 'eraser')
  }
  // Redraw the fitted object and its connectors without rebuilding unrelated media or ink.
  previewFit(item) {
    const scene = this.objects.map((o) => (o.id === item.id ? item : o))
    const affected = new Map(
      scene.filter((o) => o === item || o.start?.id === item.id || o.end?.id === item.id).map((o) => [o.id, o]),
    )
    for (const node of [...this.layer.children]) {
      const o = affected.get(node.dataset.object)
      if (o) node.replaceWith(this.render(o, scene))
    }
    this.handles.replaceChildren()
    this.drawSelection(scene)
  }
  animateRoute(from) {
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return
    const item = this.selected[0]
    const to = route(item, this.objects)
    if (from.length === to.length && from.every((p, i) => distance(p, to[i]) < 1e-6)) return
    const tween = routeTween(from, to)
    for (const grip of this.handles.querySelectorAll(
      '[data-handle]:not([data-handle="start"],[data-handle="end"])',
    )) {
      grip.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 125, delay: 145, fill: 'backwards' })
    }
    let node = [...this.layer.children].find((n) => n.dataset.object === item.id)
    const start = performance.now()
    const step = (now) => {
      if (!node?.isConnected) return
      const t = Math.min(1, Math.max(0, (now - start) / 250))
      this.displayRoute = t === 1 ? null : tween(t * t * (3 - 2 * t))
      const frame = this.displayRoute
        ? { ...item, start: null, end: null, path: 'free', points: this.displayRoute }
        : item
      const next = this.render(frame)
      next.classList.add('eraser-protected')
      node.replaceWith(next)
      node = next
      if (t < 1) requestAnimationFrame(step)
    }
    step(start)
  }
  paint(scene = this.objects, preview = false) {
    this.displayRoute = null
    this.cancelFit?.()
    this.cancelFit = null
    this.updateEraser()
    if (!this.drag || this.hidden) this.clearAnchors()
    if (this.tool !== 'laser' && (this.laserMarks.length || this.laserEraser)) this.clearLaser(true)
    const { x, y, zoom } = this.v,
      view = this.viewport
    if (!preview && !this.hooks.transparent) paper(this.background, this.log.state.paper, this.v)
    const matrix = `translate(${x} ${y}) scale(${zoom})`
    for (const el of [this.layer, this.transient]) {
      el.setAttribute('transform', matrix)
      el.style.display = this.hidden ? 'none' : ''
    }
    this.handles.replaceChildren()
    this.layer.classList.toggle('erasing', this.tool === 'eraser')
    const fragment = document.createDocumentFragment()
    for (const o of scene) {
      if (!visible(o, scene, view)) continue
      const node = this.render(o, scene, o.id === this.editing)
      if (!canErase(o)) node.classList.add('eraser-protected')
      fragment.append(node)
    }
    this.layer.replaceChildren(fragment)
    if (!this.hidden && !this.editing) this.drawSelection(scene)
    if (!preview) this.hooks.changed()
  }
  drawSelection(scene) {
    const items = scene.filter((o) => this.ids.includes(o.id))
    if (!items.length) return
    const b = selectionFrame(items, scene, this.drag?.groupAngle ?? this.groupAngle),
      o = items[0],
      nodes = this.handles
    const corners = outline(b).map((p) => client(p, this.v))
    const [[x, y], [x2], [, y2]] = corners
    const center = [(x + x2) / 2, (y + y2) / 2]
    const orient = (p) => rotate(p, center, b.angle)
    function handle(p, k, round = false) {
      const [a, cy] = orient(p)
      nodes.append(
        svg('circle', {
          cx: a,
          cy,
          r: round ? 6 : k.startsWith('run-') ? 3.5 : 5,
          fill: k.startsWith('joint-') ? '#a4f0df' : '#fff',
          stroke: '#147c77',
          'stroke-width': 2,
          'data-handle': k,
          cursor: handleCursor(k, b.angle),
        }),
      )
    }
    if (items.length === 1 && o.type === 'arrow') {
      if (o.locked) return
      const pts = route(o, scene)
      handle(client(pts[0], this.v), 'start')
      handle(client(pts.at(-1), this.v), 'end')
      if (o.path === 'curve') handle(client(bendPoint(o, scene), this.v), 'bend', true)
      if (o.path === 'elbow') {
        if (this.drag?.handle?.match(/^(run|joint)-/) && this.drag.q) {
          const point = this.drag.q.slice()
          if (this.drag.handle.startsWith('run-')) {
            const index = Number(this.drag.handle.slice(4))
            const original = elbowVertices(this.selected[0], this.objects)
            const k = original[index][0] === original[index + 1][0] ? 0 : 1
            point[1 - k] = this.drag.p[1 - k]
          }
          handle(client(point, this.v), this.drag.handle, true)
          return
        }
        const vertices = elbowVertices(o, scene)
        for (let i = 1; i < vertices.length; i++) {
          const a = vertices[i - 1],
            p = vertices[i]
          if (vertices.length === 2 || distance(a, p) * this.v.zoom >= 48) {
            handle(client([(a[0] + p[0]) / 2, (a[1] + p[1]) / 2], this.v), 'run-' + (i - 1), vertices.length === 2)
          }
          if (i < vertices.length - 1) {
            const next = vertices[i + 1]
            const r = Math.min(o.radius ?? 8, distance(a, p) / 2, distance(p, next) / 2)
            const offset = (k) => p[k] + ((Math.sign(a[k] - p[k]) + Math.sign(next[k] - p[k])) * r) / 4
            handle(client([offset(0), offset(1)], this.v), 'joint-' + i, true)
          }
        }
      }
      return
    }
    const poly = corners.map(orient)
    nodes.append(
      svg('polygon', {
        points: poly.join(' '),
        fill: '#187bdd08',
        stroke: '#2277e3',
        'stroke-width': 1.4,
        'stroke-dasharray': '3 4',
        cursor: 'move',
      }),
    )
    if (items.every((o) => o.locked)) return
    corners.forEach((p, i) => handle(p, 'corner' + i))
    if (items.length === 1 && ['text', 'note'].includes(o.type)) {
      handle([x, (y + y2) / 2], 'left')
      handle([x2, (y + y2) / 2], 'right')
    }
    const [x1, y1] = orient([center[0], y]),
      end = orient([center[0], y - 23])
    nodes.append(svg('line', { x1, x2: end[0], y1, y2: end[1], stroke: '#157972' }))
    handle([(x + x2) / 2, y - 23], 'rotate', true)
  }
  cancel() {
    clearTimeout(this.timer)
    this.drag?.badge?.remove()
    this.clearAnchors()
    this.drag = null
    this.preview = null
  }
  undo(redo = false) {
    this.cancel()
    this.select()
    this.log[redo ? 'redo' : 'undo']()
    this.paint()
  }
  overSelection(p, target) {
    if (!this.ids.length) return false
    if (target && this.ids.includes(target.id)) return true
    const items = this.selected
    if (items.length === 1 && items[0].type === 'arrow') return false
    const frame = this.selectionFrame
    return frame && inside(p, boxCorners(frame))
  }
  editTarget(p, target) {
    if (this.tool === 'note' && target?.type === 'note') return target
    if (this.tool !== 'text') return null
    if (this.ids.length === 1 && this.selected[0]?.type === 'text' && this.overSelection(p, target))
      return this.selected[0]
    return target?.type === 'text' || target?.type === 'shape' ? target : null
  }
  down(pt, handle, pan = false, additive = false, doubleTap = null) {
    const p = world(pt, this.v)
    if (this.hidden && !pan && this.tool !== 'pan') return
    const target = pan || this.hidden ? null : hit(this.objects, p, 5 / this.v.zoom)
    const hand = !pan && this.tool === 'pan' && this.styles.pan.clickSelect && !this.hidden
    const selectedDrawing =
      (this.tool === 'shape' || this.tool === 'arrow') &&
      (handle || (target?.type === this.tool && this.ids.includes(target.id)))
    const editable = doubleTap || this.editTarget(p, target)
    const interact =
      selectedDrawing ||
      editable ||
      (['text', 'note'].includes(this.tool) && handle) ||
      (hand && (handle || this.overSelection(p, target)))
    const tool = pan ? 'pan' : interact ? 'select' : this.tool
    const d = (this.drag = { tool, origin: pt, p, points: [], v: this.v, handle, id: uid() })
    if (tool === 'pan') {
      d.selectOnTap = hand
      d.clickTarget = target
      return
    }
    if (
      target?.type === 'tape' &&
      !handle &&
      !target.locked &&
      tool !== 'eraser' &&
      tool !== 'select' &&
      tool !== 'laser' &&
      tool !== 'focus'
    )
      d.tape = target
    if (tool === 'select') {
      const b = this.selectionFrame
      const singleLine = this.ids.length === 1 && this.selected[0]?.type === 'arrow'
      const inGroup = b && !singleLine && inside(p, boxCorners(b))
      if (handle) {
        d.b = b
        d.tool = 'modify'
      } else if (additive && target) {
        this.groupAngle = 0
        const members = new Set(selectionIds([target], this.objects))
        this.ids = this.ids.includes(target.id)
          ? this.ids.filter((id) => !members.has(id))
          : [...this.ids, ...members]
        this.cancel()
        this.paint()
        return
      } else if (inGroup || target) {
        if (!inGroup && !this.ids.includes(target.id)) this.select([target])
        if (selectedDrawing) d.clickTarget = target
        if (editable) {
          d.clickTarget = editable
          d.editOnTap = true
        }
        d.tool = 'move'
        d.b = bounds(this.selected, this.objects)
        if (target?.type === 'tape' && !target.locked) d.tape = target
      } else this.select()
      this.paint()
    }
    if (tool === 'shape' || tool === 'arrow') {
      d.clickTarget = target?.type === tool ? target : null
      if (tool === 'arrow') {
        d.start = this.arrowAnchor(p)
        this.markAnchor('start', d.start)
        // Preserve the original sample for freehand arrows while waiting for a drag.
        d.points.push(p)
      }
      return
    }
    this.move(pt)
  }
  move(pt, shift = false, pressure = 0, time = performance.now()) {
    const d = this.drag
    if (!d) return
    let q = world(pt, d.v),
      { tool, p, b, handle } = d
    const dx = q[0] - p[0],
      dy = q[1] - p[1],
      z = d.v.zoom
    if (tool === 'pan') {
      if (d.selectOnTap && distance(d.origin, pt) < 4) return
      d.selectOnTap = false
      this.v = { ...d.v, x: d.v.x + pt[0] - d.origin[0], y: d.v.y + pt[1] - d.origin[1] }
      this.paint()
      return
    }
    if ((tool === 'shape' || tool === 'arrow') && !d.item) {
      if (distance(d.origin, pt) < 4) return
      if (this.ids.length) {
        this.select()
        this.paint()
      }
    }
    if (shift && tool === 'shape') {
      const side = Math.max(Math.abs(dx), Math.abs(dy))
      q = [p[0] + Math.sign(dx || 1) * side, p[1] + Math.sign(dy || 1) * side]
    }
    if (shift && tool === 'arrow') {
      const a = (Math.round((Math.atan2(dy, dx) * 4) / Math.PI) * Math.PI) / 4
      q = [p[0] + Math.cos(a) * distance(p, q), p[1] + Math.sin(a) * distance(p, q)]
    }
    if (!d.points.length || distance(d.points.at(-1), q) * z > 0.35) d.points.push([...q, pressure, time])
    d.q = q
    const points = d.points
    if (tool === 'move' || tool === 'modify') {
      if (distance(q, p) * z < (d.clickTarget ? 4 : 1) && !d.scene) return
      let changed
      if (!b) return
      if (this.selected.every((o) => o.locked)) return
      if (tool === 'move') changed = transform(this.selected, b, { ...b, x: b.x + dx, y: b.y + dy })
      else if (handle === 'rotate') {
        const center = [b.x + b.w / 2, b.y + b.h / 2],
          angle = (v) => Math.atan2(v[1] - center[1], v[0] - center[0])
        const a = ((angle(q) - angle(p)) * 180) / Math.PI
        const degrees = shift ? Math.round(a / 15) * 15 : a
        changed = transform(this.selected, b, b, degrees)
        if (changed.length > 1 && !changed.some((o) => o.locked)) d.groupAngle = b.angle + degrees
        showDegrees(d, b.angle + degrees, pt)
      } else if (handle.startsWith('corner') || handle === 'left' || handle === 'right') {
        const center = [b.x + b.w / 2, b.y + b.h / 2]
        const local = rotate(q, center, -b.angle)
        let to
        if (handle.startsWith('corner')) {
          to = box(outline(b)[(+handle.at(-1) + 2) % 4], local)
          if (to.w * z < 4 || to.h * z < 4) return
        } else {
          const delta = local[0] - rotate(p, center, -b.angle)[0]
          const w = Math.max(30, b.w + (handle === 'left' ? -delta : delta))
          to = { ...b, w, x: handle === 'left' ? b.x + b.w - w : b.x }
        }
        // Scale along the frame axes, then rotate back around the original center.
        const aligned = b.angle ? transform(this.selected, b, b, -b.angle) : this.selected
        changed = transform(aligned, b, to)
        if (b.angle) changed = transform(changed, b, b, b.angle)
      } else {
        const o = this.selected[0]
        if (handle.startsWith('joint-') || handle.startsWith('run-')) {
          const result = editElbow(o, this.objects, handle, [dx, dy], z)
          changed = [result]
        } else if (handle === 'bend') changed = [{ ...o, bend: q }]
        else {
          const pts = o.points.slice()
          pts[handle === 'start' ? 0 : pts.length - 1] = q
          changed = [{ ...o, points: pts, [handle]: this.arrowAnchor(q) }]
          const path = route(changed[0], this.objects)
          this.showAnchorHint(changed[0], handle, path)
          const [x, y] = path[0],
            [u, v] = path.at(-1)
          showDegrees(d, (Math.atan2(v - y, u - x) * 180) / Math.PI, pt)
        }
      }
      const byId = new Map(changed.map((o) => [o.id, o]))
      d.scene = this.objects.map((o) => byId.get(o.id) || o)
      this.paint(d.scene, true)
      return
    }
    const style = this.styles[tool]
    if (tool === 'eraser') {
      const radius = style.size / 2 / z
      d.scene = erase(d.scene || this.objects, points.slice(-2), radius, style.partial)
      this.paint(d.scene, true)
      this.updateEraser(pt)
      return
    }
    if (tool === 'select') {
      d.poly = style.free ? points.map((v) => v.slice(0, 2)) : outline(box(p, q))
      this.handles.replaceChildren(
        svg('polygon', {
          points: d.poly.map((v) => client(v, this.v)).join(' '),
          fill: '#1e78dc0b',
          stroke: '#2277e3',
          'stroke-dasharray': '3 4',
        }),
      )
      return
    }
    let o = { type: tool, id: d.id, ...style }
    if (ink.includes(tool)) {
      o.points = points
      if (this.prefs.hold && ['pen', 'pencil'].includes(tool)) {
        if (!d.rest || distance(q, d.rest) * z > 4) {
          clearTimeout(this.timer)
          d.rest = q
          d.converted = null
          this.timer = setTimeout(() => {
            const shape = recognize(points)
            if (!shape || d !== this.drag) return
            d.converted = this.freeShape(o, shape)
            this.showPreview(d.converted)
          }, 350)
        }
      }
    } else if (tool === 'shape') Object.assign(o, this.snapBox(box(p, q)), { angle: 0 })
    else if (tool === 'arrow')
      Object.assign(o, {
        points: style.path === 'free' ? points : [p, q],
        start: d.start,
        end: this.arrowAnchor(q),
      })
    else if (['text', 'note'].includes(tool)) {
      Object.assign(o, box(p, q), { angle: 0, text: '' })
      if (o.w * z < 15) {
        o.x = p[0]
        o.w = tool === 'note' ? 196 : 235
      }
      if (o.h * z < 15) {
        o.y = p[1]
        o.h = tool === 'note' ? 196 : 46
      }
    } else return
    d.item = o
    this.showPreview(d.converted || o)
    if (tool === 'arrow') {
      if (d.start && distance(p, q) * z < 3) this.markAnchor('end', null)
      else this.showAnchorHint(o, 'end')
    }
  }
  render(o, scene = this.objects, editing = false) {
    return visual(o, scene, editing, this.hooks.transparent ? null : this.log.state.paper.color)
  }
  showPreview(o) {
    // Retain the SVG paint server while extending a pencil path.
    if (o.type === 'pencil' && this.preview?.isConnected && this.preview.querySelector('pattern')) {
      const path = this.preview.querySelector('g > path')
      if (path) {
        path.setAttribute('d', inkOutline(o.points, o.width, o))
        return
      }
    }
    this.preview?.remove()
    this.preview = this.render(o)
    this.layer.append(this.preview)
  }
  hoverArrow(pt) {
    if (this.drag) return
    const ref =
      pt && this.tool === 'arrow' && !this.hidden && !this.editing ? this.arrowAnchor(world(pt, this.v)) : null
    this.markAnchor('start', ref)
  }
  showAnchorHint(arrow, end, path) {
    if (!arrow[end]) return this.markAnchor(end, null)
    // The routed tip can differ from the nearest edge when the connector changes direction.
    const points = path ?? route(arrow, this.objects)
    this.markAnchor(end, arrow[end], end === 'start' ? points[0] : points.at(-1))
  }
  clearAnchors() {
    this.markAnchor('start', null)
    this.markAnchor('end', null)
  }
  markAnchor(end, ref, routedPoint) {
    const hint = this.anchorHints[end]
    const target = ref && anchorTarget(ref, this.objects)
    const point = target && (routedPoint ?? anchorPoint(ref, target))
    const opacity = point ? '1' : '0'
    if (hint.getAttribute('opacity') !== opacity) hint.setAttribute('opacity', opacity)
    if (!point) return
    const [x, y] = client(point, this.v)
    hint.setAttribute('transform', `translate(${x} ${y})`)
    // Keep the frame and dot in one fading layer, separate from selection and export.
    const frame = hint.firstElementChild
    if (needsAnchorFrame(target)) {
      const corners = boxCorners(target).map((corner) => {
        const [cx, cy] = client(corner, this.v)
        return [cx - x, cy - y]
      })
      frame.setAttribute('points', corners.join(' '))
    } else frame.removeAttribute('points')
  }
  arrowAnchor(point) {
    return anchor(point, this.objects, 12 / this.v.zoom)
  }
  snapBox(b) {
    // Measure each edge from the original drag, before moving either side.
    for (const [axis, len] of [
      ['x', 'w'],
      ['y', 'h'],
    ]) {
      const nearest = (value) => {
        let best = value,
          limit = 5 / this.v.zoom
        for (const o of this.objects) {
          if (o.type !== 'shape') continue
          for (const edge of [o[axis], o[axis] + o[len]]) {
            const delta = Math.abs(value - edge)
            if (delta < limit) {
              best = edge
              limit = delta
            }
          }
        }
        return best
      }
      const start = nearest(b[axis])
      const end = nearest(b[axis] + b[len])
      if (end > start) {
        b[axis] = start
        b[len] = end - start
      }
    }
    return b
  }
  freeShape(o, shape) {
    const b = extent(o.points)
    if (shape === 'rect' && Math.min(b.w, b.h) >= 0.75 * Math.max(b.w, b.h)) {
      const side = (b.w + b.h) / 2
      b.x += (b.w - side) / 2
      b.y += (b.h - side) / 2
      b.w = b.h = side
    }
    return {
      ...this.styles.shape,
      ...this.snapBox(b),
      angle: 0,
      type: 'shape',
      id: o.id,
      shape,
      color: o.color,
      ...(o.colorPaper ? { colorPaper: o.colorPaper } : {}),
      fill: o.color,
      width: o.width,
      filled: this.prefs.fill,
      rawPoints: o.points,
    }
  }
  up() {
    const d = this.drag
    if (!d) return
    this.cancel()
    const { tool, item } = d
    if (tool === 'pan') {
      if (d.selectOnTap) {
        this.select(d.clickTarget ? [d.clickTarget] : [])
        if (d.clickTarget?.type === 'tape' && !d.clickTarget.locked) {
          this.patch({ revealed: !d.clickTarget.revealed })
          return
        }
      }
      if (d.selectOnTap || this.ids.length) this.paint()
      return
    }
    if (d.tape && distance(d.p, d.q || d.p) * this.v.zoom < 4) {
      this.commit(this.objects.map((o) => (o === d.tape ? { ...o, revealed: !o.revealed } : o)))
      return
    }
    const drawingTap = (tool === 'shape' || tool === 'arrow') && !item
    if (drawingTap || (tool === 'move' && d.clickTarget && !d.scene)) {
      if (drawingTap) this.select(d.clickTarget ? [d.clickTarget] : [])
      this.paint()
      if (d.editOnTap && d.clickTarget && !d.clickTarget.locked) this.hooks.write(d.clickTarget)
      return
    }
    if (d.scene) {
      if (d.groupAngle != null) this.groupAngle = d.groupAngle
      if (d.scene.length === this.objects.length && d.scene.every((o, i) => o === this.objects[i])) this.paint()
      else {
        this.commit(d.scene)
        if (d.handle?.match(/^(run|joint)-/) && !matchMedia('(prefers-reduced-motion: reduce)').matches) {
          for (const grip of this.handles.querySelectorAll('[data-handle^="run-"],[data-handle^="joint-"]'))
            grip.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 140 })
        }
      }
      return
    }
    if (tool === 'select') {
      const visibleText = new Map()
      for (const line of this.layer.querySelectorAll('[data-lettering] tspan')) {
        const id = line.closest('[data-lettering]').dataset.lettering
        if (!visibleText.has(id)) visibleText.set(id, [])
        visibleText.get(id).push(line.getBBox())
      }
      const picked = lasso(this.objects, d.poly, this.objects, visibleText)
      this.select(picked)
      this.paint()
      return
    }
    if (!item) {
      this.paint()
      return
    }
    if (['text', 'note'].includes(tool)) {
      this.hooks.write(item)
      return
    }
    if (
      (tool === 'shape' && (item.w < 0.1 || item.h < 0.1)) ||
      (tool === 'arrow' && distance(d.p, d.q) * this.v.zoom < 3)
    ) {
      this.paint()
      return
    }
    this.commit([...this.objects, d.converted || item])
  }
}
