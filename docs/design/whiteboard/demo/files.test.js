import test, { after } from 'node:test'
import assert from 'node:assert/strict'
import { createServer } from 'vite'
import { fileURLToPath } from 'node:url'

const server = await createServer({
  root: fileURLToPath(new URL('.', import.meta.url)),
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false },
})
after(() => server.close())
const { validate, validateMedia } = await server.ssrLoadModule('/files.js')

const png =
  'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAObaIXsAAAAASUVORK5CYII='
const gif = 'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw=='
const board = () => ({
  name: 'Una idea',
  paper: { pattern: 'dots', color: '#faf9f5' },
  viewport: { x: -20000000, y: 20, zoom: 0.00001 },
  objects: [
    { id: 'first', type: 'shape', shape: 'rect', x: 0, y: 0, w: 120, h: 80, fill: '#113344', text: 'Plan' },
    {
      id: 'next',
      type: 'arrow',
      points: [
        [-1000, 0],
        [5, 0],
      ],
      end: { id: 'first', edge: 0, t: 0.4 },
    },
    {
      id: 'stroke',
      type: 'pen',
      points: [
        [2, 2, 0.5, 99],
        [8, 2, 0.5, 104],
      ],
    },
    { id: 'picture', type: 'image', x: 10, y: 10, w: 10, h: 10, src: png },
  ],
})

test('accepts the JSON representation of editable ink, anchored shapes and raster assets', () => {
  const doc = board()
  assert.deepEqual(validate(JSON.parse(JSON.stringify(doc))), doc)
  for (const src of [png, gif]) assert.deepEqual(validateMedia(src), { width: 1, height: 1 })
})

test('rejects malformed documents and unsafe or unbounded fields before loading', () => {
  for (const change of [
    (d) => d.objects.push(d.objects[0]),
    (d) => (d.objects[0].text = 42),
    (d) => (d.objects[0].fill = 'url(https://example.org)'),
    (d) => (d.objects[0].groupId = {}),
    (d) => (d.objects[0].link = 'https://example.org'),
    (d) => (d.viewport.x = Infinity),
    (d) => (d.objects[2].points = [[1, null]]),
    (d) => (d.objects[1].end.t = 50),
    (d) => (d.objects[0].borderDash = 'other'),
    (d) => (d.objects[0].borderWidth = -1),
    (d) => (d.objects[0].borderWidth = 5),
    (d) => (d.objects[0].borderColor = 'url(file)'),
    (d) => (d.objects[0].onclick = 'x'),
    (d) => (d.objects[0].meta = { unexpected: true }),
    (d) => (d.paper.color = 'url(file)'),
    (d) => (d.objects[2].points = new Array(500001)),
  ]) {
    const doc = board()
    change(doc)
    assert.throws(() => validate(doc))
  }
})

test('rejects external and unsupported pictures and giant dimensions in real GIF bytes', () => {
  const bytes = Buffer.from(gif.split(',')[1], 'base64')
  bytes.writeUInt16LE(65535, 6)
  for (const src of [
    'https://example.org/a.png',
    'data:image/svg+xml;base64,PHN2Zy8+',
    png.replace('png', 'gif'),
    gif.slice(0, -4),
    'data:image/gif;base64,' + bytes.toString('base64'),
  ]) {
    assert.throws(() => validateMedia(src))
  }
})

test('legacy labels reopen as ordinary editable text with formatting and content intact', () => {
  const doc = board()
  const old = { ...doc.objects[0], type: 'equation', text: '12 × 9 =', bold: true }
  doc.objects = [old]
  assert.deepEqual(validate(doc).objects, [{ ...old, type: 'text' }])
})
