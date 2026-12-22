import { checkCrop } from './crop-check.js'
import { recognizeText } from './handwriting.js'
import { checkClipboard } from './clipboard-check.js'
import { checkDrop } from './drop-check.js'
// Run in a disposable WebKit document only. Use the actual drawing modules and the actual SVG.
import { Editor } from './editor.js'
import { example } from './example.js'
import { client, world, raster } from './drawing.js'
import { bounds } from './selection.js'
import { validate, serialize, importBoard } from './files.js'
import { anchor, route, elbowVertices } from './geometry.js'

import { extras, snapRuler } from './extras.js'
import { contrast } from './contrast.js'
import { edit, lettering } from './writing.js'

export async function check(darkMode = false, ocrMode = false) {
  const assert = (value, reason) => {
    if (!value) throw Error(reason)
  }
  if (darkMode) assert(matchMedia('(prefers-color-scheme: dark)').matches, 'dark theme unavailable')
  checkToolbar()
  if (ocrMode) {
    const letters = [
      [0, 0, 0, 80],
      [50, 0, 50, 80],
      [0, 40, 50, 40],
      [80, 0, 80, 80],
      [80, 0, 135, 0],
      [80, 40, 130, 40],
      [80, 80, 135, 80],
      [165, 0, 165, 80],
      [165, 80, 215, 80],
      [245, 0, 245, 80],
      [245, 80, 295, 80],
      [325, 0, 325, 80],
      [325, 0, 380, 0],
      [380, 0, 380, 80],
      [380, 80, 325, 80],
    ].map(([x, y, u, v]) => ({
      type: 'pen',
      points: [
        [x, y],
        [u, v],
      ],
      width: 2.4,
    }))
    const actual = await recognizeText(letters)
    assert(actual === 'HELLO', 'Local block letters read as ' + actual)
  }
  checkScroll()
  await checkTrail()
  await checkClipboard()
  await checkDrop()
  const root = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
  root.setAttribute('width', '1200')
  root.setAttribute('height', '750')
  document.body.replaceChildren(root)
  const editor = new Editor(root, {
    changed() {},
    write() {
      throw Error('Unexpected text edit')
    },
  })
  const gesture = (...pts) => {
    editor.down(pts[0])
    for (const p of pts.slice(1)) editor.move(p)
    editor.up()
  }
  editor.reset(example())
  const dragLabel = editor.objects.find((o) => o.type === 'text')
  editor.use('text')
  editor.select([dragLabel])
  const border = () => editor.layer.querySelector('[data-text-border]')
  assert(!border(), 'legacy text without border')
  editor.patch({ borderWidth: 2.5, borderColor: '#1674ce' })
  assert(
    border()?.getAttribute('stroke') === '#1674ce' && border().getAttribute('stroke-width') === '2.5',
    'text border',
  )
  for (const [borderDash, pattern] of [
    ['dash', '10 7.5'],
    ['solid', 'none'],
    ['dot', '0.01 6'],
  ]) {
    editor.patch({ borderDash })
    assert(border().getAttribute('stroke-dasharray') === pattern, 'text border ' + borderDash)
  }
  editor.patch({ borderWidth: 0 })
  assert(!border(), 'remove text border')
  editor.undo()
  assert(border()?.getAttribute('stroke') === '#1674ce', 'undo border removal')
  const bordered = (await importBoard(serialize(editor.doc))).objects.find((o) => o.id === dragLabel.id)
  assert(
    bordered.borderWidth === 2.5 &&
      bordered.borderColor === '#1674ce' &&
      bordered.borderDash === 'dot' &&
      bordered.text === dragLabel.text &&
      bordered.w === dragLabel.w &&
      bordered.fill === dragLabel.fill,
    'reopen text border',
  )
  for (let i = 0; i < 4; i++) editor.undo()
  editor.select([dragLabel])
  editor.paint()
  gesture([dragLabel.x + 8, dragLabel.y + 8], [dragLabel.x + 75, dragLabel.y + 30])
  assert(
    editor.tool === 'text' &&
      editor.selected[0].x === dragLabel.x + 67 &&
      editor.selected[0].y === dragLabel.y + 22,
    'move selected text without editing',
  )
  editor.undo()
  assert(editor.objects.find((o) => o.id === dragLabel.id).x === dragLabel.x, 'undo text move')
  const note = editor.objects.find((o) => o.type === 'note')
  const point = [note.x + 30, note.y + 30]
  for (const tool of ['note', 'select']) {
    editor.use(tool)
    editor.select([note])
    editor.down(point, null, false, false, tool === 'select' ? note : null)
    editor.move([point[0] + 60, point[1] + 10])
    editor.up()
    assert(
      editor.tool === tool && editor.selected[0].x === note.x + 60 && editor.selected[0].y === note.y + 10,
      'move note ' + tool,
    )
    editor.undo()
  }
  edit(
    note,
    editor.v,
    () => {},
    () => {},
  )
  const noteField = document.querySelector('.wb-edit-note')
  assert(
    document.activeElement === noteField && getComputedStyle(noteField).outlineStyle === 'none',
    'borderless note edit',
  )
  noteField.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
  editor.use('pan')
  gesture(point, [point[0] + 2, point[1]])
  assert(editor.tool === 'pan' && editor.selected[0] === note && !editor.v.x, 'hand click')
  gesture([320, 640], [360, 640])
  assert(editor.tool === 'pan' && editor.v.x === 40 && editor.selected[0] === note, 'hand leaves selection')
  gesture([point[0] + 40, point[1]], [point[0] + 60, point[1]])
  assert(editor.tool === 'pan' && editor.v.x === 40 && editor.selected[0].x === note.x + 20, 'hand re-entry')
  editor.undo()
  editor.v.x = 0
  editor.use('pan')
  gesture(point, [point[0] + 40, point[1]])
  assert(editor.tool === 'pan' && !editor.selected.length && editor.v.x === 40, 'hand drag on note')
  gesture([point[0] + 40, point[1]], point, [point[0] + 40, point[1]])
  assert(editor.tool === 'pan' && !editor.selected.length, 'hand drag return')
  editor.down([point[0] + 40, point[1]], null, true)
  editor.up()
  assert(editor.tool === 'pan' && !editor.selected.length, 'temporary pan')
  editor.styles.pan.clickSelect = false
  gesture([point[0] + 40, point[1]])
  assert(editor.tool === 'pan' && !editor.selected.length, 'hand option off')
  editor.styles.pan.clickSelect = true
  editor.reset()
  editor.insert([note, { ...note, id: 'second-note', x: 400 }])
  editor.use('arrow')
  gesture([225, 405], [396, 405])
  const noteArrow = editor.objects.at(-1)
  assert(noteArrow.start?.id === note.id && noteArrow.end?.id === 'second-note', 'link notes')
  editor.use('select')
  gesture(point, [point[0] + 30, point[1]])
  const linked = await importBoard(serialize(editor.doc))
  const path = route(linked.objects.at(-1), linked.objects)
  assert(path[0][0] === 250 && path.at(-1)[0] === 400, 'moved note anchor after reopen')
  editor.reset()
  const emoji = { id: 'face', type: 'emoji', glyph: '😀', x: 40, y: 40, w: 72, h: 72, angle: 0 }
  const imageCanvas = document.createElement('canvas')
  imageCanvas.getContext('2d').fillRect(0, 0, 40, 40)
  for (const item of [emoji, { type: 'image', id: 'photo', src: imageCanvas.toDataURL() }]) {
    editor.reset()
    editor.insert([
      { ...dragLabel, x: 50, y: 60, w: 160, h: 40 },
      { ...item, x: 350, y: 40, w: 80, h: 80, angle: 0 },
    ])
    editor.use('arrow')
    editor.hoverArrow([215, 80])
    const frameFor = (end) => root.querySelector('.anchor-hint[data-end="' + end + '"][opacity="1"] polygon')
    assert(frameFor('start')?.points.length === 4 && !frameFor('end'), 'text anchor frame')
    editor.down([215, 80])
    editor.move([345, 80])
    assert(frameFor('start') && frameFor('end')?.points.length === 4, 'both frames ' + item.type)
    editor.up()
    assert(!frameFor('start') && !frameFor('end'), 'clear anchor frames')
    editor.use('select')
    gesture([390, 80], [440, 80])
    const reopened = await importBoard(serialize(editor.doc))
    const arrow = reopened.objects.at(-1)
    const ends = route(arrow, reopened.objects)
    assert(
      arrow.start?.id === dragLabel.id &&
        arrow.end?.id === item.id &&
        ends[0][0] === 210 &&
        ends.at(-1)[0] === 400,
      'reopen linked ' + item.type,
    )
  }
  editor.reset()
  editor.insert([emoji])
  gesture([70, 70], [90, 80])
  assert(editor.objects[0].x === 60 && editor.objects[0].y === 50, 'move emoji')
  editor.down([132, 122], 'corner2')
  editor.move([204, 194])
  editor.up()
  assert(editor.objects[0].w === 144 && editor.layer.querySelector('text').textContent === '😀', 'resize emoji')
  validate(editor.doc)
  editor.reset()
  editor.use('shape')
  assert(editor.styles.shape.shape === 'rect', 'default rectangle')
  editor.styles.shape.shape = 'round'
  gesture([100, 100], [400, 260])
  const box = editor.objects[0]
  assert(box.shape === 'round' && box.fillOpacity === 0.1, 'rounded shape setup')
  gesture([140, 140], [142, 141])
  assert(editor.tool === 'shape' && editor.selected[0] === box && editor.objects.length === 1, 'shape click')
  gesture([140, 140], [212, 223])
  assert(
    editor.tool === 'shape' &&
      editor.objects.length === 1 &&
      editor.objects[0].x === 172 &&
      editor.objects[0].y === 183,
    'drag selected shape',
  )
  editor.undo()
  gesture([140, 140], [212, 223])
  assert(editor.objects.length === 2 && editor.objects[0] === box && editor.objects[1].w === 72, 'draw over shape')
  editor.undo()
  gesture([103, 300], [398, 390])
  assert(editor.objects[1].x === box.x && editor.objects[1].w === box.w, 'automatic edge alignment')
  editor.undo()
  const motionAllowed = !matchMedia('(prefers-reduced-motion: reduce)').matches
  editor.select([box])
  editor.patch({ shape: 'rect', filled: false })
  const changedRect = editor.layer.querySelector('rect')
  if (motionAllowed)
    assert(changedRect.getAnimations().filter((a) => a.id === 'geometry-change').length === 2, 'shape motion')
  assert(changedRect.getAttribute('fill') === 'none', 'clear fill')
  editor.undo()
  assert(editor.objects[0].filled && editor.objects[0].shape === 'round', 'undo fill')
  const hex = (rgb) =>
    '#' +
    rgb
      .match(/\d+/g)
      .slice(0, 3)
      .map((n) => Number(n).toString(16).padStart(2, '0'))
      .join('')
  for (const textColor of ['#292923', '#ffffff']) {
    edit(
      { ...box, text: 'Contraste', textColor },
      editor.v,
      () => {},
      () => {},
    )
    const field = document.querySelector('.wb-write-field')
    const style = getComputedStyle(field)
    assert(style.backgroundColor === 'rgba(0, 0, 0, 0)' && style.outlineStyle === 'none', 'shape editor surface')
    assert(contrast(hex(style.color), '#e9e9e9') >= 4.5, 'unreadable text field')
    field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
  }
  for (const modifier of ['ctrlKey', 'metaKey']) {
    let canceled = false
    edit(
      box,
      editor.v,
      () => {
        throw Error('unexpected commit')
      },
      () => {
        canceled = true
      },
      null,
      '#333333',
    )
    const field = document.querySelector('.wb-write-field')
    assert(contrast(hex(getComputedStyle(field).color), '#333333') >= 4.5, 'dark shape text')
    field.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', [modifier]: true }))
    assert(canceled && !field.isConnected, 'cancel label edit')
  }
  let label
  edit(
    box,
    editor.v,
    (o) => {
      label = o.text
    },
    () => {},
  )
  const editField = document.querySelector('.wb-write-field')
  editField.value = 'Label'
  root.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true }))
  assert(label === 'Label' && !editField.isConnected, 'outside commit')
  const api = { zoom: () => 1, toast() {} }
  extras('ruler', api)
  const ruler = document.querySelector('.wx-ruler')
  const rect = ruler.getBoundingClientRect()
  assert(
    document.elementFromPoint(rect.left + 38, rect.top + 15).closest('.wx-ruler') === ruler,
    'ruler body passes through',
  )
  for (const target of ruler.querySelectorAll('button,input')) {
    assert(target.offsetHeight >= 32 && target.offsetWidth >= 32, 'undersized ruler control')
  }
  for (const y of [rect.top, rect.bottom]) {
    const guide = snapRuler([rect.left + 25, y - 8])
    assert(guide && guide([rect.left + 100, y + 30])[1] === y, 'ruler drift')
  }
  assert(!snapRuler([rect.left + 25, rect.top - 32]), 'unexpected snap')
  const control = (kind, side, key = 'ArrowRight') =>
    ruler
      .querySelector('[data-kind=' + kind + '][data-side="' + side + '"]')
      .dispatchEvent(new KeyboardEvent('keydown', { key, shiftKey: true, bubbles: true, cancelable: true }))
  control('length', 1)
  assert(
    ruler.offsetWidth === rect.width + 10 && ruler.getBoundingClientRect().left === rect.left,
    'length shifted fixed end',
  )
  control('length', 1, 'ArrowLeft')
  for (const side of [-1, 1]) {
    const fixed = rect.left + (side < 0 ? rect.width : 0)
    control('turn', side)
    const angle = (15 * Math.PI) / 180
    const after = parseFloat(ruler.style.left) + rect.width / 2 - ((side * rect.width) / 2) * Math.cos(angle)
    assert(Math.abs(after - fixed) < 0.01, 'corner pivot drift')
    control('turn', side, 'ArrowLeft')
  }
  for (let i = 0; i < 3; i++) control('turn', 0)
  assert(ruler.querySelector('.wx-ruler-controls').textContent === '45°', 'angle reference')
  const center = [
    rect.left + rect.width / 2 + (Math.SQRT1_2 * rect.height) / 2,
    rect.top + ((1 - Math.SQRT1_2) * rect.height) / 2,
  ]
  const end = snapRuler(center)([center[0] + 80, center[1] + 50])
  assert(Math.abs(end[0] - center[0] - (end[1] - center[1])) < 0.01, 'rotated guide')
  const lower = [center[0] - rect.height * Math.SQRT1_2, center[1] + rect.height * Math.SQRT1_2]
  const lowerEnd = snapRuler(lower)([lower[0] + 80, lower[1] + 50])
  assert(Math.abs(lowerEnd[0] - lower[0] - (lowerEnd[1] - lower[1])) < 0.01, 'rotated bottom guide')
  extras('ruler', api)
  assert(!snapRuler(center), 'hidden ruler')
  editor.reset()
  editor.insert([
    {
      id: 'segment',
      type: 'arrow',
      ...editor.styles.arrow,
      headEnd: 'none',
      points: [
        [70, 60],
        [280, 170],
      ],
    },
  ])
  assert(
    !editor.handles.querySelector('polygon') && editor.handles.querySelectorAll('[data-handle]').length === 2,
    'endpoint-only selection',
  )
  editor.use('arrow')
  gesture([175, 115], [176, 116])
  assert(
    editor.tool === 'arrow' && editor.selected[0]?.id === 'segment' && editor.objects.length === 1,
    'arrow tool click selects',
  )
  gesture([175, 115], [205, 135])
  assert(
    editor.objects.length === 1 && editor.objects[0].points.join() === '100,80,310,190',
    'arrow tool moves selection',
  )
  editor.undo()
  gesture([175, 115])
  editor.down([280, 170], 'end')
  editor.move([70, 230])
  assert(editor.drag.badge.textContent === '90°', 'line angle')
  editor.up()
  assert(editor.objects[0].points.join() === '70,60,70,230', 'line pivot')
  editor.undo()
  assert(editor.objects[0].points.join() === '70,60,280,170', 'line undo')
  gesture([175, 115])
  gesture([90, 160], [205, 190])
  assert(
    editor.tool === 'arrow' && editor.objects.length === 2 && !editor.ids.length,
    'arrow tool draws outside selected path',
  )
  editor.undo()
  editor.use('select')
  editor.select(editor.objects)
  editor.down([90, 160])
  assert(editor.drag.tool !== 'move', 'hidden line hit box')
  editor.up()
  editor.reset()
  editor.insert([
    {
      id: 'joint',
      type: 'arrow',
      ...editor.styles.arrow,
      points: [
        [40, 180],
        [320, 180],
      ],
    },
  ])
  editor.patch({ path: 'elbow' })
  const vertices = () => elbowVertices(editor.objects[0], [])
  const dragGrip = (handle, dx, dy) => {
    const grip = editor.handles.querySelector('[data-handle="' + handle + '"]')
    assert(grip, 'missing ' + handle)
    const x = grip.cx.baseVal.value,
      y = grip.cy.baseVal.value
    editor.down([x, y], handle)
    editor.move([x + dx, y + dy])
    editor.up()
  }
  assert(
    vertices().length === 2 && editor.handles.querySelector('[data-handle="run-0"]').cx.baseVal.value === 180,
    'straight before bending',
  )
  dragGrip('run-0', 0, -90)
  assert(vertices().join() === '40,180,40,90,320,90,320,180', 'drag middle')
  dragGrip('joint-1', 50, 0)
  assert(vertices().join() === '40,180,90,180,90,90,320,90,320,180', 'drag joint')
  const reopenedElbow = await importBoard(new File([serialize(editor.doc)], 'elbow.lwboard'))
  assert(elbowVertices(reopenedElbow.objects[0], []).join() === vertices().join(), 'elbow reopening')
  dragGrip('run-2', 0, 88)
  assert(vertices().length === 2, 'aligned bends')
  editor.undo()
  assert(vertices().length === 5, 'undo aligned bends')
  editor.undo(true)
  assert(vertices().length === 2, 'redo aligned bends')
  editor.reset()
  const ports = [
    { ...editor.styles.shape, type: 'shape', id: 'box', shape: 'rect', x: 129, y: 54, w: 240, h: 165 },
    { ...editor.styles.shape, type: 'shape', id: 'oval', shape: 'ellipse', x: 92, y: 301, w: 239, h: 177 },
  ]
  const points = [
    [129, 117],
    [92, 390],
  ]
  editor.insert(ports)
  editor.insert([
    {
      ...editor.styles.arrow,
      id: 'inward',
      type: 'arrow',
      path: 'curve',
      points,
      start: anchor(points[0], ports),
      end: anchor(points[1], ports),
      bend: [12, 263],
    },
  ])
  editor.down([12, 263], 'bend')
  for (const x of [60, 90, 110, 129, 160, 215, 300, 150, 58, 12]) {
    editor.move([x, 263])
    const grip = editor.handles.querySelector('[data-handle="bend"]')
    assert(grip && grip.cx.baseVal.value === x && grip.cy.baseVal.value === 263, 'curve handle at ' + x)
  }
  editor.up()
  editor.reset()
  editor.insert([
    {
      id: 'diagonal',
      type: 'arrow',
      ...editor.styles.arrow,
      points: [
        [70, 60],
        [280, 170],
      ],
    },
  ])
  for (const side of ['headStart', 'headEnd']) {
    for (const tip of ['filled', 'dot', 'none', 'open']) {
      editor.patch({ [side]: tip })
      const grip = editor.layer.querySelector('[data-tip="' + side + '"]')
      assert(Boolean(grip) === (tip !== 'none'), 'arrow tip ' + tip)
      if (motionAllowed)
        assert(
          editor.layer.getAnimations({ subtree: true }).some((a) => a.id === 'geometry-change'),
          'arrow motion ' + tip,
        )
    }
  }
  for (const path of ['elbow', 'curve', 'straight', 'curve', 'elbow', 'straight']) {
    const old = editor.objects[0].path
    editor.patch({ path })
    if (path === 'elbow') assert(vertices().length > 2, 'orthogonal diagonal')
    if (!matchMedia('(prefers-reduced-motion: reduce)').matches) {
      const start = editor.displayRoute
      await new Promise((resolve) => setTimeout(resolve, 105))
      assert(
        start && editor.displayRoute && start.join() !== editor.displayRoute.join(),
        'moving ' + old + ' to ' + path,
      )
      await new Promise((resolve) => setTimeout(resolve, 210))
      assert(!editor.displayRoute, 'settled ' + path)
    }
  }
  editor.undo()
  assert(editor.objects[0].path === 'elbow', 'undo path change')
  editor.reset(example())
  editor.objects[1].locked = true
  editor.use('select')
  const dim = () => [...editor.layer.children].map((n) => Number(getComputedStyle(n).opacity))
  const motion = !matchMedia('(prefers-reduced-motion: reduce)').matches
  assert(
    dim().every((value) => value === 1),
    'initial opacity',
  )
  for (const tool of ['eraser', 'select']) {
    editor.use(tool)
    if (motion) {
      await new Promise((r) => setTimeout(r, 100))
      const mid = dim()[6]
      editor.paint()
      assert(
        mid > 0.35 && mid < 1 && Math.abs(dim()[6] - mid) < 0.04 && dim()[0] === 1,
        'eraser fade ' + tool + ' ' + mid,
      )
      await new Promise((r) => setTimeout(r, 190))
    }
    const end = dim()
    assert(
      end[0] === 1 && [1, 4, 6].every((i) => end[i] === (tool === 'eraser' ? 0.35 : 1)),
      'eraser cue ' + tool + ' ' + end,
    )
  }
  if (motion) {
    editor.use('eraser')
    await new Promise((r) => setTimeout(r, 100))
    // Compare both reads in one rendered frame, even on a busy WebKit host.
    await new Promise(requestAnimationFrame)
    const during = dim()[6]
    editor.use('select')
    const after = dim()[6]
    assert(Math.abs(after - during) < 0.05, 'eraser reversal jumped ' + during + ' to ' + after)
    await new Promise((r) => setTimeout(r, 280))
    assert(dim()[6] === 1, 'eraser reversal incomplete')
  }
  await checkCrop(editor, assert)
  await checkRotation(editor, assert)
  editor.reset(example())
  editor.use('select')
  editor.styles.select.free = true
  gesture([340, 365], [694, 380], [618, 509], [533, 531], [351, 475], [329, 425], [340, 365])
  assert(
    editor.selected.map((o) => o.type).join() === 'highlight,text',
    'visible text missed by lasso ' + editor.selected.map((o) => o.type),
  )
  const fittedSelection = () => {
    const poly = editor.handles.querySelector('polygon')
    const b = poly.getBBox()
    const corners = editor.handles.querySelectorAll('[data-handle^=corner]')
    assert(
      poly.points.length === 4 &&
        corners.length === 4 &&
        [...corners].every(
          (c, i) => c.cx.baseVal.value === poly.points[i].x && c.cy.baseVal.value === poly.points[i].y,
        ),
      'lasso frame does not match grips',
    )
    assert(b.width < 350 && b.height < 150, 'frame should fit selected objects')
  }
  fittedSelection()
  editor.group('group')
  const grouped = await importBoard(new File([serialize(editor.doc)], 'group.lwboard'))
  editor.reset(grouped)
  editor.use('select')
  gesture([410, 397], [420, 402])
  assert(
    editor.selected.length === 2 && editor.selected[1].x === grouped.objects.find((o) => o.type === 'text').x + 10,
    'move reopened group',
  )
  const originalGroup = editor.selected[0].groupId
  editor.paste(editor.selected, 30)
  assert(
    editor.selected.length === 2 && editor.selected.every((o) => o.groupId && o.groupId !== originalGroup),
    'independent group copy',
  )
  editor.group('ungroup')
  assert(
    editor.selected.every((o) => !o.groupId),
    'release group',
  )
  editor.undo()
  editor.select([editor.objects.at(-1)])
  assert(editor.selected.length === 2, 'undo ungroup')
  editor.reset(example())
  editor.use('select')
  editor.styles.select.free = true
  gesture([340, 365], [694, 380], [618, 509], [533, 531], [351, 475], [329, 425], [340, 365])
  editor.down([333, 415])
  assert(editor.drag.tool !== 'move', 'old lasso still intercepts blank space')
  editor.up()
  editor.use('select')
  editor.styles.select.free = false
  gesture([358, 442], [515, 473])
  assert(editor.selected.length === 1 && editor.selected[0].type === 'text', 'tight text rectangle')
  editor.use('select')
  gesture([550, 443], [615, 478])
  assert(!editor.selected.length, 'blank text padding selected')
  editor.reset(example())
  editor.use('select')
  assert(root.querySelectorAll('[data-object]').length === 13, 'missing example objects')
  const original = editor.objects
  const textFill = (label) =>
    [...editor.layer.querySelectorAll('text')].find((t) => t.textContent === label).getAttribute('fill')
  editor.commit(original, { ...editor.doc.paper, color: '#3b3b3b' })
  assert(
    textFill('Texto de prueba') === '#ffffff' &&
      textFill('Ejemplo') === '#ffffff' &&
      textFill('Nota') === '#272923',
    'dark paper contrast',
  )
  assert(editor.objects === original && editor.objects[8].textColor === '#272923', 'changed saved color')
  editor.select([editor.objects[8]])
  editor.patch({ textColor: '#000000', textPaper: '#3b3b3b' })
  assert(textFill('Texto de prueba') === '#000000', 'explicit dark-on-dark override')
  editor.undo()
  editor.undo()
  assert(textFill('Texto de prueba') === '#272923', 'light paper color restoration')
  // Same document, different host. The ink must render identically without paper.
  const second = root.cloneNode(false)
  document.body.append(second)
  const overlay = new Editor(second, { ...editor.hooks, transparent: true })
  overlay.reset(structuredClone(editor.doc))
  overlay.use('select')
  assert(!overlay.background.childElementCount, 'unexpected paper')
  // Graphite paint servers need document-unique IDs even for the same stroke.
  function drawing(layer) {
    const ids = new Map()
    return layer.outerHTML.replace(/wb-graphite-\d+/g, (id) => {
      if (!ids.has(id)) ids.set(id, ids.size)
      return 'graphite-' + ids.get(id)
    })
  }
  assert(drawing(overlay.layer) === drawing(editor.layer), 'host changed drawing geometry')
  overlay.use('pen')
  overlay.down([20, 20])
  overlay.move([80, 40])
  overlay.up()
  assert(overlay.objects.length === 14 && editor.objects.length === 13, 'shared history')
  overlay.undo()
  assert(drawing(overlay.layer) === drawing(editor.layer), 'undo changed drawing geometry')
  second.remove()
  const last = () => editor.objects.at(-1)
  const previous = route(last(), editor.objects)
  gesture([840, 360], [650, 445])
  const current = route(last(), editor.objects)
  assert(
    editor.selected[0].text === 'Ejemplo' && current.at(-1)[0] !== previous.at(-1)[0],
    'connector or label detached',
  )
  editor.patch({ locked: true }, true)
  const x = editor.selected[0].x
  gesture([650, 445], [540, 333])
  assert(editor.selected[0].x === x, 'lock')
  editor.undo()
  assert(!editor.objects.at(-2).locked, 'undo locked drag')
  editor.undo()
  gesture([30, 44], [280, 179])
  assert(editor.selected.length === 2, 'rectangle selection')
  fittedSelection()
  gesture([55, 80], [110, 120])
  assert(editor.objects[0].points[0][0] === 100 && editor.objects[1].points[0][0] === 100, 'group translation')
  editor.undo()
  editor.styles.select.free = true
  gesture([27, 33], [279, 33], [284, 115], [30, 118], [27, 33])
  assert(editor.selected.length === 1, 'free selection')
  gesture([125, 72], [150, 90])
  assert(editor.objects[0].points[0][0] === 70 && editor.objects[1].points[0][0] === 45, 'neighbor moved')
  editor.undo()
  editor.use('eraser')
  editor.styles.eraser.partial = false
  gesture([45, 80])
  assert(editor.objects.length === 12, 'stroke eraser')
  editor.undo()
  assert(editor.objects.length === 13, 'restore stroke')
  editor.use('select')
  gesture([860, 124])
  assert(editor.objects[10].revealed, 'reveal tape')
  gesture([860, 124])
  assert(!editor.objects[10].revealed, 'cover tape')
  editor.use('pen')
  editor.down([13, 28])
  for (const p of [
    [50, 21],
    [95, 11],
    [108, 12],
    [115, 87],
    [68, 86],
    [21, 90],
    [15, 26],
  ])
    editor.move(p)
  await new Promise((resolve) => setTimeout(resolve, 500))
  editor.up()
  assert(last().shape === 'rect' && last().w === last().h, 'slanted square')
  editor.undo()
  const repeated = [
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
  for (const hold of [false, true]) {
    editor.prefs.hold = hold
    editor.down(repeated[0])
    for (const p of repeated.slice(1)) editor.move(p)
    await new Promise((resolve) => setTimeout(resolve, 500))
    editor.up()
    assert(
      hold ? last().shape === 'rect' && last().w === last().h : last().type === 'pen',
      'overdrawn square toggle',
    )
    editor.undo()
  }
  const beforeHold = editor.objects
  editor.use('pen')
  editor.down([360, 350])
  for (const p of [
    [420, 352],
    [480, 350],
    [477, 380],
    [480, 410],
    [428, 408],
    [360, 410],
    [362, 383],
    [360, 350],
  ])
    editor.move(p)
  await new Promise((resolve) => setTimeout(resolve, 1500))
  assert(editor.drag.converted, 'no shape preview after 1.5 seconds')
  editor.up()
  const only = (type) =>
    editor.objects.length === 14 && last().type === type && root.querySelectorAll('[data-object]').length === 14
  assert(only('shape'), 'hold must replace the raw stroke')
  const converted = last()
  editor.undo()
  assert(
    editor.objects === beforeHold && root.querySelectorAll('[data-object]').length === 13,
    'undo hold in one step',
  )
  editor.undo(true)
  assert(only('shape') && last() === converted, 'redo conversion without original')
  editor.undo()
  assert(editor.objects.length === 13, 'undo drawing')
  editor.use('pencil')
  editor.down([300, 230])
  editor.move([340, 250])
  editor.move([420, 200])
  const preview = drawing(editor.preview)
  editor.up()
  assert(drawing(editor.layer.lastElementChild) === preview, 'pencil preview changed on release')
  editor.undo()
  for (const offset of [-250000, 250000]) {
    editor.v = { x: offset, y: -offset, zoom: 1 }
    editor.use('shape')
    gesture([360, 220], [560, 340])
    editor.styles.shape.shape = 'ellipse'
    gesture([660, 430], [860, 550])
    editor.styles.arrow.path = 'elbow'
    editor.use('arrow')
    const hintFor = (end) => root.querySelector('.anchor-hint[data-end="' + end + '"]')
    const checkHint = (end, x, y) => {
      const hint = hintFor(end)
      assert(hint.getAttribute('opacity') === (x == null ? '0' : '1'), 'anchor visibility ' + end)
      if (x == null) return
      const matrix = hint.transform.baseVal.consolidate()?.matrix
      assert(matrix && Math.hypot(matrix.e - x, matrix.f - y) < 0.1, 'anchor hint on outline')
    }
    const fade = async (end, to) => {
      const hint = hintFor(end)
      const transition = hint.getAnimations().find((a) => a.transitionProperty === 'opacity')
      if (motionAllowed) assert(transition, 'missing anchor fade ' + end)
      await transition?.finished
      assert(Number(getComputedStyle(hint).opacity) === to, 'anchor opacity')
    }
    for (const end of ['start', 'end'])
      assert(Number(getComputedStyle(hintFor(end)).opacity) === 0, 'initial anchor opacity')
    editor.hoverArrow([567, 280])
    checkHint('start', 560, 280)
    await fade('start', 1)
    editor.hoverArrow([573, 280])
    checkHint('start')
    await fade('start', 0)
    editor.hoverArrow([653, 490])
    checkHint('start', 660, 490)
    editor.use('select')
    checkHint('start')
    editor.use('arrow')
    editor.hoverArrow([567, 280])
    editor.down([567, 280])
    checkHint('start', 560, 280)
    checkHint('end')
    editor.move([653, 490])
    checkHint('start', 560, 280)
    checkHint('end', 660, 490)
    await Promise.all([fade('start', 1), fade('end', 1)])
    editor.move([630, 490])
    checkHint('end')
    await fade('end', 0)
    checkHint('start', 560, 280)
    editor.move([653, 490])
    checkHint('end', 660, 490)
    await fade('end', 1)
    editor.up()
    checkHint('start')
    checkHint('end')
    await Promise.all([fade('start', 0), fade('end', 0)])
    assert(last().type === 'arrow' && last().start && last().end, 'automatic anchors near both edges')
    const connector = last()
    const start = client(route(connector, editor.objects)[0], editor.v)
    assert(Math.hypot(start[0] - 560, start[1] - 280) < 0.1, 'arrow starts at preview')
    editor.use('select')
    editor.select([connector])
    const moveEnd = (x, to) => {
      editor.down([x, 490], 'end')
      editor.move([to, 490])
      if (to === 629) checkHint('end')
      else checkHint('end', 660, 490)
      editor.up()
      checkHint('end')
      assert(last().id === connector.id, 'move existing endpoint')
    }
    moveEnd(660, 629)
    assert(!last().end && last().start, 'pull arrow away from edge')
    moveEnd(629, 654)
    assert(last().end?.id === editor.objects.at(-2).id, 'reattach near edge')
    editor.down([560, 280], 'start')
    editor.move([566, 280])
    checkHint('start', 560, 280)
    editor.cancel()
    checkHint('start')
    editor.select()
    const focus = [450, 280],
      p = world(focus, editor.v)
    editor.zoom(2, focus)
    assert(
      client(p, editor.v).every((v, i) => v === focus[i]),
      'pointer zoom drift',
    )
    assert(root.querySelectorAll('[data-object]').length === 3, 'offscreen objects rendered')
    editor.use('select')
    gesture(focus, [400, 240])
    assert(editor.selected.length === 1, 'hit after zoom')
    editor.use('pencil')
    gesture([350, 240], [450, 240])
    editor.use('eraser')
    const before = editor.objects.length
    gesture([400, 240])
    assert(editor.objects.length === before - 1, 'erase at zoom')
    editor.undo()
    assert(last().type === 'pencil', 'restore pencil')
    editor.undo()
  }
  const restored = validate(JSON.parse(JSON.stringify(editor.doc)))
  editor.reset(restored)
  editor.paint()
  assert(editor.objects.length === 19 && editor.v.zoom === 2, 'round trip')
  editor.fit()
  assert(root.querySelectorAll('[data-object]').length === 19, 'fit')
  editor.commit([])
  editor.undo()
  assert(editor.objects.length === 19, 'clear and undo')
  const blob = await raster(editor.doc, { x: 30, y: 40, w: 260, h: 140 }, 1)
  const bitmap = await createImageBitmap(blob)
  const canvas = document.createElement('canvas')
  canvas.width = 260
  canvas.height = 140
  const ctx = canvas.getContext('2d')
  ctx.drawImage(bitmap, 0, 0)
  const pixels = ctx.getImageData(0, 0, 260, 140).data
  let ink = 0,
    dots = 0
  for (let i = 0; i < pixels.length; i += 4) {
    if (pixels[i] > pixels[i + 1] + 40) ink++
    if (pixels[i] < 248 && Math.abs(pixels[i] - pixels[i + 1]) < 4) dots++
  }
  assert(ink > 100 && dots > 40, 'selection preview missing strokes or dots')
  let refused = false
  try {
    await raster(editor.doc, bounds(editor.objects), 1)
  } catch {
    refused = true
  }
  assert(refused, 'unbounded raster')
  // Sample the center of a black stroke on white, away from caps and antialiased edges.
  for (const width of [2, 4]) {
    editor.reset({ paper: { color: '#ffffff', pattern: 'plain' } })
    editor.use('pencil')
    Object.assign(editor.styles.pencil, { color: '#000000', width })
    gesture([0, 8], [60, 8], [120, 8], [180, 8])
    const sample = await raster(editor.doc, { x: 25, y: 0, w: 100, h: 16 }, 2)
    ctx.drawImage(await createImageBitmap(sample), 0, 0)
    const gray = ctx.getImageData(0, 15, 200, 2).data.filter((_, i) => i % 4 === 0)
    const mean = gray.reduce((sum, x) => sum + x, 0) / gray.length
    const spread = Math.max(...gray) - Math.min(...gray)
    assert(mean < 155 && spread > 45, 'graphite ' + width + 'px: mean ' + mean + ', range ' + spread)
  }
  // Measure the last board unit of a fast, sparsely sampled pencil stroke.
  for (const samples of [3, 10]) {
    editor.reset({ paper: { color: '#ffffff', pattern: 'plain' } })
    editor.use('pencil')
    editor.down([0, 8])
    const start = editor.drag.points[0][3]
    for (let i = 1; i < samples; i++) editor.move([(400 * i) / (samples - 1), 8], false, 0, start + 8 * i)
    editor.up()
    const tail = await raster(editor.doc, { x: 390, y: 0, w: 16, h: 16 }, 2)
    ctx.drawImage(await createImageBitmap(tail), 0, 0)
    const strip = ctx.getImageData(18, 12, 2, 8).data
    assert(
      strip.some((v, i) => i % 4 === 0 && v <= 245),
      'pencil fades before the last unit',
    )
  }
  for (const tool of ['highlight', 'tape']) {
    for (const straight of [false, true]) {
      editor.reset({ paper: { color: '#ffffff', pattern: 'plain' } })
      editor.use(tool)
      editor.styles[tool].straight = straight
      gesture([50, 60], [110, 180], [180, 120], [240, 60])
      const path = editor.layer.lastElementChild.querySelector('path').getAttribute('d')
      assert(path.includes('Q') === !straight, tool + ' did not respect straight mode')
    }
  }
  editor.reset({ paper: { color: '#ffffff', pattern: 'plain' } })
  editor.use('pen')
  gesture([20, 40], [200, 40])
  const originalStroke = editor.objects[0]
  editor.use('eraser')
  editor.styles.eraser.partial = true
  editor.down([100, 10])
  editor.move([100, 75])
  assert(
    editor.eraserRing.classList.contains('rubbing') &&
      editor.eraserRing.r.baseVal.value === editor.styles.eraser.size / 2,
    'active eraser',
  )
  editor.up()
  assert(
    !editor.eraserRing.classList.contains('rubbing') && !editor.eraserRing.hasAttribute('display'),
    'idle eraser',
  )
  assert(editor.objects.length === 2, 'partial erase must split the stroke')
  validate(editor.doc)
  editor.undo()
  assert(editor.objects.length === 1 && editor.objects[0].id === originalStroke.id, 'undo partial erase')
  editor.undo(true)
  assert(editor.objects.length === 2, 'redo partial erase')
  const yellow = '#fff100'
  editor.reset({ paper: { color: yellow, pattern: 'plain' } })
  editor.use('highlight')
  gesture([5, 16], [85, 16])
  const band = await raster(editor.doc, { x: 0, y: 0, w: 90, h: 32 }, 1)
  ctx.drawImage(await createImageBitmap(band), 0, 0)
  const channel = (y) => ctx.getImageData(40, y, 1, 1).data[0]
  assert(channel(16) < 245 && channel(1) === 255, 'invisible yellow-on-yellow highlight')
  return true
}

