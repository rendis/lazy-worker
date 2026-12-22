// Stop accepting input immediately. Keep the same glass surface for the fade
// and cancel it on a quick reopening, without cloning controls or their IDs.
export function hidePanel(panel, immediate = false) {
  if (immediate) {
    cancelExit(panel)
    panel.hidden = true
    return
  }
  if (panel.hidden) return
  if (panel.getClientRects().length && !matchMedia('(prefers-reduced-motion: reduce)').matches) {
    const opacity = getComputedStyle(panel).opacity
    for (const motion of panel.getAnimations()) if (motion.id === 'options-in') motion.cancel()
    panel.classList.add('leaving')
    panel.inert = true
    const out = panel.animate(
      [
        { opacity, scale: '1' },
        { opacity: 0, scale: '.94' },
      ],
      { duration: 145, id: 'panel-out', easing: 'ease-out' },
    )
    out.onfinish = () => finishExit(panel)
  }
  panel.hidden = true
}
function finishExit(panel) {
  panel.classList.remove('leaving')
  panel.inert = false
}
function cancelExit(panel) {
  if (panel.inert) {
    for (const motion of panel.getAnimations())
      if (motion.id === 'panel-out') {
        motion.onfinish = null
        motion.cancel()
      }
    finishExit(panel)
  }
}
export function showPanel(panel) {
  cancelExit(panel)
  panel.hidden = false
}

// Measure the visible frame, including an interrupted resize. Keep layout at its
// destination so wrapping, scrolling and anchors don't change during the glide.
export function panelMotion(panel) {
  if (panel.hidden) return
  const old = panel.getBoundingClientRect()
  for (const a of panel.getAnimations()) if (a.id === 'panel-size') a.cancel()
  if (!old.width || !old.height || matchMedia('(prefers-reduced-motion: reduce)').matches) return
  return () => {
    const next = panel.getBoundingClientRect()
    if (
      !next.width ||
      !next.height ||
      (Math.abs(old.width - next.width) < 1 && Math.abs(old.height - next.height) < 1)
    )
      return
    const x = old.left - next.left + (old.width - next.width) / 2
    const y = old.top - next.top + (old.height - next.height) / 2
    // Keep distant popovers at the new anchor.
    const near = Math.abs(x) < 150 && Math.abs(y) < 120
    const dx = Math.max(
      -next.x + (old.width - next.width) / 2,
      Math.min(innerWidth - next.right - (old.width - next.width) / 2, near ? x : 0),
    )
    const dy = Math.max(
      -next.y + (old.height - next.height) / 2,
      Math.min(innerHeight - next.bottom - (old.height - next.height) / 2, near ? y : 0),
    )
    const start =
      'translate(' + dx + 'px,' + dy + 'px) scale(' + old.width / next.width + ',' + old.height / next.height + ')'
    panel.animate([{ transform: start }, { transform: 'none' }], {
      id: 'panel-size',
      duration: 205,
      easing: 'cubic-bezier(.22,.72,.28,1)',
    })
  }
}

// Capture only the controls. Replacing a strip must not delay its new click targets.
export function barMotion(bar) {
  if (bar.hidden || !bar.getClientRects().length || matchMedia('(prefers-reduced-motion: reduce)').matches) return
  const controls = () =>
    new Map(
      [...bar.querySelectorAll('button,select')]
        .filter((b) => b.getClientRects().length)
        .map((b) => [b.dataset.command || b.ariaLabel || b.title, b]),
    )
  const resize = bar.id !== 'tools' && panelMotion(bar)
  const before = controls()
  const rects = new Map([...before].map(([key, b]) => [key, b.getBoundingClientRect()]))
  const base = bar.getBoundingClientRect()
  return () => {
    const after = controls()
    if (resize) resize()
    const color = before.get('Color')?.style.getPropertyValue('--pigment')
    const next = after.get('Color')
    if (color && next && color !== next.style.getPropertyValue('--pigment'))
      next
        .querySelector('i')
        ?.animate([{ backgroundColor: color }, { backgroundColor: next.style.getPropertyValue('--pigment') }], {
          duration: 180,
          easing: 'ease-out',
        })
    if (before.size === after.size && [...before.keys()].every((key) => after.has(key))) return
    const now = bar.getBoundingClientRect()
    const nearby = Math.abs(now.y - base.y) < 20 && Math.abs(now.x - base.x) < 90
    if (nearby) {
      for (const [key, b] of before) {
        if (after.has(key)) continue
        const r = rects.get(key)
        const ghost = document.createElement('span')
        ghost.className = 'bar-departure'
        ghost.inert = true
        const icon = b.querySelector('svg')
        if (icon) ghost.append(icon.cloneNode(true))
        else if (b.style.getPropertyValue('--pigment'))
          ghost.style.background = b.style.getPropertyValue('--pigment')
        else ghost.textContent = b.tagName === 'SELECT' ? b.selectedOptions[0]?.textContent : b.textContent
        Object.assign(ghost.style, {
          left: r.x + 'px',
          top: r.y + 'px',
          width: r.width + 'px',
          height: r.height + 'px',
          color: getComputedStyle(bar).color,
        })
        document.body.append(ghost)
        const out = ghost.animate([{ opacity: 1 }, { opacity: 0, scale: '.85' }], {
          duration: 110,
          fill: 'forwards',
          easing: 'ease-out',
        })
        out.onfinish = out.oncancel = () => ghost.remove()
      }
    }
    for (const [key, b] of after) {
      const old = rects.get(key)
      if (!old || !nearby) {
        b.animate(
          [
            { opacity: 0, scale: '.88' },
            { opacity: 1, scale: '1' },
          ],
          { id: 'control-in', duration: 145, delay: 45, fill: 'backwards', easing: 'ease-out' },
        )
      } else {
        const r = b.getBoundingClientRect()
        const dx = old.x - r.x,
          dy = old.y - r.y
        if (
          Math.abs(dx) > 1 &&
          Math.abs(dx) < 60 &&
          Math.abs(dy) < 3 &&
          old.left >= now.left &&
          old.right <= now.right
        )
          b.querySelector('svg,i')?.animate([{ translate: dx + 'px ' + dy + 'px' }, { translate: '0 0' }], {
            duration: 180,
            easing: 'ease-out',
          })
      }
    }
  }
}

