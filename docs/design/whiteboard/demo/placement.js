// Score a bounded set of client-space positions. Keep bars off the current
// selection first, then minimize covered content, then prefer nearby space.
export function position(frame, width, height, obstacles, target) {
  const left = frame.x + 8,
    top = frame.y + 8
  const right = frame.x + frame.width - width - 8,
    bottom = frame.y + frame.height - height - 8
  const origin = target || frame
  const cx = origin.x + (origin.width - width) / 2
  const cy = origin.y + (origin.height - height) / 2
  const xs = [cx],
    ys = [cy]
  if (target) {
    xs.push(target.x - width - 14, target.x + target.width + 14)
    ys.push(target.y - height - 36, target.y + target.height + 14)
  }
  for (let i = 0; i <= 8; i++) {
    xs.push(left + ((right - left) * i) / 8)
    ys.push(top + ((bottom - top) * i) / 8)
  }
  let best,
    score = Infinity
  const clamp = (n, min, max) => (max < min ? (min + max) / 2 : Math.min(max, Math.max(min, n)))
  for (const dx of xs)
    for (const dy of ys) {
      const x = clamp(dx, left, right),
        y = clamp(dy, top, bottom)
      function overlap(rect, above = 10) {
        const w = Math.min(x + width, rect.x + rect.width + 10) - Math.max(x, rect.x - 10)
        const h = Math.min(y + height, rect.y + rect.height + 10) - Math.max(y, rect.y - above)
        return Math.max(0, w) * Math.max(0, h)
      }
      const covered = obstacles.reduce((area, rect) => area + overlap(rect), 0)
      const distance = Math.hypot(x - cx, y - cy) + (target && y > cy ? 15 : 0)
      const cost = (target ? overlap(target, 34) * 1000 : 0) + covered + distance / (frame.width + frame.height)
      if (cost < score) {
        score = cost
        best = [x, y]
      }
    }
  return best
}

export function obstacles() {
  const nodes = document.querySelectorAll(
    '#tools,#quick,#zoom,#document,#history,#floatingBoard button,.wx-ruler,[data-object]',
  )
  return Array.from(nodes)
    .filter((node) => !node.hidden)
    .map((node) => node.getBoundingClientRect())
    .filter((rect) => rect.width || rect.height)
}

export function placeBar(bar, target) {
  if (manual.has(bar)) return movePanel(bar, ...manual.get(bar))
  // Prefer the space above a selection, leaving its rotation handle reachable.
  if (bar.id === 'context') {
    const x = Math.max(
      8,
      Math.min(innerWidth - bar.offsetWidth - 8, target.x + (target.width - bar.offsetWidth) / 2),
    )
    const y = target.y - bar.offsetHeight - 36
    if (
      y >= 8 &&
      !obstacles().some(
        (r) => r.x < x + bar.offsetWidth && r.right > x && r.y < y + bar.offsetHeight && r.bottom > y,
      )
    ) {
      bar.style.left = x + 'px'
      bar.style.top = y + 'px'
      return
    }
  }
  const [x, y] = position(
    { x: 0, y: 0, width: innerWidth, height: innerHeight },
    bar.offsetWidth,
    bar.offsetHeight,
    obstacles(),
    target,
  )
  bar.style.left = x + 'px'
  bar.style.top = y + 'px'
}

// A manual position belongs to the current selection, never to the document.
const manual = new WeakMap()

export function resetPanel(bar) {
  manual.delete(bar)
}

function movePanel(bar, x, y) {
  const left = Math.max(8, Math.min(innerWidth - bar.offsetWidth - 8, x))
  const top = Math.max(8, Math.min(innerHeight - bar.offsetHeight - 8, y))
  manual.set(bar, [left, top])
  bar.style.left = left + 'px'
  bar.style.top = top + 'px'
}

export function addPanelGrip(bar, onStart) {
  const grip = document.createElement('button')
  grip.type = 'button'
  grip.className = 'panel-grip'
  grip.title = 'Mover panel · Arrastra o usa las teclas de dirección'
  grip.setAttribute('aria-label', 'Mover panel')
  grip.onpointerdown = (event) => {
    if (event.button !== 0) return
    event.preventDefault()
    onStart?.()
    const x = bar.offsetLeft - event.clientX
    const y = bar.offsetTop - event.clientY
    grip.setPointerCapture(event.pointerId)
    grip.onpointermove = (move) => movePanel(bar, x + move.clientX, y + move.clientY)
    grip.onlostpointercapture = () => {
      grip.onpointermove = null
    }
  }
  grip.onkeydown = (event) => {
    const dx = Number(event.key === 'ArrowRight') - Number(event.key === 'ArrowLeft')
    const dy = Number(event.key === 'ArrowDown') - Number(event.key === 'ArrowUp')
    if (!dx && !dy) return
    event.preventDefault()
    event.stopPropagation()
    onStart?.()
    movePanel(bar, bar.offsetLeft + dx * 12, bar.offsetTop + dy * 12)
  }
  bar.append(grip)
}
