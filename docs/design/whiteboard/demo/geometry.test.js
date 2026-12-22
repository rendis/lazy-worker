import test from 'node:test'
import assert from 'node:assert/strict'
import { anchor, route, bendPoint, outline, arrowHeads, routeTween, elbowVertices, editElbow } from './geometry.js'

const rect = { id: 'r', type: 'shape', shape: 'rect', x: 0, y: 0, w: 100, h: 60 }
const oval = { id: 'e', type: 'shape', shape: 'ellipse', x: 200, y: 20, w: 80, h: 40 }
const near = (a, b) => assert.ok(Math.hypot(a[0] - b[0], a[1] - b[1]) < 1e-4, a + ' ≠ ' + b)

test('stored border attachments follow both targets after resize, rotate and axis crossing', () => {
  const shapes = [rect, oval]
  const arrow = {
    type: 'arrow',
    path: 'elbow',
    points: [
      [100, 30],
      [200, 40],
    ],
    radius: 0,
    start: anchor([101, 30], shapes, 2),
    end: anchor([199, 40], shapes, 2),
  }
  assert.equal(arrow.start.id, 'r')
  assert.equal(arrow.end.id, 'e')
  const moved = [
    { ...rect, x: 240000, y: -120000, w: 140, h: 80, angle: 90 },
    { ...oval, x: 100, y: 70, h: 100 },
  ]
  const points = route(JSON.parse(JSON.stringify(arrow)), moved)
  near(points[0], [240070, -119890])
  near(points.at(-1), [100, 120])
  assert.ok(points.every((p, i) => i === 0 || p[0] === points[i - 1][0] || p[1] === points[i - 1][1]))
  assert.ok(points[1][1] > points[0][1])
  assert.ok(points.at(-2)[0] < points.at(-1)[0])
})

test('notes attach along the visible paper including the fold and follow transforms', () => {
  const note = { id: 'note', type: 'note', x: 0, y: 0, w: 200, h: 200 }
  const target = { ...oval, x: 300, y: 80 }
  const scene = [note, target]
  assert.equal(anchor([200, 200], scene, 12), null)
  const start = anchor([185, 185], scene, 1)
  assert.equal(start.id, note.id)
  const end = anchor([300, 100], scene)
  const arrow = {
    path: 'elbow',
    points: [
      [185, 185],
      [300, 100],
    ],
    start,
    end,
  }
  near(route(arrow, scene)[0], [185, 185])
  const moved = { ...note, x: 10, y: 20, w: 100, h: 100, angle: 90 }
  near(route(arrow, [moved, target])[0], [18, 112])
  const reversed = {
    path: 'straight',
    points: [
      [300, 100],
      [194, 100],
    ],
    start: end,
    end: anchor([194, 100], scene),
  }
  near(route(reversed, scene).at(-1), [200, 100])
  near(route(reversed, [{ ...note, x: 35 }, target]).at(-1), [235, 100])
})

test('connectors follow text, emoji and image boxes but ignore drawing strokes', () => {
  for (const type of ['text', 'emoji', 'image']) {
    const box = { id: type, type, x: 0, y: 0, w: 100, h: 60 }
    const start = anchor([106, 30], [box])
    assert.equal(start.id, type)
    for (const path of ['straight', 'curve', 'elbow', 'free']) {
      const arrow = {
        path,
        points: [
          [106, 30],
          [240, 30],
        ],
        start,
      }
      near(route(arrow, [box])[0], [100, 30])
      near(route(arrow, [{ ...box, x: 20, w: 120 }])[0], [140, 30])
      near(
        route(
          {
            ...arrow,
            points: [
              [80, 108],
              [80, 240],
            ],
          },
          [{ ...box, x: 20, w: 120, angle: 90 }],
        )[0],
        [80, 90],
      )
    }
  }
  for (const type of ['pen', 'pencil', 'tape', 'highlight', 'arrow']) {
    assert.equal(
      anchor(
        [0, 0],
        [
          {
            type,
            points: [
              [0, 0],
              [100, 0],
            ],
          },
        ],
      ),
      null,
    )
  }
})

test('snap follows each visible outline, including the cut-away corners of rounded boxes', () => {
  assert.equal(anchor([0, 0], [{ ...rect, shape: 'round', radius: 20 }], 2), null)
  assert.equal(anchor([50, 30], [oval, rect], 2), null)
  for (const shape of ['rect', 'round', 'ellipse', 'diamond', 'triangle', 'star', 'line']) {
    const s = { ...rect, shape, angle: 26 }
    for (const p of outline(s)) {
      const ref = anchor(p, [s], 0.001)
      assert.ok(ref, shape)
      near(route({ points: [p, [20, 30]], start: ref }, [s])[0], p)
    }
  }
})