// Commit once. Only the presentation interpolates, so saving or undoing mid-fit is safe.
export function glideFit(bar, from, to, commit, preview) {
  const origin = bar.getBoundingClientRect()
  commit()
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return
  const dest = bar.getBoundingClientRect()
  const dx = origin.left - dest.left,
    dy = origin.top - dest.top
  const start = performance.now()
  let frame
  function step(now) {
    const t = Math.max(0, Math.min(1, (now - start) / 230))
    const remaining = (1 - t) ** 3
    const current = { ...to }
    for (const k of ['x', 'y', 'w', 'h']) current[k] = to[k] + (from[k] - to[k]) * remaining
    bar.style.translate = t === 1 ? '' : dx * remaining + 'px ' + dy * remaining + 'px'
    preview(current)
    if (t < 1) frame = requestAnimationFrame(step)
  }
  step(start)
  return () => {
    cancelAnimationFrame(frame)
    bar.style.translate = ''
  }
}

// Measure the indicator, not just the active button, so a quick reversal starts
// at the visible position even when the command rebuilds its whole toolbar.
export function selectionMotion(host, selector) {
  if (!host || host.hidden || matchMedia('(prefers-reduced-motion: reduce)').matches) return
  const current = () => host.querySelector(selector)
  const old = current()
  if (!old?.offsetWidth) return
  const previous = old.querySelector('.choice-marker')
  const from = (previous || old).getBoundingClientRect()
  const identity = (b) => b.ariaLabel || b.title || b.textContent
  const key = identity(old)
  const pressed = getComputedStyle(old).color
  return () => {
    const next = current()
    if (!next?.offsetWidth || host.hidden || identity(next) === key) return
    const to = next.getBoundingClientRect()
    previous?.remove()
    if (!to.width || !to.height) return
    const marker = document.createElement('span')
    marker.className = 'choice-marker'
    next.append(marker)
    const start = marker.getBoundingClientRect()
    const size = next.classList.contains('eraser-size')
    // The containing strip may itself be partway through a resize.
    const dx = ((from.x + from.width / 2 - start.x - start.width / 2) * marker.offsetWidth) / start.width
    const dy = size
      ? 0
      : ((from.y + from.height / 2 - start.y - start.height / 2) * marker.offsetHeight) / start.height
    const scale = size ? 1 : from.width / start.width
    const timing = { duration: 200, easing: 'cubic-bezier(.22,.75,.25,1)' }
    if (!size && !next.classList.contains('swatch')) {
      const source = [...host.querySelectorAll('button')].find((b) => identity(b) === key)
      if (source) {
        const normal = getComputedStyle(host).color
        source.animate([{ color: pressed }, { color: normal, offset: 0.55 }, { color: normal }], timing)
        next.animate([{ color: normal }, { color: normal, offset: 0.4 }, { color: pressed }], timing)
      }
    }
    const motion = marker.animate(
      [{ transform: 'translate(' + dx + 'px,' + dy + 'px) scaleX(' + scale + ')' }, { transform: 'none' }],
      { id: 'selection-slide', ...timing },
    )
    motion.onfinish = motion.oncancel = () => marker.remove()
  }
}

export function segment(button, group) {
  button.dataset.segment = group
  const select = button.onclick
  button.onclick = (event) => {
    const host = button.closest('.swatches, #quick, #context, #options, .wb-write-dock, .wx-dialog')
    const move = selectionMotion(host, '[data-segment="' + group + '"]:is([aria-pressed=true],.active,.chosen)')
    select.call(button, event)
    move?.()
  }
  return button
}
