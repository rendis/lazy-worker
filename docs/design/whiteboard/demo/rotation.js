// Signed angles are easier to read than jumps between 0 and 359 while dragging.
export const signedDegrees = (angle) => (((angle % 360) + 540) % 360) - 180
export function showDegrees(drag, degrees, [x, y]) {
  if (!drag.badge) {
    drag.badge = document.createElement('output')
    drag.badge.className = 'angle-badge'
    document.body.append(drag.badge)
  }
  drag.badge.textContent = Math.round(signedDegrees(degrees)) + '°'
  drag.badge.style.left = Math.max(6, Math.min(innerWidth - 70, x + 16)) + 'px'
  drag.badge.style.top = Math.max(6, Math.min(innerHeight - 38, y - 38)) + 'px'
}