// Run in the disposable web view only. Pinning changes the view's own preferences.
function checkField(input) {
  input.focus()
  const style = getComputedStyle(input)
  if (document.activeElement !== input) throw Error('Cannot focus ' + input.type)
  const field = input.closest('.wb-icon-field')
  if (!field) {
    if (style.outlineStyle === 'none' || parseFloat(style.outlineOffset) >= 0)
      throw Error(
        'Missing inset focus for ' +
          input.type +
          ' (' +
          style.outline +
          ', offset ' +
          style.outlineOffset +
          ', document focused: ' +
          document.hasFocus() +
          ')',
      )
    return
  }
  const border = getComputedStyle(field).borderTopColor
  if (
    style.outlineStyle !== 'none' ||
    style.borderLeftWidth !== '0px' ||
    field.querySelector('svg').getBoundingClientRect().right >= input.getBoundingClientRect().left
  )
    throw Error('Overlapping focus for ' + input.type)
  input.blur()
  if (border === getComputedStyle(field).borderTopColor) throw Error('Missing shared focus for ' + input.type)
  input.focus()
}

function checkTextFormatting() {
  const object = { id: 'qa', x: 30, y: 60, w: 330, h: 160, type: 'text', text: 'Uno\nDos' }
  let saved
  edit(
    object,
    { x: 0, y: 0, zoom: 1 },
    (value) => (saved = value),
    () => {},
  )
  const field = document.querySelector('.wb-write-field')
  for (const control of document.querySelectorAll('.wb-format input,.wb-format select')) checkField(control)
  checkField(field)

  const press = (name) => {
    const b = document.querySelector('.wb-format [aria-label="' + name + '"]')
    if (!b?.querySelector('svg')) throw Error('Icon missing ' + name)
    b.click()
    if (document.querySelector('.wb-format [aria-label="' + name + '"]').getAttribute('aria-pressed') !== 'true')
      throw Error('Inactive ' + name)
  }
  for (const name of ['Centro', 'Izquierda', 'Derecha', 'Numerada', 'Viñetas']) press(name)
  field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', metaKey: true }))
  const spans = lettering(saved).querySelectorAll('tspan')
  if (saved.align !== 'right' || spans[1].textContent !== '• Dos') throw Error('text format not applied')
  edit(
    saved,
    { x: 0, y: 0, zoom: 1 },
    (value) => (saved = value),
    () => {},
  )
  press('Numerada')
  document.querySelector('.wb-write-field').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
  if (lettering(saved).querySelectorAll('tspan')[1].textContent !== '2. Dos') throw Error('numbering failed')
}

