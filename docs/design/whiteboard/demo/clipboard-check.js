import { serialize } from './files.js'
import { example } from './example.js'
// Run against the actual editor in a fresh, disposable WebKit view.
export async function checkClipboard() {
  const root = document.querySelector('#surface')
  const objects = () => [...root.querySelectorAll('[data-object]')]
  const key = (key, metaKey = false) =>
    root.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, key, metaKey }))
  const paste = (data) => {
    if (!key('v', true)) throw Error('native paste shortcut intercepted')
    root.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }))
  }
  const checkPNG = async (count) => {
    const deadline = performance.now() + 2000
    while (objects().length < count && performance.now() < deadline) await new Promise(requestAnimationFrame)
    const image = objects().at(-1)?.querySelector('image')
    if (objects().length !== count || image?.getAttribute('href') !== canvas.toDataURL())
      throw Error('missing or wrong clipboard image')
  }
  const canvas = document.createElement('canvas')
  canvas.width = 60
  canvas.height = 35
  canvas.getContext('2d').fillRect(0, 0, 60, 35)
  const blob = await new Promise((resolve) => canvas.toBlob(resolve))
  const data = new DataTransfer()
  data.items.add(new File([blob], 'capture.png', { type: 'image/png' }))
  root.focus()
  paste(data)
  await checkPNG(1)
  key('z', true)
  if (objects().length) throw Error('undo first paste')
  key('g')
  key('F6')
  key(' ')
  const strip = document.querySelector('#quick')
  if (!strip.hidden || !document.querySelector('#tools [data-command=shape].active'))
    throw Error('collapse while drawing')
  if (
    !matchMedia('(prefers-reduced-motion: reduce)').matches &&
    (!strip.inert || !strip.getAnimations().some((a) => a.id === 'panel-out'))
  )
    throw Error('missing strip exit')
  for (let i = 0; i < 40; i++) key('ArrowRight')
  for (let i = 0; i < 30; i++) key('ArrowDown')
  key(' ')
  if (!strip.hidden) throw Error('reopened after drawing')
  document.querySelector('#tools [data-command=shape]').click()
  if (strip.hidden || strip.inert) throw Error('reopen active tool')
  key('Escape')
  root.dispatchEvent(
    new MouseEvent('contextmenu', {
      clientX: innerWidth / 2 + 12,
      clientY: innerHeight / 2 + 12,
      bubbles: true,
      cancelable: true,
    }),
  )
  const copy = new DataTransfer()
  root.dispatchEvent(new ClipboardEvent('copy', { clipboardData: copy, bubbles: true, cancelable: true }))
  paste(copy)
  if (objects().length !== 2 || !objects().every((n) => n.querySelector('rect')))
    throw Error('figure paste failed')
  const openClear = () => {
    if (!document.querySelector('#tools [data-command=eraser].active')) key('e')
    if (document.querySelector('#quick').hidden) key('e')
    document.querySelector('#quick [data-command=clear]').click()
    return document.querySelector('#clear-board[open]')
  }
  const original = objects()
    .map((n) => n.dataset.object)
    .join()
  openClear().querySelector('[aria-label=Cancelar]').click()
  if (
    objects()
      .map((n) => n.dataset.object)
      .join() !== original
  )
    throw Error('cancel clear')
  openClear().querySelector('[aria-label=Vaciar]').click()
  if (objects().length) throw Error('clear board')
  key('z', true)
  if (
    objects()
      .map((n) => n.dataset.object)
      .join() !== original
  )
    throw Error('undo clear')
  const emoji = new DataTransfer()
  emoji.setData('text/plain', '😀')
  paste(emoji)
  if (objects().length !== 3 || objects().at(-1).querySelector('text')?.textContent !== '😀')
    throw Error('emoji paste lost to old selection')
  key('z', true)
  document.querySelector('#tools [data-command=elements]').click()
  document.querySelector('.wx-tabs button:nth-child(2)').click()
  document.querySelector('.wx-emoji').click()
  if (objects().length !== 3 || objects().at(-1).textContent !== '😀') throw Error('emoji picker')
  key('z', true)
  const path = new DataTransfer()
  path.setData('text/plain', 'file:///test/board.lwboard')
  paste(path)
  if (objects().length !== 2 || !document.querySelector('#feedback').textContent.includes('Abrir archivo'))
    throw Error('file reference pasted an old selection')
  const sample = example()
  const board = new DataTransfer()
  board.items.add(new File([serialize(sample)], 'board.LWBOARD'))
  const waitFor = async (test) => {
    const deadline = performance.now() + 3000
    while (!test() && performance.now() < deadline) await new Promise(requestAnimationFrame)
    if (!test()) throw Error('board paste timed out: ' + document.querySelector('#feedback').textContent)
  }
  const link = new DataTransfer()
  const gifURL = new URL('/fixtures/transparent.gif?test=1', location.href).href
  link.setData('text/plain', gifURL)
  paste(link)
  await waitFor(() => objects().length === 3)
  const expected =
    'data:image/gif;base64,' +
    btoa(String.fromCharCode(...new Uint8Array(await (await fetch(gifURL)).arrayBuffer())))
  const checkGIF = () => {
    const image = objects().at(-1).querySelector('image')
    if (
      !image?.classList.contains('wx-animated') ||
      (!matchMedia('(prefers-reduced-motion: reduce)').matches && image.getAttribute('href') !== expected)
    )
      throw Error('GIF frames or transparency lost')
  }
  checkGIF()
  key('z', true)
  link.setData('text/plain', location.href)
  paste(link)
  await waitFor(() => document.querySelector('#feedback').textContent.includes('página web'))
  if (objects().length !== 2) throw Error('page URL pasted stale content')
  document.querySelector('#tools [data-command=image]').click()
  const url = document.querySelector('.wx-image-dialog input[type=url]')
  url.value = gifURL
  document.querySelector('.wx-image-dialog button[type=submit]').click()
  await waitFor(() => objects().length === 3)
  checkGIF()
  key('z', true)
  const invalid = new DataTransfer()
  invalid.items.add(new File(['{}'], 'invalid.lwboard'))
  paste(invalid)
  await waitFor(() => document.querySelector('#feedback').textContent.includes('no compatible'))
  if (objects().length !== 2 || document.querySelector('dialog[open]')) throw Error('invalid paste changed board')
  paste(board)
  await waitFor(() => document.querySelector('.wb-files[open]'))
  document.querySelector('.wb-files[open] .wb-files-actions button').click()
  if (objects().length !== 2) throw Error('cancel board paste')
  paste(data)
  await checkPNG(3)
  for (let i = 0; i < 3; i++) key('z', true)
  if (objects().length) throw Error('undo clipboard edits')
  paste(board)
  await waitFor(() => objects().length === sample.objects.length)
  if (!objects().every((node, i) => node.dataset.object === sample.objects[i].id)) throw Error('lost object ids')
  key('k')
  if (!document.querySelector('#quick [data-command=tape].active')) throw Error('tape shortcut')
  document.querySelector('#quick [aria-label="Quitar todas las cintas"]').click()
  if (
    objects()
      .map((n) => n.dataset.object)
      .join() !==
    sample.objects
      .filter((o) => o.type !== 'tape')
      .map((o) => o.id)
      .join()
  )
    throw Error('tape clear affected other items')
  key('z', true)
  if (objects().length !== sample.objects.length) throw Error('undo clear tapes')
  key('m')
  root.dispatchEvent(new MouseEvent('contextmenu', { clientX: 60, clientY: 390, bubbles: true, cancelable: true }))
  key('Escape')
  for (const [x, y, cursor] of [
    [350, 600, 'grab'],
    [80, 390, 'move'],
  ]) {
    root.dispatchEvent(new PointerEvent('pointermove', { clientX: x, clientY: y, bubbles: true }))
    if (root.style.cursor !== cursor || !document.querySelector('#tools [data-command=pan].active'))
      throw Error('hand hover ' + cursor)
  }
  key('v')
  // A previous panel near the right edge must not wrap the next bar during measurement.
  const context = document.querySelector('#context')
  const chooseAt = (clientX, clientY) => {
    root.dispatchEvent(new MouseEvent('contextmenu', { clientX, clientY, bubbles: true, cancelable: true }))
    key('Escape')
    if (
      !context.hidden &&
      !matchMedia('(prefers-reduced-motion: reduce)').matches &&
      !context.getAnimations().some((motion) => motion.id === 'options-in')
    )
      throw Error('missing selection fade')
    return [context.offsetLeft, context.offsetTop, context.offsetWidth, context.offsetHeight].join()
  }
  chooseAt(90, 390)
  chooseAt(12, 300)
  const first = chooseAt(410, 80)
  chooseAt(12, 300)
  chooseAt(840, 310)
  chooseAt(12, 300)
  if (first !== chooseAt(550, 80) || !context.querySelector('[data-picker=tips]'))
    throw Error('unstable connector toolbar')
  chooseAt(12, 300)
  // Tip changes should neither move the selection bar nor shift the open picker.
  root.dispatchEvent(
    new MouseEvent('contextmenu', { clientX: 503, clientY: 283, bubbles: true, cancelable: true }),
  )
  key('Escape')
  const press = (id, label) => document.querySelector('#' + id + ' [aria-label="' + label + '"]').click()
  const bar = document.querySelector('#context')
  const popup = document.querySelector('#options')
  press('context', 'Puntas')
  const position = () => [bar.offsetLeft, bar.offsetTop, popup.offsetLeft, popup.offsetTop].join()
  const originalPosition = position()
  for (const label of ['Inicio · Abierta', 'Final · Rellena', 'Final · Ninguna', 'Final · Abierta']) {
    press('options', label)
    if (popup.hidden || position() !== originalPosition) throw Error('tip picker moved')
  }
  if (objects()[6].querySelectorAll('polyline').length !== 2) throw Error('double-ended arrow')
  const straightPath = objects()[6].querySelector('path').getAttribute('d')
  press('context', 'Ortogonal')
  await new Promise((resolve) => setTimeout(resolve, 330))
  if (
    objects()[6].querySelector('path').getAttribute('d') === straightPath ||
    !root.querySelector('[data-handle="joint-1"]')
  )
    throw Error('diagonal conversion')
  root.dispatchEvent(new MouseEvent('contextmenu', { clientX: 490, clientY: 80, bubbles: true, cancelable: true }))
  key('Escape')
  press('context', 'Redondeo de codos')
  const radius = popup.querySelector('input[type=range]')
  const changeRadius = (value) => {
    radius.value = value
    radius.dispatchEvent(new Event('change'))
    return objects()[5].querySelector('path').getAttribute('d')
  }
  if (changeRadius(0).includes('Q') || !changeRadius(24).includes('Q')) throw Error('corner rounding')
  press('context', 'Recta')
  if (bar.querySelector('[data-picker=radius],[data-command=style]')) throw Error('irrelevant line controls')
  press('context', 'Ancho')
  const width = popup.querySelector('input[type=number]')
  width.value = 1
  width.dispatchEvent(new Event('change'))
  if (Math.abs(Number(objects()[5].querySelector('path').getAttribute('stroke-width')) - 96 / 25.4) > 0.01)
    throw Error('line width')
  key('Escape')
  for (let i = 0; i < 9; i++) key('z', true)
  if (objects()[6].querySelectorAll('polyline').length !== 1) throw Error('undo line edits')
  // Exercise the selection toolbar on a real opened board, including its anchored ellipse.
  for (const [name, x, y] of [
    ['Nota', 58, 360],
    ['Texto de prueba', 370, 456],
    ['Ejemplo', 833, 360],
  ]) {
    root.dispatchEvent(new MouseEvent('contextmenu', { clientX: x, clientY: y, bubbles: true, cancelable: true }))
    key('Escape')
    const element = () => objects().find((node) => node.textContent === name)
    const box = () => {
      const frame = element().querySelector('[data-lettering] svg')
      return {
        x: frame.x.baseVal.value,
        width: frame.width.baseVal.value,
        height: frame.height.baseVal.value,
        ink: frame.querySelector('text').getComputedTextLength(),
        font: frame.querySelector('text').getAttribute('font-size'),
      }
    }
    const before = box(),
      markup = element().outerHTML
    const connector = () => objects().at(-1).outerHTML
    const original = connector()
    if (name === 'Nota') {
      const note = new DataTransfer()
      root.dispatchEvent(new ClipboardEvent('copy', { clipboardData: note, bubbles: true, cancelable: true }))
      if (!note.getData('text/plain').includes('Nota')) throw Error('copy note')
      paste(emoji)
      if (objects().at(-1).textContent !== '😀') throw Error('stale note pasted')
      key('z', true)
      root.dispatchEvent(
        new MouseEvent('contextmenu', { clientX: x, clientY: y, bubbles: true, cancelable: true }),
      )
      key('Escape')
    }
    document.querySelector('#context [aria-label="Ajustar al contenido"]').click()
    await new Promise((r) => setTimeout(r, 85))
    const mid = box()
    await new Promise((r) => setTimeout(r, 240))
    const after = box()
    if (
      !matchMedia('(prefers-reduced-motion: reduce)').matches &&
      !(mid.width < before.width && mid.width > after.width && mid.font === before.font)
    )
      throw Error('abrupt fit ' + name + ' ' + JSON.stringify([before, mid, after]))
    if (
      after.width >= before.width ||
      after.ink !== before.ink ||
      after.font !== before.font ||
      after.ink > after.width ||
      element().textContent !== name
    )
      throw Error('fit ' + name + JSON.stringify([before, after]))
    if (name === 'Nota' && element().querySelectorAll('path').length !== 3) throw Error('lost fold')
    if (
      name === 'Ejemplo' &&
      (Math.abs(after.width / after.height - before.width / before.height) > 0.001 ||
        Math.abs(after.x + after.width / 2 - before.x - before.width / 2) > 0.01 ||
        connector() === original)
    )
      throw Error('ellipse aspect or routing')
    key('z', true)
    if (element().outerHTML !== markup || connector() !== original) throw Error('undo fit ' + name)
  }
}
