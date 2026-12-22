// Paint-only transitions. Document state, undo and export always use the final geometry.
const timing = { duration: 205, easing: 'cubic-bezier(.3,0,.2,1)', id: 'geometry-change' }

export function animateStyle(before, after, old, item) {
  if (!before || !after || matchMedia('(prefers-reduced-motion: reduce)').matches) return
  if (item.type === 'shape') {
    const from = before.firstElementChild
    const to = after.firstElementChild
    if (old.shape !== item.shape && from.localName === 'rect' && to.localName === 'rect') {
      to.animate([{ rx: from.getAttribute('rx') + 'px' }, { rx: to.getAttribute('rx') + 'px' }], timing)
    }
    if (old.filled !== item.filled || old.fill !== item.fill) {
      const style = (node, shape) => ({
        fill: shape.filled ? node.getAttribute('fill') : item.filled ? item.fill : old.fill,
        fillOpacity: shape.filled ? (shape.fillOpacity ?? 1) : 0,
      })
      to.animate([style(from, old), style(to, item)], timing)
    }
    return
  }
  for (const key of ['headStart', 'headEnd']) {
    if (old[key] === item[key]) continue
    const selector = '[data-tip="' + key + '"]'
    const prev = before.querySelector(selector)
    const next = after.querySelector(selector)
    function grow(tip, enter) {
      const point = tip.points?.getItem(1)
      const x = point?.x ?? tip.cx.baseVal.value
      const y = point?.y ?? tip.cy.baseVal.value
      tip.style.transformOrigin = x + 'px ' + y + 'px'
      const frames = [
        { transform: 'scale(.2)', opacity: 0 },
        { transform: 'scale(1)', opacity: 1 },
      ]
      return tip.animate(enter ? frames : frames.reverse(), timing)
    }
    if (prev) {
      prev.removeAttribute('data-tip')
      after.firstElementChild.append(prev)
      const motion = grow(prev, false)
      motion.onfinish = motion.oncancel = () => prev.remove()
    }
    if (next) grow(next, true)
  }
}