export function checkToolbar() {
  checkTextFormatting()
  const main = document.querySelector('#tools'),
    quick = document.querySelector('#quick')
  const press = (root, label) => {
    const b = root.querySelector('[aria-label="' + label + '"]')
    if (!b || !b.getClientRects().length) throw Error('missing control ' + label)
    b.click()
  }
  const check = () => {
    for (const strip of [main, quick]) {
      const r = strip.getBoundingClientRect()
      if (
        !r.width ||
        r.left < 0 ||
        r.right > innerWidth ||
        r.bottom > innerHeight ||
        r.height > 50 ||
        strip.scrollWidth > strip.clientWidth + 1
      )
        throw Error(
          'toolbar overflow ' +
            JSON.stringify(r) +
            ' ' +
            quick.dataset.tool +
            ' ' +
            strip.id +
            ' ' +
            strip.scrollWidth +
            ' / ' +
            strip.clientWidth,
        )
    }
    if (quick.getBoundingClientRect().bottom > main.getBoundingClientRect().top)
      throw Error('overlapping toolbars')
  }
  check()
  const buttons = [...quick.querySelectorAll(':scope > button')]
  const left = quick.offsetLeft,
    width = quick.offsetWidth
  for (const label of ['Lápiz', 'Cinta', 'Pluma', 'Resaltador']) {
    press(quick, label)
    if (
      !buttons.length ||
      buttons.some((b) => !b.isConnected) ||
      left !== quick.offsetLeft ||
      width !== quick.offsetWidth
    )
      throw Error('writing strip jumped')
    if (
      label === 'Cinta' &&
      (!quick.querySelector('[aria-label="Quitar todas las cintas"]') ||
        quick.querySelector('[data-command=style]'))
    )
      throw Error('tape actions')
  }
  if (
    !matchMedia('(prefers-reduced-motion: reduce)').matches &&
    !quick
      .querySelector('[aria-label="Opacidad"]')
      .getAnimations()
      .some((a) => a.id === 'control-in')
  )
    throw Error('missing writing transition')
  press(main, 'Figuras')
  if (
    !matchMedia('(prefers-reduced-motion: reduce)').matches &&
    quick.getAnimations().filter((a) => a.id === 'options-in').length !== 1
  )
    throw Error('tool transition')
  press(quick, 'Rectángulo')
  press(quick, 'Redondeado')
  if (
    !matchMedia('(prefers-reduced-motion: reduce)').matches &&
    !quick.getAnimations().some((a) => a.id === 'panel-size')
  )
    throw Error('missing panel resize')
  press(quick, 'Rectángulo')
  press(quick, 'Relleno')
  const fillMenu = document.querySelector('#options')
  press(fillMenu, 'Sin relleno')
  press(fillMenu, '#11816c')
  if (!fillMenu.querySelector('[title="#11816c"].chosen')) throw Error('quick fill')
  press(quick, 'Relleno')
  press(main, 'Resaltador')
  check()
  const options = document.querySelector('#options')
  press(quick, 'Grosor')
  press(options, 'Grosor 30 px')
  press(quick, 'Trazo recto')
  press(quick, 'Color')
  press(options, 'Elegir color')
  for (const input of options.querySelectorAll('.color-row input')) checkField(input)
  const custom = options.querySelector('.color-row input:last-child')
  custom.value = '#864ec3'
  custom.dispatchEvent(new Event('change'))
  const fixed = () => [...options.querySelectorAll('.pin-row button')].map((b) => b.ariaLabel).join()
  const initial = fixed()
  if (!options.querySelector('[aria-label="Fijar en Resaltador"]').disabled) throw Error('fifth pin enabled')
  press(options, 'Fijar en Resaltador')
  if (initial !== fixed()) throw Error('evicted color')
  press(options, 'Quitar #88cdff')
  press(options, 'Fijar en Resaltador')
  press(quick, 'Lápiz')
  press(quick, 'Color')
  if (options.querySelector('[aria-label="#864ec3"]')) throw Error('pin leaked to pencil')
  press(quick, 'Resaltador')
  if (!quick.querySelector('[aria-label="Trazo recto"][aria-pressed=true]')) throw Error('lost straight')
  press(quick, 'Grosor')
  if (!options.querySelector('[aria-label="Grosor 30 px"][aria-pressed=true]')) throw Error('lost width')
  press(quick, 'Color')
  if (!options.querySelector('.chosen[aria-label="#864ec3"]')) throw Error('lost color')
  press(document.querySelector('#history'), 'Fondo')
  const measure = () => [options.offsetTop, options.offsetLeft, options.offsetWidth, options.offsetHeight].join()
  const dimensions = measure()
  for (const recent of [true, false, true, false]) {
    press(options, 'Recientes')
    if (
      dimensions !== measure() ||
      options.querySelector('.color-deck .paper-choices').inert !== recent ||
      options.scrollWidth > options.clientWidth
    )
      throw Error('paper palette jump')
  }
  for (const name of [
    'Figuras',
    'Nota',
    'Texto',
    'Flecha',
    'Borrador',
    'Seleccionar · Lazo',
    'Resaltador',
    'Láser',
    'Figuras',
  ]) {
    if (![...main.querySelectorAll('button')].some((b) => b.ariaLabel === name)) continue
    press(main, name)
    if (quick.hidden || !options.hidden) throw Error('first click ' + name)
    press(main, name)
    if (!quick.hidden || !options.hidden || main.querySelector('.active').ariaLabel !== name)
      throw Error('second click ' + name)
    press(main, name)
    if (quick.hidden || !options.hidden) throw Error('third click ' + name)
  }
  check()
  press(main, 'Más herramientas')
  press(document.querySelector('#options'), 'Foco')
  check()
  press(document.querySelector('#history'), 'Acciones y atajos')
  const search = document.querySelector('#options input[type=search]')
  checkField(search)
  const results = document.querySelector('.action-results')
  results.scrollTop = results.scrollHeight
  if (!results.scrollTop || results.scrollWidth > results.clientWidth) throw Error('palette scrolling')
  search.value = 'resaltador'
  search.dispatchEvent(new Event('input'))
  search.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))
  if (!main.querySelector('[data-command=highlight][aria-pressed=true]')) throw Error('action search Enter')
  document.querySelector('#document .name').click()
  const rename = document.querySelector('.question[open]')
  checkField(rename.querySelector('input'))
  rename.close()
  for (const label of ['Guardar', 'Abrir']) {
    press(document.querySelector('#document'), label)
    const modal = document.querySelector('.wb-files[open]')
    if (label === 'Guardar') checkField(modal.querySelector('input'))
    for (const node of [modal, modal.querySelector('form')]) {
      if (node.scrollWidth > node.clientWidth || node.scrollHeight > node.clientHeight)
        throw Error(label + ' overflow')
    }
    if (!modal.querySelector('h2 svg') || modal.querySelector('button:not(:has(svg))'))
      throw Error(label + ' missing icon')
    modal.querySelector('.wb-files-actions button').click()
    if (modal.open) throw Error('Cancel did not close ' + label)
  }
  if (main.querySelector('[data-command=image]')) press(main, 'Imagen')
  else {
    press(main, 'Más herramientas')
    press(document.querySelector('#options'), 'Imagen')
  }
  const panel = document.querySelector('.wx-image-dialog[open]')
  checkField(panel.querySelector('input[type=url]'))
  panel.close()
  const key = (k) =>
    document
      .querySelector('#surface')
      .dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }))
  const cursors = new Set()
  for (const [k, name] of Object.entries({
    l: 'Láser',
    n: 'Nota',
    t: 'Texto',
    a: 'Flecha',
    g: 'Figuras',
    e: 'Borrador',
    v: 'Seleccionar · Lazo',
    p: 'Pluma',
    d: 'Lápiz',
    h: 'Resaltador',
    m: 'Desplazar',
    f: 'Foco',
  })) {
    key(k)
    const openStyle = () => (quick.querySelector('[data-command=style]') ? press(quick, 'Estilo') : key('c'))
    if (main.querySelector('.active')?.ariaLabel !== name) throw Error('shortcut ' + name)
    if (['n', 't', 'a', 'g'].includes(k)) {
      const cursor = () => document.querySelector('#surface').style.cursor
      const checkCursor = () => {
        const value = cursor()
        if (!value.includes('data:image/svg+xml') || cursors.has(value)) throw Error('creation cursor ' + name)
        cursors.add(value)
      }
      if (k === 'g') {
        for (const shape of ['Redondeado', 'Elipse', 'Rombo', 'Triángulo', 'Estrella', 'Rectángulo']) {
          press(quick, shape)
          checkCursor()
        }
      } else checkCursor()
    }
    if (k === 'm') {
      const active = () =>
        [...quick.querySelectorAll('.hand-modes [aria-pressed=true]')].map((b) => b.ariaLabel).join()
      if (
        quick.querySelectorAll('button').length !== 2 ||
        !document.querySelector('#zoom [data-command=origin]') ||
        !document.querySelector('#zoom [data-command=fit]')
      )
        throw Error('hand navigation placement')
      if (active() !== 'Desplazar y seleccionar') throw Error('hand default')
      for (const choice of ['Solo desplazar', 'Solo desplazar', 'Desplazar y seleccionar']) {
        press(quick, choice)
        if (active() !== choice) throw Error('hand mode ' + choice)
      }
    }
    if (getComputedStyle(main.querySelector('.active'), '::after').content !== 'none')
      throw Error('unexpected chevron')
    if (quick.hidden || !options.hidden) throw Error('unexpected first panel ' + name)
    check()
    {
      press(main, name)
      if (!options.hidden || !quick.hidden || main.querySelector('.active').ariaLabel !== name)
        throw Error('collapse ' + name)
      press(main, name)
      if (!options.hidden || quick.hidden || main.querySelector('.active').ariaLabel !== name)
        throw Error('repeat ' + name)
    }
    if (k === 'v' || k === 'e') {
      for (const label of k === 'v' ? ['Lazo rectangular', 'Lazo libre'] : ['Trazo completo', 'Parcial']) {
        const changed = quick.querySelector('[aria-pressed=true]').ariaLabel !== label
        press(quick, label)
        if (
          changed &&
          !matchMedia('(prefers-reduced-motion: reduce)').matches &&
          !quick
            .querySelector('[aria-pressed=true] .choice-marker')
            ?.getAnimations()
            .some((a) => a.id === 'selection-slide')
        )
          throw Error('missing slide ' + label)
        if (quick.querySelector('[aria-pressed=true]').ariaLabel !== label) throw Error(label)
      }
      if (k === 'v') {
        key('c')
        if (quick.querySelector('[data-command=style]') || !options.hidden) throw Error('extra lasso panel')
        continue
      }
    }
    if (k === 'e') {
      if (!quick.querySelector('.eraser-size[aria-pressed=true][aria-label="Tamaño 1"]'))
        throw Error('first eraser preset')
      press(quick, 'Tamaño 2')
      if (
        quick.querySelector('[data-command=style]') ||
        !quick.querySelector('[data-command=clear]') ||
        quick.querySelectorAll('.eraser-size').length !== 3
      )
        throw Error('eraser options')
      for (const i of [1, 2, 3]) {
        const label = 'Tamaño ' + i
        press(quick, label)
        if (!options.hidden || quick.querySelector('.eraser-size[aria-pressed=true]').ariaLabel !== label)
          throw Error('eraser preset')
        press(quick, label)
        const slider = options.querySelector('[type=range]')
        slider.value = 10 * i
        slider.dispatchEvent(new Event('input'))
        slider.dispatchEvent(new Event('change'))
        press(quick, label)
      }
      for (const i of [1, 2, 3]) {
        press(quick, 'Tamaño ' + i)
        key('c')
        if (options.querySelector('[type=range]').valueAsNumber !== 10 * i) throw Error('lost preset')
        key('Escape')
      }
      const root = document.querySelector('#surface')
      root.dispatchEvent(new PointerEvent('pointermove', { clientX: 120, clientY: 80, bubbles: true }))
      const ring = root.querySelector('.eraser-ring')
      if (
        ring.hasAttribute('display') ||
        ring.r.baseVal.value !== 15 ||
        ring.cx.baseVal.value !== 120 ||
        ring.classList.contains('rubbing')
      )
        throw Error('eraser hover')
      continue
    }
    if (k === 'a') {
      for (const label of ['Curva', 'Ortogonal', 'Libre', 'Recta']) {
        press(quick, label)
        if (Boolean(quick.querySelector('[data-picker=radius]')) !== (label === 'Ortogonal'))
          throw Error('corner control ' + label)
        if (quick.querySelector('[aria-label="' + label + '"]').getAttribute('aria-pressed') !== 'true')
          throw Error(label)
      }
      press(quick, 'Puntas')
      for (const end of ['Inicio', 'Final']) {
        for (const kind of ['Ninguna', 'Rellena', 'Punto', 'Abierta']) {
          const label = end + ' · ' + kind
          press(options, label)
          if (
            options.hidden ||
            options.querySelector('[aria-label="' + label + '"]').getAttribute('aria-pressed') !== 'true'
          )
            throw Error(label)
        }
      }
      if (options.querySelectorAll('[aria-pressed=true]').length !== 2) throw Error('independent tips')
      press(options, 'Inicio · Ninguna')
      press(quick, 'Puntas')
      press(quick, 'Color de flecha')
      press(options, '#1674ce')
      if (quick.querySelector('[data-picker=swatches]').style.getPropertyValue('--pigment') !== '#1674ce')
        throw Error('arrow color')
      for (const label of ['Discontinuo', 'Punteado', 'Continuo']) {
        press(quick, 'Trazo')
        if (options.offsetWidth > 160 || options.offsetHeight > 52) throw Error('oversized stroke picker')
        press(options, label)
        if (!options.hidden || !quick.querySelector('[aria-label="Trazo"]').title.includes(label))
          throw Error(label)
      }
    }
    if (['t', 'n', 'l'].includes(k) && quick.querySelector('[data-command=style]'))
      throw Error('redundant settings ' + name)
    if (k === 't' || k === 'n') {
      const first = [...quick.querySelectorAll('button')].slice(0, 3).map((b) => b.ariaLabel)
      if (first.join() !== 'Color de texto,Color de fondo,Tamaño de letra')
        throw Error('text toolbar order ' + name)
      const channel = (key) => quick.querySelector('[data-picker="' + key + '"]')
      for (const [key, color] of [
        ['ink', '#b00033'],
        ['text-fill', '#ccffbb'],
      ]) {
        const button = channel(key)
        button.click()
        if (options.hidden || options.dataset.panel !== key) throw Error('missing color panel ' + name)
        const top = quick.getBoundingClientRect().top
        if (top >= options.offsetHeight + 16 && Math.abs(top - options.offsetTop - options.offsetHeight - 7) > 1)
          throw Error('misplaced color panel ' + name + ' ' + key)
        const input = options.querySelector('input[type=color]')
        input.value = color
        input.dispatchEvent(new Event('change'))
        channel(key).click()
      }
      if (
        channel('ink').style.getPropertyValue('--pigment') !== '#b00033' ||
        channel('text-fill').style.getPropertyValue('--pigment') !== '#ccffbb'
      )
        throw Error('mixed colors ' + name)
      press(quick, 'Tamaño de letra')
      press(options, '24')
      press(quick, 'Tamaño de letra')
      if (options.querySelector('.font-sizes [aria-pressed=true]').textContent !== '24')
        throw Error('font list ' + name)
      const custom = options.querySelector('input')
      custom.value = '17,5'
      custom.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))
      if (quick.querySelector('[data-picker=font-size]').textContent !== '17,5') throw Error('custom size ' + name)
      press(quick, 'Párrafo')
      press(options, 'Centro')
      press(options, 'Viñetas')
      press(quick, 'Párrafo')
      press(quick, 'Párrafo')
      for (const action of ['Centro', 'Viñetas'])
        if (!options.querySelector('[aria-label="' + action + '"][aria-pressed=true]'))
          throw Error('missing paragraph choice ' + action)
      press(options, 'Izquierda')
      press(options, 'Viñetas')
      press(quick, 'Párrafo')
    }
    openStyle()
    if (k === 'a' && (options.dataset.panel !== 'measure' || options.querySelector('select')))
      throw Error('unexpected arrow settings')
    if (options.hidden || options.scrollWidth > options.clientWidth + 1) throw Error('panel ' + name)
    if (k === 'p') {
      const hold = quick.querySelector('.recognize')
      if (
        main.querySelector('.recognize') ||
        !hold ||
        hold.getAttribute('aria-pressed') !== 'true' ||
        options.querySelector('[type=checkbox]')
      )
        throw Error('hold setting location')
      for (const status of ['Apagado', 'Encendido']) {
        hold.click()
        if (!hold.title.includes(status) || hold.getAttribute('aria-pressed') !== String(status === 'Encendido'))
          throw Error('hold tooltip')
      }
      openStyle()
      const width = options.querySelector('[type=number]')
      if (width.max !== '80') throw Error('pen maximum')
      width.value = '101'
      width.dispatchEvent(new Event('change'))
      if (width.value !== '80') throw Error('width clamp')
      width.value = '2.4'
      width.dispatchEvent(new Event('change'))
      press(options, '#1674ce')
      if (options.querySelector('[type=color]').value !== '#1674ce') throw Error('pen color')
    }
    if (k === 'g') {
      const [line, fill] = options.querySelectorAll('.shape-panels>div')
      const change = (control, value) => {
        control.value = value
        control.dispatchEvent(new Event('change'))
      }
      press(line, '#1674ce')
      change(line.querySelector('input[type=number]'), '0.75')
      change(line.querySelector('select'), 'dot')
      change(line.querySelector('[type=range]'), '18')
      if (options.querySelector(':scope > label [type=checkbox]')) throw Error('manual shape alignment')
      press(options, 'Relleno')
      if (fill.inert || !line.inert) throw Error('shape tabs')
      press(fill, 'Sin relleno')
      if (!fill.querySelector('.swatches').firstElementChild.matches('.transparent.chosen'))
        throw Error('transparent fill')
      press(fill, '#ffdf35')
      if (!fill.querySelector('[title="#ffdf35"].chosen')) throw Error('color enables fill')
      press(fill, 'Sin relleno')
      change(fill.querySelector('[type=range]'), '35')
      press(options, 'Contorno')
      change(line.querySelector('.color-row input:last-child'), '#123abc')
      openStyle()
      openStyle()
      const [a, b] = options.querySelectorAll('.shape-panels>div')
      if (
        a.querySelector('[type=color]').value !== '#123abc' ||
        b.querySelector('[type=color]').value !== '#ffdf35' ||
        a.querySelector('select').value !== 'dot' ||
        a.querySelector('[type=range]').value !== '18' ||
        a.querySelector('[type=number]').value !== '0.75' ||
        b.querySelector('[type=range]').value !== '35' ||
        !b.querySelector('.transparent.chosen') ||
        options.querySelector(':scope > label [type=checkbox]')
      )
        throw Error('shape styles')
      press(options, 'Relleno')
      press(b, '#ffdf35')
    }
    for (const row of options.querySelectorAll('.swatches')) {
      const values = [...row.querySelectorAll('.swatch:not(.transparent)')].map((b) => b.title)
      if (new Set(values).size !== values.length || values.length > 6) throw Error('redundant colors ' + name)
    }
    openStyle()
    if (!options.hidden) throw Error('close ' + name)
    press(main, name)
    key('c')
    if (quick.hidden || options.hidden) throw Error('C after collapse ' + name)
    press(main, name)
    if (!options.hidden || !quick.hidden) throw Error('close with panel ' + name)
    press(main, name)
  }
  return true
}

