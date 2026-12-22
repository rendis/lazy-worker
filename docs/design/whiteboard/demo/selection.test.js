import { test } from 'node:test'
import assert from 'node:assert/strict'
import { bounds, erase, hit, lasso, transform } from './selection.js'

const stroke = (points, extra = {}) => ({ type: 'pen', id: 'ink', width: 2, points, ...extra })
const note = { type: 'note', id: 'note', x: 0, y: 0, w: 50, h: 20 }
const near = (actual, expected) =>
  assert.ok(Math.abs(actual - expected) < 1e-6, `${actual} differs from ${expected}`)

test('hit respects layer order, rotated boxes, real outlines, single dots and locks', () => {
  const ink = stroke([
    [0, 0],
    [100, 0],
  ])
  const locked = { ...note, angle: 90, locked: true }
  assert.equal(hit([ink, locked], [25, 0]), locked)
  assert.equal(hit([ink, locked], [2, 0]), ink)
  assert.equal(hit([stroke([[50, 0]])], [53, 0], 1), null)
  const diamond = { ...note, type: 'shape', shape: 'diamond', angle: 0 }
  assert.equal(hit([diamond], [1, 1]), null)
  assert.equal(hit([diamond], [25, 2]), diamond)
  const b = bounds([locked])
  near(b.x, 15)
  near(b.y, -15)
  near(b.w, 20)
  near(b.h, 50)
  assert.equal(bounds([]), null)
})

test('free lasso respects concavity, crossing segments and stroke width', () => {
  const polygon = [
    [0, 0],
    [100, 0],
    [100, 100],
    [60, 100],
    [60, 30],
    [40, 30],
    [40, 100],
    [0, 100],
  ]
  const target = stroke([
    [10, 60],
    [30, 70],
  ])
  const neighbor = stroke([
    [48, 60],
    [52, 60],
  ])
  const bridge = stroke([
    [20, 80],
    [80, 80],
  ])
  const grazing = stroke(
    [
      [1, 10],
      [1, 90],
    ],
    { width: 4 },
  )
  assert.deepEqual(lasso([target, neighbor, bridge, grazing], polygon), [target])
})

test('mixed transforms preserve sample metadata, bend, lock and originals far from the origin', () => {
  const x = -2600000,
    y = 3200000
  const ink = stroke([
    [x, y, 0.3, 10],
    [x + 20, y + 10, 0.7, 70],
  ])
  const arrow = { ...ink, type: 'arrow', bend: [x + 10, y + 5], id: 'arrow' }
  const card = { ...note, x, y, w: 20, h: 10, angle: 15 }
  const locked = { ...card, id: 'private', locked: true }
  const scene = [ink, arrow, card, locked],
    original = structuredClone(scene)
  const next = transform(scene, { x, y, w: 20, h: 10 }, { x: 100, y: 200, w: 40, h: 20 }, 90)
  assert.deepEqual(next[0].points, [
    [130, 190, 0.3, 10],
    [110, 230, 0.7, 70],
  ])
  assert.deepEqual(next[1].bend, [120, 210])
  assert.deepEqual(next[2], { ...card, x: 100, y: 200, w: 40, h: 20, angle: 105 })
  assert.equal(next[3], locked)
  assert.deepEqual(scene, original)
})

test('stroke eraser follows a continuous sweep across different inks and dots', () => {
  const ink = stroke([
    [0, 0],
    [1000, 0],
  ])
  const locked = { ...ink, locked: true, id: 'locked' }
  const other = { ...ink, type: 'highlight', id: 'highlight' }
  const dot = stroke([[400, 0]], { id: 'dot' })
  const next = erase(
    [locked, ink, other, dot],
    [
      [400, -500],
      [400, 500],
    ],
    4,
  )
  assert.deepEqual(next, [locked])
  assert.equal(erase([ink], [[400, 100]], 2)[0], ink)
})

test('arrow queries use current shape anchors and include end decorations', () => {
  const shape = { ...note, type: 'shape', shape: 'rect', x: 1000, y: 1000 }
  const arrow = {
    id: 'arrow',
    type: 'arrow',
    points: [
      [0, 0],
      [1100, 1010],
    ],
    width: 3,
    start: { id: shape.id, edge: 1, t: 0.5 },
    headEnd: 'filled',
  }
  const scene = [shape, arrow]
  assert.equal(hit(scene, [1075, 1010]), arrow)
  assert.equal(hit(scene, [50, 50]), null)
  assert.ok(bounds([arrow], scene).x >= 1048)
  assert.equal(hit(scene, [1091, 1013]), arrow)
})

test('diagonal tape square caps are included in selection and export bounds', () => {
  const tape = stroke(
    [
      [0, 0],
      [20, 20],
    ],
    { type: 'tape', width: 10 },
  )
  const ext = 5 * Math.sqrt(2)
  near(bounds([tape]).x, -ext)
  near(bounds([tape]).w, 20 + 2 * ext)
  assert.equal(hit([tape], [-6.8, 0]), tape)
})

test('the eraser protects diagram objects, notes and text underneath the ink', () => {
  const objects = ['shape', 'arrow', 'note', 'image', 'text'].map((type) => ({ ...note, type }))
  assert.deepEqual(erase(objects, [[20, 1]], 2), objects)
})

test('partial erasing preserves sample data, layer order, locks and straight bands', () => {
  const ink = stroke([
    [0, 0, 0.2, 0],
    [100, 0, 0.8, 100],
  ])
  const locked = { ...ink, id: 'locked', locked: true }
  const cut = erase(
    [note, ink, locked],
    [
      [50, -60],
      [50, 60],
    ],
    4,
    true,
  )
  assert.deepEqual(
    cut.map((o) => o.type),
    ['note', 'pen', 'pen', 'pen'],
  )
  assert.equal(cut[0], note)
  assert.equal(cut[3], locked)
  assert.equal(cut[1].id, ink.id)
  assert.notEqual(cut[2].id, ink.id)
  near(cut[1].points.at(-1)[0], 45)
  near(cut[1].points.at(-1)[2], 0.47)
  near(cut[2].points[0][3], 55)
  assert.equal(hit(cut.slice(1, 3), [50, 0]), null)
  for (const type of ['highlight', 'tape']) {
    const band = stroke(
      [
        [0, 0],
        [50, 100],
        [100, 0],
      ],
      { type, straight: true, width: 12 },
    )
    const fragments = erase([band], [[50, 0]], 4, true)
    assert.equal(fragments.length, 2)
    assert.equal(hit(fragments, [50, 0]), null)
    assert.ok(fragments.every((o) => o.straight && o.points.every((p) => p[1] === 0)))
  }
  assert.deepEqual(erase([stroke([[1, 2]])], [[1, 2]], 2, true), [])
  assert.equal(erase([ink], [[90, 20]], 1, true)[0], ink)
})
