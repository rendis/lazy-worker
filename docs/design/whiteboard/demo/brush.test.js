import assert from 'node:assert/strict'
import test from 'node:test'
import { inkOutline, recognize } from './brush.js'

const rectangle = [
  [0, 0],
  [80, 0],
  [80, 30],
  [0, 30],
  [0, 0],
]
const triangle = [
  [0, 60],
  [40, 0],
  [80, 60],
  [0, 60],
]
const diamond = [
  [40, 0],
  [80, 30],
  [40, 60],
  [0, 30],
  [40, 0],
]
const ellipse = Array.from({ length: 61 }, (_, i) => [
  40 * Math.cos((i * Math.PI) / 30),
  20 * Math.sin((i * Math.PI) / 30),
])
const scratch = [
  [0, 0],
  [50, 4],
  [3, 6],
  [48, 9],
  [1, 11],
  [49, 13],
]

test('shape recognition works in distant board coordinates, in either direction', () => {
  for (const [kind, ring] of [
    ['triangle', triangle],
    ['rect', rectangle],
    ['diamond', diamond],
    ['ellipse', ellipse],
  ]) {
    assert.equal(recognize(ring), kind)
    assert.equal(recognize(ring.map(([x, y]) => [x - 300000, y + 500000]).reverse()), kind)
  }
})

test('open curves and zigzags stay free ink', () => {
  assert.equal(recognize(ellipse.slice(0, 43)), null)
  assert.equal(recognize(scratch), null)
})

test('fast pencil strokes retain visible width up to the release point', () => {
  for (const n of [3, 10, 80]) {
    for (const direction of [-1, 1]) {
      const points = Array.from({ length: n }, (_, i) => [(direction * 400 * i) / (n - 1), 0, 0, i * 8])
      const path = inkOutline(points, 2, { type: 'pencil', stability: 0.4 })
      // Inspect actual endpoints of the quadratic segments, not their control points.
      const vertices = [...path.matchAll(/Q\S+ \S+ (\S+) (\S+)/g)].map(([, x, y]) => [+x * direction, +y])
      assert.equal(Math.max(...vertices.map(([x]) => x)), 400)
      const tip = vertices.filter(([x]) => x >= 399.5).map(([, y]) => y)
      assert.ok(Math.max(...tip) - Math.min(...tip) >= 1, 'graphite faded before release')
    }
  }
})

test('a hand-drawn square with a slanted top remains rectangular across mouse sample densities', () => {
  const corners = [
    [13, 28],
    [50, 21],
    [95, 11],
    [108, 12],
    [115, 87],
    [68, 86],
    [21, 90],
    [15, 26],
  ]
  for (const steps of [1, 3, 10, 35]) {
    const path = corners
      .slice(1)
      .flatMap(([x, y], i) =>
        Array.from({ length: steps }, (_, j) => [
          corners[i][0] + ((x - corners[i][0]) * j) / steps,
          corners[i][1] + ((y - corners[i][1]) * j) / steps,
        ]),
      )
    path.push(corners.at(-1))
    assert.equal(recognize(path), 'rect')
    assert.equal(recognize(path.reverse()), 'rect')
  }
})
test('recognition uses the full contour even with a repeated side and distant endpoints', () => {
  const path = [
    [54, 50],
    [55, 145],
    [62, 162],
    [204, 160],
    [206, 20],
    [160, 31],
    [92, 29],
    [35, 31],
    [42, 161],
    [68, 165],
  ]
  assert.equal(recognize(path), 'rect')
  assert.equal(recognize([...path].reverse()), 'rect')
  assert.equal(
    recognize([
      [5, 10],
      [70, 10],
      [70, 90],
      [5, 90],
    ]),
    null,
  )
})