async function checkTrail() {
  const root = document.querySelector('#surface')
  const command = (key) =>
    root.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }))
  const move = (x, buttons = 0) =>
    root.dispatchEvent(new PointerEvent('pointermove', { buttons, clientX: x, clientY: 150, bubbles: true }))
  const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
  const options = document.querySelector('#options')
  const quick = (label) => document.querySelector('#quick [aria-label="' + label + '"]').click()
  const expected = ['#ff313c', '#0dbe80', '#1674ce', '#ffdf35']
  const stableRanges = () => {
    const inputs = options.querySelectorAll('input[type=range]')
    if (!inputs.length) throw Error('Missing sliders')
    for (const input of inputs) {
      const old = input.value
      const dimensions = () =>
        [options.offsetWidth, options.offsetHeight, input.offsetLeft, input.offsetWidth, input.offsetTop].join()
      const before = dimensions()
      for (const fraction of [0, 0.12, 0.5, 0.84, 1]) {
        input.value = Number(input.min) + (input.max - input.min) * fraction
        input.dispatchEvent(new Event('input'))
        if (
          input.ariaLabel === 'Duración' &&
          input.nextElementSibling.textContent !== input.valueAsNumber.toFixed(2).replace('.', ',') + ' s'
        )
          throw Error('duration readout')
        if (before !== dimensions() || !input.isConnected)
          throw Error('slider moved ' + input.ariaLabel + ' ' + before + ' vs ' + dimensions())
      }
      input.value = old
      input.dispatchEvent(new Event('input'))
    }
  }
  for (const key of ['f', 'g', 'a', 'e', 'h']) {
    command(key)
    if (key === 'a') {
      quick('Ortogonal')
      quick('Redondeo de codos')
    } else command('c')
    stableRanges()
    command('Escape')
  }
  command('l')
  quick('Punto')
  command('c')
  if (options.querySelector('input[type=range],input[type=checkbox]')) throw Error('point mode controls')
  if ([...options.querySelectorAll('.swatch')].map((b) => b.title).join() !== expected.join())
    throw Error('laser palette')
  options.querySelector('[aria-label="#0dbe80"]').click()
  move(80)
  move(100)
  if (
    root.querySelector('line') ||
    !document.querySelector('#spotlight').style.background.includes('13, 190, 128')
  )
    throw Error('point mode or color')
  quick('Línea temporal')
  command('c')
  stableRanges()
  quick('Color')
  options.querySelector('[aria-label="Elegir color"]').click()
  const hex = options.querySelector('.color-row input:last-child')
  hex.value = '#af231f'
  hex.dispatchEvent(new Event('change'))
  for (const input of options.querySelectorAll('input')) checkField(input)
  quick('Duración')
  const onPress = document.querySelector('#quick [aria-label="Estela al mantener pulsado"]')
  if (options.querySelector('input[type=checkbox]') || onPress?.getAttribute('aria-pressed') !== 'true')
    throw Error('laser press default')
  move(40)
  move(70)
  if (root.querySelector('line')) throw Error('laser ink before press')
  for (const seconds of [0.4, 1.2]) {
    const buttons = seconds === 0.4 ? 1 : 0
    if (!buttons) {
      onPress.click()
      quick('Duración')
    }
    const slider = options.querySelector('input[type=range]')
    slider.value = seconds
    slider.dispatchEvent(new Event('input'))
    root.dispatchEvent(new PointerEvent('pointerleave'))
    move(100, buttons)
    move(140, buttons)
    const tail = root.querySelector('line')
    slider.dispatchEvent(new Event('change'))
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) {
      if (tail) throw Error('reduced motion trail')
      continue
    }
    if (tail?.getAttribute('stroke') !== '#af231f') throw Error('custom laser color')
    if (tail?.getAnimations()[0]?.effect.getTiming().duration !== seconds * 1000)
      throw Error('wrong laser lifetime')
    const start = tail.getAnimations()[0]
    await start.ready
    await delay(seconds * 600)
    move(160, buttons)
    move(180, buttons)
    const head = root.querySelector('line:last-child')
    if (buttons) {
      move(190)
      move(220)
      if (root.querySelector('line:last-child') !== head) throw Error('trail after release')
    }
    await delay(seconds * 230)
    if (!(Number(getComputedStyle(tail).opacity) < Number(getComputedStyle(head).opacity)))
      throw Error(
        'homogeneous fade ' +
          JSON.stringify([
            seconds,
            tail.isConnected,
            head === tail,
            start.currentTime,
            getComputedStyle(tail).opacity,
            getComputedStyle(head).opacity,
            document.visibilityState,
          ]),
      )
    await delay(seconds * 460)
    if (tail.isConnected || !head.isConnected) throw Error('trail did not expire oldest first')
    await delay(seconds * 450 + 80)
    if (root.querySelector('line,[data-object]'))
      throw Error(
        'persistent laser ' +
          JSON.stringify(
            [...root.querySelectorAll('line')].map((l) => [l.outerHTML, l.getAnimations()[0]?.currentTime]),
          ),
      )
  }
  quick('Estela fija')
  const entering = document.querySelector('#quick [aria-label="Goma del láser"]')
  const motion = !matchMedia('(prefers-reduced-motion: reduce)').matches
  if (
    motion &&
    (!document.querySelector('.bar-departure') || !entering.getAnimations().some((a) => a.id === 'control-in'))
  )
    throw Error('missing control transition')
  await delay(270)
  if (document.querySelector('.bar-departure') || getComputedStyle(entering).opacity !== '1')
    throw Error('control transition cleanup')
  quick('Color')
  if (options.querySelector('input[type=range],input[type=checkbox]')) throw Error('fixed mode shows timer')
  quick('Color')
  const marks = () => root.querySelectorAll('[data-laser] polyline')
  move(25)
  move(40)
  if (marks().length) throw Error('fixed trail without a press')
  move(60, 1)
  move(200, 1)
  move(240)
  await delay(1400)
  if (
    marks().length !== 1 ||
    marks()[0].getAttribute('stroke') !== '#af231f' ||
    marks()[0].getBBox().width !== 140
  )
    throw Error('fixed trail missing')
  quick('Goma del láser')
  move(130, 1)
  move(130)
  if (marks().length !== 2) throw Error('laser eraser did not split trail')
  quick('Estela fija')
  if (marks().length !== 2) throw Error('returning from laser eraser lost marks')
  quick('Limpiar estela')
  if (marks().length) throw Error('clear laser')
  move(40, 1)
  move(140, 1)
  move(150)
  quick('Punto')
  quick('Estela fija')
  move(70, 1)
  move(110, 1)
  move(120)
  await delay(320)
  if (marks().length !== 1 || marks()[0].getBBox().width !== 40 || root.querySelector('[data-laser-fade]'))
    throw Error('new trail lost on rapid switch')
  quick('Limpiar estela')
  for (const exit of [
    () => quick('Línea temporal'),
    () => quick('Punto'),
    () => command('p'),
    () => command('Escape'),
  ]) {
    if (!document.querySelector('#tools [data-command=laser].active')) command('l')
    quick('Estela fija')
    move(60, 1)
    move(200, 1)
    move(220)
    if (!marks().length) throw Error('new fixed trail missing')
    exit()
    const retiring = root.querySelector('[data-laser-fade]')
    if (motion) {
      if (!retiring) throw Error('fixed trail disappeared abruptly')
      await retiring.getAnimations()[0].ready
      await delay(80)
      const alpha = Number(getComputedStyle(retiring).opacity)
      if (alpha <= 0 || alpha >= 1) throw Error('fixed trail fade ' + alpha)
      await delay(240)
      if (retiring.isConnected) throw Error('stale trail')
    } else if (retiring) throw Error('unexpected motion')
    if (
      marks().length ||
      root.querySelector('[data-object]') ||
      !document.querySelector('#history [data-command=undo]').disabled
    )
      throw Error('laser escape or history')
  }
}

