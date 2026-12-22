// Rendering in document coordinates. The host owns the viewport and paper.
import { displayStyle, contrast, opposite } from './contrast.js'
import { showMedia } from './media.js'
import { stroke } from './brush.js'
import { geometry, foldSize } from './geometry.js'
import { lettering } from './writing.js'
import { bounds } from './selection.js'

export const ns = 'http://www.w3.org/2000/svg'
export function svg(tag, attrs = {}, ...children) {
  const el = document.createElementNS(ns, tag)
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, String(v))
  el.append(...children)
  return el
}
function stickyNote({ x, y, w, h, fill }) {
  const fold = foldSize({ w, h })
  const edge = w - fold,
    base = h - fold
  const paper = svg('g', { transform: `translate(${x} ${y})` })
  const sheet = `M0 0H${w}V${base}L${edge} ${h}H0Z`
  const corner = `M${edge} ${h}Q${edge + fold * 0.18} ${h - fold * 0.42} ${edge} ${base}Q${w - fold * 0.42} ${base + fold * 0.18} ${w} ${base}Z`
  paper.append(
    svg('path', {
      d: sheet,
      fill,
      style: 'filter:drop-shadow(0 1px 1px #24180524) drop-shadow(1px 5px 5px #24180526)',
    }),
    svg('path', { d: corner, fill, style: 'filter:drop-shadow(-1px -2px 2px #36210438)' }),
    svg('path', { d: corner, fill: '#ffffff', opacity: 0.46 }),
  )
  return paper
}
export function visual(o, all, editing = false, background = null) {
  o = displayStyle(o, background)
  const g = svg('g', { 'data-object': o.id })
  if (o.angle) g.setAttribute('transform', `rotate(${o.angle} ${o.x + o.w / 2} ${o.y + o.h / 2})`)
  if (o.type === 'shape' || o.type === 'arrow') g.append(geometry(o, all))
  else if (o.type === 'emoji') {
    const size = Math.min(o.w, o.h) * 0.78
    g.append(
      svg(
        'text',
        {
          x: o.x + o.w / 2,
          y: o.y + o.h / 2 + size * 0.33,
          'text-anchor': 'middle',
          'font-size': size,
          'font-family': 'Apple Color Emoji, Segoe UI Emoji, Noto Color Emoji, sans-serif',
        },
        o.glyph,
      ),
    )
  } else if (o.type === 'image') {
    const image = svg('image', { x: o.x, y: o.y, width: o.w, height: o.h, preserveAspectRatio: 'none' })
    showMedia(image, o.src).catch(() => image.setAttribute('opacity', '.5'))
    g.append(image)
  } else if (o.type === 'note') g.append(stickyNote(o))
  else if (o.points) {
    const ink = stroke(o)
    if (o.type === 'highlight' && o.color && background && contrast(o.color, background) < 1.15) {
      // Preserve translucency and the saved swatch, even on identical paper.
      const target = opposite(background) === '#000000' ? 0 : 255
      const tint = o.color
        .slice(1)
        .match(/../g)
        .map((pair) => Math.round(0.68 * parseInt(pair, 16) + 0.32 * target))
      const mark = ink.firstElementChild
      mark.setAttribute(mark.localName === 'circle' ? 'fill' : 'stroke', 'rgb(' + tint.join(',') + ')')
    }
    g.append(ink)
  }
  if (!editing && o.text) g.append(lettering(o))
  return g
}
export function paper(surface, p, view) {
  const { x, y, zoom } = view
  const space = 20 * zoom
  const step = space * 2 ** Math.max(0, Math.ceil(Math.log2(7 / space)))
  const color = p.color
  const light = [1, 3, 5].reduce((sum, k) => sum + parseInt(color.slice(k, k + 2), 16), 0) > 380
  const line = light ? '#48412d29' : '#ffffff40'
  const pattern = svg('pattern', {
    id: 'page-pattern',
    x: x % step,
    y: y % step,
    width: step,
    height: step,
    patternUnits: 'userSpaceOnUse',
  })
  if (p.pattern === 'dots')
    pattern.append(svg('circle', { cx: step / 2, cy: step / 2, r: Math.min(2, Math.max(0.75, zoom)), fill: line }))
  if (p.pattern === 'grid')
    pattern.append(svg('path', { d: `M0 ${step}V0H${step}`, stroke: line, fill: 'none', 'stroke-width': 1.4 }))
  surface.replaceChildren(
    svg('defs', {}, pattern),
    svg('rect', { width: '100%', height: '100%', fill: color }),
    svg('rect', { width: '100%', height: '100%', fill: 'url(#page-pattern)' }),
  )
}
export function world([x, y], v) {
  return [(x - v.x) / v.zoom, (y - v.y) / v.zoom]
}
export function client([x, y], v) {
  return [x * v.zoom + v.x, y * v.zoom + v.y]
}
export function visible(o, all, box) {
  const b = bounds([o], all)
  return b && b.x + b.w >= box.x && b.y + b.h >= box.y && b.x <= box.x + box.w && b.y <= box.y + box.h
}
export function zoomAt(v, p, level) {
  const [x, y] = world(p, v),
    zoom = Math.max(0.00001, Math.min(64, level))
  return { zoom, x: p[0] - x * zoom, y: p[1] - y * zoom }
}
export function history(initial) {
  let now = initial,
    saved = initial
  const past = [],
    future = []
  function swap(src, dest) {
    if (!src.length) return false
    dest.push(now)
    now = src.pop()
    return true
  }
  return {
    get state() {
      return now
    },
    get dirty() {
      return now !== saved
    },
    get undoable() {
      return past.length > 0
    },
    get redoable() {
      return future.length > 0
    },
    push(next) {
      if (now === next) return
      past.push(now)
      if (past.length > 150) past.shift()
      future.length = 0
      now = next
    },
    undo: () => swap(past, future),
    redo: () => swap(future, past),
    markSaved(snapshot = now) {
      saved = snapshot
    },
  }
}
export async function raster(doc, box, scale) {
  const w = Math.ceil(box.w * scale),
    h = Math.ceil(box.h * scale)
  if (!(w > 0 && h > 0) || w * h > 16000000 || Math.max(w, h) > 8192)
    throw Error('La región es demasiado grande. Reduce la escala o elige una selección.')
  const root = svg('svg', { width: w, height: h })
  const v = { zoom: scale, x: -box.x * scale, y: -box.y * scale }
  paper(root, doc.paper, v)
  const g = svg('g', { transform: `translate(${v.x} ${v.y}) scale(${scale})` })
  // Align both layers with the frame. Cull in world space before rotating.
  let region = box
  if (box.angle) {
    region = bounds([box])
    const rotate = `rotate(${-box.angle} ${(box.w * scale) / 2} ${(box.h * scale) / 2})`
    root.querySelector('pattern').setAttribute('patternTransform', rotate)
    g.setAttribute('transform', rotate + ' ' + g.getAttribute('transform'))
  }
  for (const o of doc.objects)
    if (visible(o, doc.objects, region)) g.append(visual(o, doc.objects, false, doc.paper.color))
  root.append(g)
  await Promise.all([...root.querySelectorAll('image')].map((n) => showMedia(n, n.getAttribute('href'), true)))
  const url = URL.createObjectURL(
    new Blob([new XMLSerializer().serializeToString(root)], { type: 'image/svg+xml' }),
  )
  try {
    const img = new Image()
    img.src = url
    await img.decode()
    const canvas = document.createElement('canvas')
    canvas.width = w
    canvas.height = h
    canvas.getContext('2d').drawImage(img, 0, 0)
    return await new Promise((resolve, reject) =>
      canvas.toBlob((blob) => (blob ? resolve(blob) : reject(Error('No se pudo generar el PNG')))),
    )
  } finally {
    URL.revokeObjectURL(url)
  }
}