test('custom curve bend passes through the drag location and elbow rounding stays within its runs', () => {
  const a = {
    path: 'curve',
    points: [
      [0, 0],
      [100, 40],
    ],
    bend: [60, -70],
  }
  const curve = route(a, [])
  const bend = bendPoint(a, [])
  assert.ok(curve.some((p) => Math.hypot(p[0] - bend[0], p[1] - bend[1]) < 5))
  const elbow = route({ ...a, path: 'elbow', bend: [30, 20], radius: 0 }, [])
  assert.ok(elbow.some((p) => p[0] === 30 && p[1] === 20))
  const rounded = route({ ...a, path: 'elbow', bend: [30, 20], radius: 90 }, [])
  assert.ok(rounded.length > elbow.length)
  assert.ok(rounded.every(([x, y]) => x >= 0 && x <= 100 && y >= 0 && y <= 40))
})

test('free path preserves intermediate samples and short arrows have independent proportional tips', () => {
  const points = [
    [0, 0],
    [0.2, 0.1],
    [1, 0],
  ]
  const o = { path: 'free', points, width: 2, headStart: 'dot', headEnd: 'open' }
  assert.deepEqual(route(o, []), points)
  assert.deepEqual(route({ ...o, points: points.map((p) => [...p, 0.5, 320]) }, []), points)
  const [dot, open] = arrowHeads(o, [])
  assert.equal(dot.kind, 'dot')
  assert.ok(dot.radius < 0.2)
  near(open.points[1], points.at(-1))
  assert.ok(open.points.every(([x]) => x > 0))
  assert.deepEqual(
    arrowHeads(
      {
        ...o,
        points: [
          [0, 0],
          [0, 0],
        ],
      },
      [],
    ),
    [],
  )
})

test('direction reversal keeps routes and arrow wings outside both rectangles', () => {
  const b = { ...rect, id: 'b', x: 200, y: 120 }
  const ports = [
    [100, 30],
    [0, 30],
    [50, 0],
    [50, 60],
  ]
  for (const first of ports)
    for (const last of ports) {
      const points = [first, [last[0] + b.x, last[1] + b.y]]
      const start = anchor(points[0], [rect])
      const end = anchor(points[1], [b])
      for (const path of ['curve', 'straight', 'elbow']) {
        const arrow = { type: 'arrow', path, points, start, end, headStart: 'open', headEnd: 'filled' }
        for (const [x, y] of [
          [-180, 120],
          [-180, -120],
          [180, -120],
          [-180, 0],
          [0, -120],
          [0, 120],
          [180, 120],
          [180, 0],
          [125, 35],
          [60, -90],
          [110, 3],
          [80, 70],
        ]) {
          const shapes = [rect, { ...b, x, y }]
          const pts = route(arrow, shapes)
          const outside = ([px, py]) =>
            shapes.every(
              (s) => px <= s.x + 1e-6 || px >= s.x + s.w - 1e-6 || py <= s.y + 1e-6 || py >= s.y + s.h - 1e-6,
            )
          function check(line) {
            for (let i = 1; i < line.length; i++) {
              const [ax, ay] = line[i - 1],
                [bx, by] = line[i]
              for (let step = 0; step <= 32; step++) {
                const p = [ax + ((bx - ax) * step) / 32, ay + ((by - ay) * step) / 32]
                assert.ok(outside(p), path + ' to ' + [x, y] + ' hit ' + p)
              }
            }
          }
          check(pts)
          assert.equal(anchor(pts[0], shapes, 0.001)?.id, rect.id)
          assert.equal(anchor(pts.at(-1), shapes, 0.001)?.id, b.id)
          if (path === 'straight') assert.equal(pts.length, 2)
          else {
            near(pts[0], points[0])
            near(pts.at(-1), [x + last[0], y + last[1]])
          }
          const heads = arrowHeads(arrow, shapes, pts)
          assert.deepEqual(
            heads.map((h) => h.kind),
            ['open', 'filled'],
          )
          for (const head of heads) check(head.points)
          near(heads[0].points[1], pts[0])
          near(heads[1].points[1], pts.at(-1))
        }
        if (first !== ports[0] || last !== ports[2]) continue
        const back = route(arrow, [rect, b])
        near(back[0], points[0])
        near(back.at(-1), points[1])
      }
    }
})

test('the curve handle stays on a reversed connector and a clear drag remains editable', () => {
  const b = { ...rect, id: 'b', x: -180, y: 120 }
  const shapes = [rect, b]
  const arrow = {
    path: 'curve',
    points: [],
    start: anchor([100, 30], shapes),
    end: anchor([-130, 120], shapes),
    bend: [40, 95],
  }
  near(bendPoint(arrow, shapes), arrow.bend)
  const pts = route(arrow, shapes)
  near(pts[0], [100, 30])
  near(pts.at(-1), [-130, 120])
  assert.ok(pts.every(([x, y]) => x >= 100 || x <= 0 || y >= 60 || y <= 0))
})

test('only elbow connectors use the corner radius', () => {
  for (const path of ['straight', 'curve', 'free', 'elbow']) {
    const at = (radius) =>
      route(
        {
          type: 'arrow',
          path,
          radius,
          points: [
            [10, 10],
            [22, 33],
            [260, 130],
          ],
        },
        [],
      )
    if (path === 'elbow') {
      assert.notDeepEqual(at(0), at(35))
      near(at(0)[0], at(35)[0])
      near(at(0).at(-1), at(35).at(-1))
    } else assert.deepEqual(at(0), at(35))
  }
})

