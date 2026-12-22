import test from 'node:test'
import assert from 'node:assert/strict'
import { position } from './placement.js'

const view = { x: 0, y: 0, width: 1024, height: 720 }
const box = (x, y, width, height) => ({ x, y, width, height })
function clear(rect, others) {
  for (const b of others)
    assert.ok(
      rect.x + rect.width <= b.x ||
        rect.x >= b.x + b.width ||
        rect.y + rect.height <= b.y ||
        rect.y >= b.y + b.height,
    )
}

test('selection and writing bars avoid the selection, nearby text and fixed controls', () => {
  const target = box(320, 160, 350, 230)
  const others = [box(270, 20, 560, 130), box(270, 600, 560, 100)]
  for (const width of [345, 740]) {
    const [x, y] = position(view, width, 96, others, target)
    assert.ok(x >= 8 && x + width <= 1016 && y >= 390 && y + 96 <= 712)
    clear(box(x, y, width, 96), [target, ...others])
  }
})
test('automatic inserts prefer the center when free, then avoid prior inserts inside the floating frame', () => {
  const frame = box(230, 160, 540, 380)
  const others = []
  for (let i = 0; i < 4; i++) {
    const [x, y] = position(frame, 110, 90, others)
    if (!i) assert.deepEqual([x, y], [445, 305])
    assert.ok(x >= 238 && y >= 168 && x + 110 <= 762 && y + 90 <= 532)
    clear(box(x, y, 110, 90), others)
    others.push(box(x, y, 110, 90))
  }
})
