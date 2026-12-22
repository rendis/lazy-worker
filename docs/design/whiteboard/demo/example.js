import { defaults, uid } from './editor.js'
import { anchor } from './geometry.js'

export function example() {
  const style = defaults(),
    objects = []
  function add(type, data) {
    const o = { ...style[type], id: uid(), type, ...data }
    objects.push(o)
    return o
  }
  for (let i = 0; i < 4; i++) {
    const type = i < 2 ? 'pen' : 'pencil'
    const points = Array.from({ length: 94 }, (_, j) => [
      45 + j * 2.25,
      80 + i * 65 + 25 * Math.sin(j / 17),
      0,
      5 * j,
    ])
    add(type, { points, width: [1, 2.3, 1.4, 4][i] })
  }
  add('note', { x: 40, y: 345, w: 180, h: 160, angle: 0, text: 'Nota' })
  add('arrow', {
    path: 'elbow',
    points: [
      [368, 80],
      [625, 188],
    ],
    bend: [625, 80],
  })
  add('arrow', {
    points: [
      [368, 253],
      [638, 312],
    ],
  })
  add('highlight', {
    points: [
      [370, 397],
      [645, 397],
    ],
  })
  add('text', { x: 358, y: 440, w: 280, h: 50, text: 'Texto de prueba', angle: 0 })
  add('shape', { shape: 'rect', x: 770, y: 50, w: 216, h: 148, angle: 0, text: 'Respuesta', align: 'center' })
  add('tape', {
    points: [
      [827, 124],
      [928, 124],
    ],
  })
  add('shape', { shape: 'ellipse', x: 734, y: 297, w: 215, h: 143, angle: 0, text: 'Ejemplo', align: 'center' })
  const points = [
    [986, 164],
    [949, 369],
  ]
  add('arrow', { points, path: 'elbow', start: anchor(points[0], objects), end: anchor(points[1], objects) })
  return {
    objects,
    name: 'Prueba de pizarra',
    paper: { pattern: 'dots', color: '#ffffff' },
    viewport: { x: 0, y: 0, zoom: 1 },
  }
}