async function checkRotation(editor, assert) {
  const handle = (k) => editor.handles.querySelector('[data-handle="' + k + '"]')
  const pos = (k) => [handle(k).cx.baseVal.value, handle(k).cy.baseVal.value]
  const dist = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1])
  const frame = () => Array.from(editor.handles.querySelector('polygon').points, (p) => [p.x, p.y])
  const items = example().objects.filter((o) => o.type !== 'arrow')
  items.push(
    { type: 'emoji', id: 'face', glyph: '😀', x: 100, y: 70, w: 64, h: 64 },
    {
      type: 'image',
      id: 'png',
      src: 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAObaIXsAAAAASUVORK5CYII=',
      x: 10,
      y: 80,
      w: 90,
      h: 60,
    },
  )
  for (const obj of items) {
    editor.reset()
    editor.insert([obj])
    const [a, b, c] = frame()
    const center = a.map((v, i) => (v + c[i]) / 2)
    const origin = pos('rotate')
    assert(getComputedStyle(handle('rotate')).cursor.includes('data:image/svg+xml'), 'rotation cursor')
    editor.down(origin, 'rotate')
    for (const angle of [30, 45]) {
      const r = dist(center, origin),
        rad = (angle * Math.PI) / 180
      editor.move([center[0] + r * Math.sin(rad), center[1] - r * Math.cos(rad)])
      const [x, y, z] = frame()
      assert(
        Math.abs(dist(x, y) - dist(a, b)) < 0.01 &&
          Math.abs(dist(y, z) - dist(b, c)) < 0.01 &&
          Math.abs(Math.atan2(y[1] - x[1], y[0] - x[0]) - rad) < 0.001,
        'frame during rotation ' + obj.type,
      )
      assert(dist(z, pos('corner2')) < 0.01, 'detached grip')
    }
    editor.up()
    const rotated = editor.objects[0]
    assert(getComputedStyle(handle('corner2')).cursor === 'ns-resize', 'resize cursor ' + obj.type)
    const opposite = pos('corner0'),
      start = pos('corner2')
    editor.down(start, 'corner2')
    editor.move(start.map((v, i) => v + 0.5 * (v - opposite[i])))
    editor.up()
    assert(
      dist(opposite, pos('corner0')) < 0.01 && dist(pos('corner0'), pos('corner2')) > 1.4 * dist(a, c),
      'rotated resize ' + obj.type,
    )
    editor.undo()
    assert(editor.objects[0] === rotated, 'undo resize')
    editor.undo()
    assert(editor.objects[0] === obj, 'undo rotation')
    editor.undo(true)
    editor.undo(true)
    const saved = editor.objects[0]
    editor.reset(await importBoard(serialize(editor.doc)))
    editor.use('select')
    editor.select(editor.objects)
    editor.paint()
    assert(
      JSON.stringify(editor.objects[0]) === JSON.stringify(saved) && dist(opposite, pos('corner0')) < 0.01,
      'reopen rotation ' + obj.type,
    )
    if (['text', 'note'].includes(obj.type)) {
      const left = pos('left'),
        right = pos('right')
      editor.down(right, 'right')
      editor.move(right.map((v) => v + 20))
      editor.up()
      assert(
        dist(left, pos('left')) < 0.01 &&
          dist(
            right.map((v) => v + 20),
            pos('right'),
          ) < 0.01,
        'side grip',
      )
    }
  }
}

function checkScroll() {
  const surface = document.querySelector('#surface')
  const view = () => surface.children[1].getCTM()
  const scroll = (deltaY, extra = {}) =>
    surface.dispatchEvent(
      new WheelEvent('wheel', { deltaY, clientX: 300, clientY: 140, bubbles: true, cancelable: true, ...extra }),
    )
  const start = view().f
  for (const n of [1, 79, 80, 120, 250]) {
    const before = view().f
    scroll(n)
    if (view().a !== 1 || view().f !== before - n) throw Error('wheel changed zoom')
    scroll(-n)
  }
  for (const deltaMode of [1, 2]) {
    scroll(2, { deltaMode })
    if (view().a !== 1 || view().f >= start) throw Error('wheel units')
    scroll(-2, { deltaMode })
  }
  scroll(90, { shiftKey: true })
  if (view().e !== -90 || view().f !== start) throw Error('horizontal wheel')
  scroll(-90, { shiftKey: true })
  for (const modifier of ['ctrlKey', 'metaKey']) {
    scroll(-30, { [modifier]: true })
    if (view().a <= 1 || Math.abs(view().e + 300 * view().a - 300) > 0.001) throw Error('modified wheel')
    scroll(30, { [modifier]: true })
  }
}
