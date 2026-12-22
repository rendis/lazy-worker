import { world, client, zoomAt, svg } from './drawing.js'
import { hit, bounds } from './selection.js'

export function bindInput(
  e,
  {
    creationCursors,
    collapseQuick,
    persist,
    run,
    shortcut,
    toast,
    close,
    write,
    menu,
    snapRuler,
    transformSelection,
    openContext,
  },
) {
  const root = e.root,
    spot = document.getElementById('spotlight')
  const pointers = new Map()
  let space = false,
    pinch = null,
    cross = null,
    previous = null,
    active = null,
    lastTap = null
  const at = (ev) => [ev.clientX, ev.clientY]
  let guide = null
  const guideAt = (pt) => (['pen', 'pencil', 'highlight', 'tape', 'arrow'].includes(e.tool) ? snapRuler(pt) : null)
  const guided = (pt) => (guide ? guide(pt) : pt)
  const point = (ev) => guided(at(ev))
  const dist = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1])
  function clear() {
    spot.style.background = ''
    previous = null
  }
  function light(pt, ev) {
    if (e.hidden) return
    const [x, y] = pt
    if (e.tool === 'laser' || e.tool === 'focus') {
      const f = e.styles.focus,
        l = e.styles.laser
      const dot =
        e.tool === 'laser' || f.laser
          ? `radial-gradient(circle at ${x}px ${y}px, white 1px,${l.color} 4px,transparent 12px)`
          : ''
      const shade =
        e.tool === 'focus'
          ? `radial-gradient(circle at ${x}px ${y}px,transparent ${f.radius}px,rgba(0,0,0,${f.dim}) ${f.radius + 30}px)`
          : ''
      spot.style.background = [dot, shade].filter(Boolean).join(',')
      if (e.tool === 'laser' && l.fixed) {
        const marking = !space && !e.drag && (active === ev.pointerId || Boolean(ev.buttons & 1))
        if (e.laserEraser)
          spot.style.background =
            'radial-gradient(circle at ' +
            x +
            'px ' +
            y +
            'px, #ffffff55 8px, #263844 9px, white 10px, transparent 11px)'
        if (marking) e.traceLaser(pt, previous)
        previous = marking ? pt : null
        return
      }
      const trail =
        e.tool === 'laser' &&
        l.line &&
        (!l.onPress || Boolean(ev.buttons & 1) || (active === ev.pointerId && !e.drag)) &&
        !space
      if (trail && previous && !matchMedia('(prefers-reduced-motion: reduce)').matches) {
        const a = world(previous, e.v),
          b = world(pt, e.v)
        const line = svg('line', {
          x1: a[0],
          y1: a[1],
          x2: b[0],
          y2: b[1],
          stroke: l.color,
          'stroke-width': 4 / e.v.zoom,
          'stroke-linecap': 'round',
        })
        e.transient.append(line)
        // Each segment ages from its own sample time, oldest first.
        line.animate([{ opacity: 0.9 }, { opacity: 0.9, offset: 0.55 }, { opacity: 0 }], {
          duration: l.duration * 1000,
        }).onfinish = () => line.remove()
      }
      previous = trail ? pt : null
    } else clear()
  }
  function gesture() {
    const [a, b] = pointers.values()
    return { center: [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2], dist: Math.max(1, dist(a, b)) }
  }
  function abort() {
    e.cancel()
    pointers.clear()
    active = null
    pinch = null
    clear()
    e.paint()
  }
  root.addEventListener('pointerdown', (ev) => {
    if ((ev.button !== 0 && ev.button !== 1) || (ev.ctrlKey && ev.button === 0)) return
    ev.preventDefault()
    root.focus({ preventScroll: true })
    if (!menu.hidden) {
      close()
      lastTap = null
      return
    }
    collapseQuick()
    root.setPointerCapture(ev.pointerId)
    pointers.set(ev.pointerId, at(ev))
    if (pointers.size === 2) {
      e.cancel()
      pinch = { ...gesture(), v: e.v }
      e.paint()
      return
    }
    if (pointers.size > 1) return
    guide = !space && ev.button === 0 ? guideAt(at(ev)) : null
    active = ev.pointerId
    const target = hit(e.objects, world(at(ev), e.v), 4 / e.v.zoom)
    if (
      !e.hidden &&
      target &&
      ev.button === 0 &&
      !ev.target.dataset.handle &&
      !ev.shiftKey &&
      lastTap?.id === target.id &&
      performance.now() - lastTap.time < 370 &&
      dist(at(ev), lastTap.pt) < 5 &&
      ['shape', 'text', 'note'].includes(target.type) &&
      !space &&
      ['select', 'shape', 'text', 'note'].includes(e.tool)
    ) {
      lastTap = null
      // The second press can still become a drag. Decide on release.
      e.down(at(ev), null, false, false, target)
      return
    }
    if (ev.button === 1 || space || !['focus', 'laser'].includes(e.tool))
      e.down(point(ev), ev.target.dataset.handle, space || ev.button === 1, ev.shiftKey)
    if (e.styles.laser.fixed || e.styles.laser.onPress) previous = null
    light(at(ev), ev)
  })
  function selectedArrowAt(ev) {
    if (!e.ids.length) return false
    const target = hit(e.objects, world(at(ev), e.v), 5 / e.v.zoom)
    return target?.type === 'arrow' && e.ids.includes(target.id)
  }
  function updateCursor(ev) {
    if (!e.hidden && ['note', 'text'].includes(e.tool)) {
      const p = world(at(ev), e.v)
      const over = e.drag ? e.drag.tool === 'move' : e.editTarget(p, hit(e.objects, p, 5 / e.v.zoom))
      root.style.cursor = over ? 'move' : creationCursors[e.tool]
      return
    }
    if (e.tool === 'arrow' && !e.hidden) {
      const over = e.drag ? e.drag.tool === 'move' : selectedArrowAt(ev)
      root.style.cursor = over ? 'move' : creationCursors.arrow
      return over
    }
    if (e.tool !== 'pan' || e.hidden) return
    const p = world(at(ev), e.v)
    const over = e.ids.length && e.styles.pan.clickSelect && e.overSelection(p, hit(e.objects, p, 5 / e.v.zoom))
    root.style.cursor = e.drag?.tool === 'pan' ? 'grabbing' : over ? 'move' : 'grab'
  }
  function hover(ev) {
    const overArrow = updateCursor(ev)
    if (e.drag) return
    const pt = at(ev)
    e.updateEraser(pt)
    if (e.tool === 'arrow') {
      const blocked = space || ev.buttons || pinch || ev.target.dataset.handle || overArrow
      e.hoverArrow(blocked ? null : (guideAt(pt)?.(pt) ?? pt))
    }
  }
  root.addEventListener('pointermove', (ev) => {
    hover(ev)
    if (pointers.has(ev.pointerId)) pointers.set(ev.pointerId, at(ev))
    if (pinch && pointers.size >= 2) {
      const g = gesture(),
        v = zoomAt(pinch.v, pinch.center, (pinch.v.zoom * g.dist) / pinch.dist)
      e.v = { ...v, x: v.x + g.center[0] - pinch.center[0], y: v.y + g.center[1] - pinch.center[1] }
      e.paint()
      return
    }
    light(at(ev), ev)
    if (!e.drag || active !== ev.pointerId) return
    const samples = ev.getCoalescedEvents?.() || []
    for (const s of samples.length ? samples : [ev])
      e.move(point(s), ev.shiftKey, s.pointerType === 'pen' ? s.pressure : 0, s.timeStamp)
  })
  root.addEventListener('pointerup', (ev) => {
    if (
      e.tool === 'laser' &&
      e.styles.laser.fixed &&
      active === ev.pointerId &&
      previous &&
      !e.hidden &&
      !e.drag &&
      !pinch &&
      dist(previous, at(ev)) > 0
    ) {
      e.traceLaser(at(ev), previous)
    }
    if (e.styles.laser.fixed || e.styles.laser.onPress) previous = null
    pointers.delete(ev.pointerId)
    if (pinch) {
      if (!pointers.size) pinch = null
      active = null
      return
    }
    if (active !== ev.pointerId) return
    active = null
    const tap =
      e.drag && dist(e.drag.origin, at(ev)) < 4 && !(e.drag.tool === 'pencil' && e.drag.points.length > 1)
    if (tap) {
      const obj = hit(e.objects, world(at(ev), e.v), 5 / e.v.zoom)
      lastTap = obj ? { id: obj.id, time: performance.now(), pt: at(ev) } : null
    } else lastTap = null
    if (e.drag && !tap) e.move(point(ev), ev.shiftKey, 0, ev.timeStamp)
    e.up()
    updateCursor(ev)
  })
  root.onpointercancel = abort
  root.onpointerenter = hover
  root.onpointerleave = () => {
    clear()
    e.updateEraser(null)
    e.hoverArrow(null)
  }
  root.oncontextmenu = (ev) => {
    ev.preventDefault()
    if (e.drag || e.editing) return
    const o = !e.hidden && hit(e.objects, world(at(ev), e.v), 5 / e.v.zoom)
    if (o) {
      if (e.tool !== 'pan') e.tool = 'select'
      if (!e.ids.includes(o.id)) e.select([o])
    } else e.select()
    clear()
    e.paint()
    openContext(at(ev))
  }
  root.addEventListener(
    'wheel',
    (ev) => {
      ev.preventDefault()
      if (e.drag || e.editing) return
      if (ev.deltaX || ev.deltaY) {
        close()
        collapseQuick()
      }
      const mode = ev.deltaMode
      const dx = ev.deltaX * (mode === 1 ? 16 : mode === 2 ? e.frameRect.w : 1)
      const dy = ev.deltaY * (mode === 1 ? 16 : mode === 2 ? e.frameRect.h : 1)
      // Wheel acceleration is not a zoom gesture. Trackpad pinch also sends Ctrl+wheel.
      if (ev.ctrlKey || ev.metaKey) {
        if (dy) e.zoom(e.v.zoom * Math.exp(-Math.sign(dy) * Math.min(0.35, Math.abs(dy) * 0.006)), at(ev))
      } else {
        e.v = {
          ...e.v,
          x: e.v.x - (ev.shiftKey && !dx ? dy : dx),
          y: e.v.y - (ev.shiftKey ? 0 : dy),
        }
        e.paint()
      }
    },
    { passive: false },
  )
  window.addEventListener('blur', () => {
    space = false
    e.updateEraser(null)
    e.hoverArrow(null)
    if (e.drag || active != null) abort()
    clear()
  })
  let size = [innerWidth, innerHeight]
  window.addEventListener('resize', () => {
    if (!e.frame) e.v = { ...e.v, x: e.v.x + (innerWidth - size[0]) / 2, y: e.v.y + (innerHeight - size[1]) / 2 }
    size = [innerWidth, innerHeight]
    const t = document.getElementById('tools')
    if (t.style.transform === 'none') {
      t.style.left = '50%'
      t.style.top = ''
      t.style.bottom = '20px'
      t.style.transform = ''
    }
    close()
    e.paint()
  })
  function drawCross() {
    const [x, y] = cross
    e.handles.querySelector('[data-crosshair]')?.remove()
    e.handles.append(
      svg('path', {
        d: `M${x - 12},${y}h24M${x},${y - 12}v24`,
        'data-crosshair': '',
        stroke: '#167c75',
        'stroke-width': 2,
        'pointer-events': 'none',
      }),
    )
  }
  document.addEventListener('keyup', (ev) => {
    if (ev.key === ' ') space = false
  })
  document.addEventListener('keydown', (ev) => {
    if (ev.defaultPrevented || e.editing || ev.isComposing || document.querySelector('dialog[open]')) return
    const k = ev.key.toLowerCase(),
      mod = ev.metaKey || ev.ctrlKey
    if (k === 'escape') {
      if (!menu.hidden) close()
      else if (e.drag || cross) {
        cross = null
        abort()
      } else {
        e.use('select')
        clear()
      }
      root.focus()
      return
    }
    if (ev.target.closest('input,select,textarea,[contenteditable=true]')) return
    if (k === 'f6') {
      ev.preventDefault()
      cross = cross ? null : e.center
      e.paint()
      if (cross) {
        drawCross()
        toast('Flechas para mover · Espacio para dibujar · Esc para salir')
      }
      return
    }
    if (k.startsWith('arrow')) {
      if (ev.target.closest('button') && !cross && !e.ids.length) return
      ev.preventDefault()
      const step = ev.shiftKey ? 10 : 1,
        dx = step * ((k === 'arrowright') - (k === 'arrowleft')),
        dy = step * ((k === 'arrowdown') - (k === 'arrowup'))
      if (cross) {
        cross = [cross[0] + dx, cross[1] + dy]
        if (e.drag) e.move(guided(cross))
        else e.handles.replaceChildren()
        drawCross()
        return
      }
      if (e.ids.length && !ev.altKey) {
        const b = bounds(e.selected, e.objects)
        transformSelection({ x: b.x + dx, y: b.y + dy })
      } else {
        collapseQuick()
        e.v = { ...e.v, x: e.v.x - dx * 30, y: e.v.y - dy * 30 }
        e.paint()
      }
      return
    }
    if (cross && [' ', 'enter'].includes(k)) {
      ev.preventDefault()
      if (ev.repeat) return
      if (e.drag) e.up()
      else {
        collapseQuick()
        guide = guideAt(cross)
        e.down(guided(cross))
      }
      if (e.editing) cross = null
      else drawCross()
      return
    }
    if (k === ' ' && !ev.target.closest('button')) {
      ev.preventDefault()
      space = true
      e.hoverArrow(null)
      return
    }
    if (
      !ev.shiftKey &&
      k === 'enter' &&
      e.selected.length === 1 &&
      ['text', 'shape', 'note'].includes(e.selected[0].type) &&
      ev.target === root
    ) {
      write(e.selected[0])
      return
    }
    if (e.drag) return
    const id = mod
      ? {
          z: ev.shiftKey ? 'redo' : 'undo',
          c: 'copy',
          x: 'cut',
          d: 'duplicate',
          g: ev.shiftKey ? 'ungroup' : 'group',
          s: 'save',
          o: 'open',
          k: 'keys',
          e: 'export',
          w: 'finish',
        }[k]
      : ev.shiftKey && k === 'enter'
        ? 'float'
        : ev.shiftKey && k === 'b'
          ? 'bar'
          : shortcut(k) || { s: 'select', '?': 'keys', 0: 'fit', delete: 'delete', backspace: 'delete' }[k]
    if (id) {
      ev.preventDefault()
      clear()
      run(
        id,
        document.querySelector((e.styles[id] ? '#tools ' : '') + '[data-command="' + id + '"]') ||
          document.getElementById('tools'),
      )
      if (cross) drawCross()
    } else if (['+', '=', '-'].includes(k)) {
      ev.preventDefault()
      e.zoom(e.v.zoom * (k === '-' ? 0.8 : 1.25))
    } else if (k === '[' || k === ']') {
      const s = e.styles[e.tool],
        key = e.tool === 'focus' ? 'radius' : e.tool === 'eraser' ? 'size' : 'width'
      if (s?.[key]) {
        s[key] = Math.min(400, Math.max(0.25, s[key] * (k === '[' ? 0.8 : 1.25)))
        if (e.tool === 'eraser') {
          s.size = Math.max(2, Math.min(100, s.size))
          s.sizes[s.slot] = s.size
          e.updateEraser()
        }
        persist()
        e.hooks.changed()
        toast(s[key].toFixed(1) + ' px')
      }
    }
  })
}
