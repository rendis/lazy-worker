// The demo frame uses client coordinates throughout. Native hosts can supply their own frame.
export function frameController(editor, refresh) {
  const frame = document.createElement('section')
  frame.id = 'floatingBoard'
  frame.hidden = true
  const grip = document.createElement('button')
  grip.textContent = '⠿   Pizarra'
  grip.title = 'Mover con las flechas'
  const resize = document.createElement('button')
  resize.textContent = '◢'
  resize.title = 'Cambiar tamaño con las flechas'
  const expand = document.createElement('button')
  expand.textContent = 'Ampliar ↗'
  frame.append(grip, expand, resize)
  document.body.prepend(frame)
  let rect, previous
  const clamp = (v, min, max) => Math.max(min, Math.min(max, v))
  function change(b) {
    const before = editor.center
    if (b) {
      const w = clamp(b.w, Math.min(innerWidth - 16, 365), innerWidth - 16)
      const h = clamp(b.h, Math.min(innerHeight - 16, 240), innerHeight - 16)
      rect = { x: clamp(b.x, 8, innerWidth - w - 8), y: clamp(b.y, 8, innerHeight - h - 8), w, h }
      const { x, y } = rect
      Object.assign(frame.style, { left: x + 'px', top: y + 'px', width: w + 'px', height: h + 'px' })
      const clip = `inset(${y}px ${innerWidth - x - w}px ${innerHeight - y - h}px ${x}px round 17px)`
      editor.root.style.clipPath = clip
      document.getElementById('spotlight').style.clipPath = clip
      previous = rect
    } else {
      rect = null
      editor.root.style.clipPath = ''
      document.getElementById('spotlight').style.clipPath = ''
    }
    editor.frame = rect
    frame.hidden = !rect
    const after = editor.center
    editor.v = { ...editor.v, x: editor.v.x + after[0] - before[0], y: editor.v.y + after[1] - before[1] }
    editor.paint()
    refresh()
  }
  function adjust(button, isSize) {
    const move = (orig, dx, dy) =>
      change(isSize ? { ...orig, w: orig.w + dx, h: orig.h + dy } : { ...orig, x: orig.x + dx, y: orig.y + dy })
    button.onpointerdown = (ev) => {
      button.setPointerCapture(ev.pointerId)
      const initial = rect
      button.onpointermove = (event) => move(initial, event.clientX - ev.clientX, event.clientY - ev.clientY)
      button.onlostpointercapture = () => (button.onpointermove = null)
    }
    button.onkeydown = (ev) => {
      if (!ev.key.startsWith('Arrow')) return
      ev.preventDefault()
      ev.stopPropagation()
      move(
        rect,
        10 * ((ev.key === 'ArrowRight') - (ev.key === 'ArrowLeft')),
        10 * ((ev.key === 'ArrowDown') - (ev.key === 'ArrowUp')),
      )
    }
  }
  adjust(grip, false)
  adjust(resize, true)
  expand.onclick = () => change(null)
  window.addEventListener('resize', () => {
    if (rect) change(rect)
  })
  return () =>
    change(
      rect
        ? null
        : previous || { x: innerWidth * 0.15, y: innerHeight * 0.13, w: innerWidth * 0.7, h: innerHeight * 0.7 },
    )
}