test('route changes interpolate free samples and keep both ends fixed', () => {
  const points = [
    [0, 0],
    [25, 50],
    [60, 10],
    [120, 80],
  ]
  for (const path of ['straight', 'elbow', 'curve']) {
    const tween = routeTween(route({ path: 'free', points }, []), route({ path, points }, []))
    for (const t of [0, 0.25, 0.5, 0.75, 1]) {
      near(tween(t)[0], points[0])
      near(tween(t).at(-1), points.at(-1))
    }
    assert.notDeepEqual(tween(0), tween(0.5))
    assert.notDeepEqual(tween(0.5), tween(1))
  }
})
test('orthogonal alignment approaches the neighbor smoothly before collapsing', () => {
  const o = {
    path: 'elbow',
    points: [
      [0, 0],
      [100, 0],
    ],
    elbowPoints: [
      [0, 0],
      [0, 30],
      [100, 30],
      [100, 0],
    ],
  }
  let prev = 30
  for (let i = 0; i <= 30; i++) {
    const path = elbowVertices(editElbow(o, [], 'run-1', [0, -i], 1), [])
    const y = path[1][1]
    assert.ok(y <= prev && prev - y < 3)
    prev = y
  }
  assert.equal(prev, 0)
})

test('same-side curve follows the handle without turning back at a slightly off-center ellipse', () => {
  for (const angle of [0, 90, 180, 270]) {
    const turn = ([x, y]) =>
      [
        [x, y],
        [-y, x],
        [-x, -y],
        [y, -x],
      ][angle / 90]
    const rotateShape = (s) => {
      const [x, y] = turn([s.x + s.w / 2, s.y + s.h / 2])
      return { ...s, x: x - s.w / 2, y: y - s.h / 2, angle }
    }
    const shapes = [
      rotateShape({ ...rect, x: 109, y: 18, w: 240, h: 165 }),
      rotateShape({ ...oval, x: 91, y: 272, w: 238, h: 145 }),
    ]
    const points = [turn([91, 344]), turn([109, 82])]
    for (const x of [60, 30, 12, 0, -50, -200]) {
      const bend = turn([x, 216])
      const o = { path: 'curve', points, bend, start: anchor(points[0], shapes), end: anchor(points[1], shapes) }
      near(bendPoint(o, shapes), bend)
      const line = route(o, shapes).map(
        ([u, v]) =>
          [
            [u, v],
            [v, -u],
            [-u, -v],
            [-v, u],
          ][angle / 90],
      )
      const i = line.findIndex((p) => Math.abs(p[0] - x) < 1e-6 && Math.abs(p[1] - 216) < 1e-6)
      assert.ok(i > 0 && i < line.length - 1)
      for (let j = 1; j < line.length; j++) {
        assert.ok(line[j][1] < line[j - 1][1])
        assert.ok(j <= i ? line[j][0] < line[j - 1][0] : line[j][0] > line[j - 1][0])
      }
    }
    for (const x of [91, 109, 150, 300]) {
      const bend = turn([x, 216])
      const o = { path: 'curve', points, bend, start: anchor(points[0], shapes), end: anchor(points[1], shapes) }
      near(bendPoint(o, shapes), bend)
      assert.ok(route(o, shapes).some(([u, v]) => Math.hypot(u - bend[0], v - bend[1]) < 1e-6))
    }
  }
})

test('dragging inward across both same-side anchors keeps the bend in the gap', () => {
  const shapes = [
    { ...rect, x: 129, y: 54, w: 240, h: 165 },
    { ...oval, x: 92, y: 301, w: 239, h: 177 },
  ]
  const arrow = {
    path: 'curve',
    start: anchor([129, 117], shapes),
    end: anchor([92, 390], shapes),
    headStart: 'open',
    headEnd: 'filled',
  }
  const end = route(arrow, shapes).at(-1)
  for (const y of [117, 219, 227, 263, 293, 301, 390]) {
    for (const x of [12, 68, 92, 100, 105, 129, 150, 300, 150, 100, 12]) {
      const o = { ...arrow, bend: [x, y] }
      const handle = bendPoint(o, shapes)
      near(handle, [x, Math.max(227, Math.min(y, 293))])
      const line = route(o, shapes)
      assert.ok(line.some(([u, v]) => Math.hypot(u - handle[0], v - handle[1]) < 1e-6))
      near(line[0], [129, 117])
      near(line.at(-1), end)
      for (const [u, v] of [...line, ...arrowHeads(o, shapes, line).flatMap((head) => head.points)]) {
        assert.ok(u <= 129 || v >= 219)
        assert.ok(((u - 211.5) / 119.5) ** 2 + ((v - 389.5) / 88.5) ** 2 >= 1 - 1e-8)
      }
      for (let i = 1; i < line.length; i++) assert.ok(line[i][1] > line[i - 1][1])
    }
  }
})
