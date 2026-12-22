import { client, raster } from './drawing.js'
import { example } from './example.js'
import { transform } from './selection.js'

export async function checkCrop(editor, assert) {
  const doc = example()
  const text = doc.objects.find((o) => o.type === 'text')
  const mark = (id, x, y) => ({ id, type: 'pen', color: '#d52e36', width: 6, points: [[x, y]] })
  doc.objects = [
    mark('top', 105, 103),
    { ...text, x: 135, y: 105, w: 130, h: 50, text: 'Texto' },
    mark('bottom', 295, 157),
  ]
  doc.viewport = { x: 40, y: -31, zoom: 2 }
  editor.reset(doc)
  editor.use('select')
  editor.styles.select.free = false
  editor.down(client([80, 90], editor.v))
  editor.move(client([340, 195], editor.v))
  editor.up()
  const frame = editor.selectionFrame
  assert(editor.selected.length === 3 && frame.w === 196 && frame.h === 60, 'tight selection after loose lasso')
  for (const angle of [0, 90]) {
    if (angle) {
      editor.commit(transform(editor.objects, frame, frame, angle))
      editor.select(editor.objects)
      editor.groupAngle = angle
      editor.paint()
    }
    const image = await createImageBitmap(await raster(editor.doc, editor.selectionFrame, 2))
    assert(image.width === 392 && image.height === 120, 'selection PNG size at ' + angle)
    const canvas = document.createElement('canvas')
    canvas.width = image.width
    canvas.height = image.height
    const ctx = canvas.getContext('2d')
    ctx.drawImage(image, 0, 0)
    const pixel = (x, y) => ctx.getImageData(x * 2, y * 2, 1, 1).data
    assert(pixel(3, 1)[1] < 100 && pixel(193, 59)[1] < 100, 'missing corner strokes at ' + angle)
    const label = ctx.getImageData(66, 10, 260, 100).data
    assert(
      label.some((value, i) => i % 4 === 0 && value < 100),
      'missing text at ' + angle,
    )
    const dot = angle ? pixel(18, 40) : pixel(8, 10)
    assert(dot[0] < 245 && dot[3] === 255, 'misaligned paper at ' + angle)
  }
}
