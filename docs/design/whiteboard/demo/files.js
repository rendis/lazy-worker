import { languages } from './code.js'
import { emojis } from './emoji.js'
import {
  createElement,
  Save,
  FolderOpen,
  File as FileIcon,
  ChevronRight,
  Download,
  Monitor,
  X,
  Trash2,
  RefreshCcw,
} from 'lucide'
import './files.css'

const maxFileBytes = 32 * 1024 * 1024
export const maxMediaBytes = 8 * 1024 * 1024
const invalid = (message = 'El archivo contiene datos de pizarra no válidos.') => {
  throw new Error(message)
}
const record = (value) => value !== null && typeof value === 'object' && !Array.isArray(value)
const between = (value, min, max) => Number.isFinite(value) && value >= min && value <= max
const coordinate = (value) => between(value, -1e12, 1e12)
const color = (value) => typeof value === 'string' && /^#[a-f\d]{6}$/i.test(value)
const id = (value) => typeof value === 'string' && /^[a-z0-9_-]{1,128}$/i.test(value)
const finiteSize = (width, height) =>
  width > 0 && height > 0 && width <= 8192 && height <= 8192 && width * height <= 16_777_216

export function validateMedia(src) {
  const bad = () => invalid('Imagen dañada, demasiado grande o de formato no compatible.')
  if (typeof src !== 'string' || src.length > 4 * Math.ceil(maxMediaBytes / 3) + 32) bad()
  const prefix = /^data:image\/(png|jpeg|gif|webp);base64,/.exec(src)
  if (!prefix) bad()
  const data = src.slice(prefix[0].length)
  if (!data.length || data.length % 4 || !/^[A-Za-z0-9+/]+={0,2}$/.test(data)) bad()
  const bytes = atob(data)
  const end = bytes.length
  if (end > maxMediaBytes) bad()
  const byte = (i) => bytes.charCodeAt(i)
  const be16 = (i) => byte(i) * 256 + byte(i + 1)
  const le16 = (i) => byte(i) + byte(i + 1) * 256
  const le24 = (i) => le16(i) + byte(i + 2) * 65536
  const le32 = (i) => le24(i) + byte(i + 3) * 16777216
  const be32 = (i) => be16(i) * 65536 + be16(i + 2)
  let width, height
  switch (prefix[1]) {
    case 'png': {
      if (bytes.slice(0, 8) !== '\x89PNG\r\n\x1a\n' || be32(8) !== 13 || bytes.slice(12, 16) !== 'IHDR') bad()
      width = be32(16)
      height = be32(20)
      let offset = 8
      while (offset + 12 <= end) {
        const length = be32(offset)
        const kind = bytes.slice(offset + 4, offset + 8)
        if (kind === 'acTL') bad()
        offset += 12 + length
        if (offset > end) bad()
        if (kind === 'IEND') break
      }
      if (offset !== end || bytes.slice(-8, -4) !== 'IEND') bad()
      break
    }
    case 'jpeg': {
      if (be16(0) !== 0xffd8) bad()
      let offset = 2
      while (offset + 4 <= end && byte(offset++) === 255) {
        while (byte(offset) === 255) offset++
        const marker = byte(offset++)
        const length = be16(offset)
        if (length < 2 || offset + length > end || marker === 0xda) bad()
        if ([0xc0, 0xc1, 0xc2].includes(marker)) {
          height = be16(offset + 3)
          width = be16(offset + 5)
          break
        }
        offset += length
      }
      break
    }
    case 'webp': {
      if (bytes.slice(0, 4) !== 'RIFF' || bytes.slice(8, 12) !== 'WEBP' || le32(4) + 8 !== end) bad()
      for (let i = 12; i + 8 <= end;) {
        const kind = bytes.slice(i, i + 4)
        const length = le32(i + 4)
        const start = i + 8
        i = start + length + (length % 2)
        if (i > end || kind === 'ANIM' || kind === 'ANMF') bad()
        if (kind === 'VP8X') {
          if (length < 10 || byte(start) & 2 || !finiteSize(le24(start + 4) + 1, le24(start + 7) + 1)) bad()
        } else if (kind === 'VP8L') {
          if (length < 5 || byte(start) !== 0x2f) bad()
          width = (le16(start + 1) & 0x3fff) + 1
          height = ((le24(start + 2) >> 6) & 0x3fff) + 1
        } else if (kind === 'VP8 ') {
          if (length < 10 || bytes.slice(start + 3, start + 6) !== '\x9d\x01\x2a') bad()
          width = le16(start + 6) & 0x3fff
          height = le16(start + 8) & 0x3fff
        }
        if (width !== undefined && !finiteSize(width, height)) bad()
      }
      break
    }
    case 'gif': {
      if (!['GIF87a', 'GIF89a'].includes(bytes.slice(0, 6))) bad()
      width = le16(6)
      height = le16(8)
      const table = (packed) => (packed & 128 ? 3 * 2 ** ((packed & 7) + 1) : 0)
      let i = 13 + table(byte(10))
      let frames = 0
      while (i < end) {
        const tag = byte(i++)
        if (tag === 0x3b) break
        if (tag === 0x2c) {
          if (i + 10 > end || le16(i) + le16(i + 4) > width || le16(i + 2) + le16(i + 6) > height) bad()
          if (++frames > 120 || frames * width * height > 67_108_864)
            invalid('El GIF supera el límite de 120 cuadros o 67 millones de píxeles acumulados.')
          i += 10 + table(byte(i + 8))
        } else if (tag === 0x21) {
          i++
        } else bad()
        while (i < end && byte(i)) i += 1 + byte(i)
        if (++i > end) bad()
      }
      if (!frames || i !== end || byte(end - 1) !== 0x3b) bad()
      break
    }
  }
  if (!finiteSize(width, height)) bad()
  return { width, height }
}

const types = ['pen', 'pencil', 'highlight', 'tape', 'shape', 'arrow', 'text', 'note', 'image', 'emoji']
const strokes = ['pen', 'pencil', 'highlight', 'tape', 'arrow']
const point = (p) => Array.isArray(p) && p.length >= 2 && p.length <= 4 && p.every(coordinate)
const plainKeys = (value, allowed) => record(value) && Object.keys(value).every((k) => allowed.includes(k))
const validName = (s) =>
  typeof s === 'string' && s.trim().length && s.length <= 120 && !/[\u0000-\u001f\u007f]/.test(s)

export function validate(doc) {
  if (!plainKeys(doc, ['name', 'objects', 'viewport', 'paper']) || !validName(doc.name)) invalid()
  if (
    !plainKeys(doc.paper, ['pattern', 'color']) ||
    !['plain', 'dots', 'grid'].includes(doc.paper.pattern) ||
    !color(doc.paper.color)
  )
    invalid()
  if (
    !plainKeys(doc.viewport, ['x', 'y', 'zoom']) ||
    !coordinate(doc.viewport.x) ||
    !coordinate(doc.viewport.y) ||
    !between(doc.viewport.zoom, 0.00001, 64)
  )
    invalid()
  if (!Array.isArray(doc.objects) || doc.objects.length > 10000) invalid()
  const ids = new Set()
  let points = 0,
    characters = 0,
    pixels = 0,
    mediaChars = 0
  for (const obj of doc.objects) {
    if (
      !record(obj) ||
      (!types.includes(obj.type) && obj.type !== 'equation') ||
      !id(obj.id) ||
      ids.has(obj.id) ||
      Object.keys(obj).length > 100
    )
      invalid()
    ids.add(obj.id)
    if (strokes.includes(obj.type)) {
      if (!Array.isArray(obj.points) || !obj.points.length) invalid()
    } else if (![obj.x, obj.y].every(coordinate) || ![obj.w, obj.h].every((s) => between(s, 0, 1e9))) invalid()
    if (
      obj.type === 'emoji' &&
      (typeof obj.glyph !== 'string' || !obj.glyph || emojis(obj.glyph)[0] !== obj.glyph)
    )
      invalid()
    if (obj.type === 'image') {
      if (typeof obj.src !== 'string' || (mediaChars += obj.src.length) > maxFileBytes) invalid()
      const { width, height } = validateMedia(obj.src)
      if ((pixels += width * height) > 64_000_000) invalid('La pizarra contiene demasiados píxeles de imagen.')
    }
    for (const [key, value] of Object.entries(obj)) {
      if (
        ['__proto__', 'constructor', 'prototype', 'style', 'href', 'innerHTML', 'outerHTML'].includes(key) ||
        /^on/i.test(key)
      )
        invalid()
      if (['text', 'label', 'comment', 'font'].includes(key) && typeof value !== 'string') invalid()
      if (
        ['locked', 'filled', 'bold', 'italic', 'underline', 'strike', 'straight', 'revealed'].includes(key) &&
        typeof value !== 'boolean'
      )
        invalid()
      if (['angle', 'frameAngle', 'x', 'y', 'w', 'h'].includes(key) && !coordinate(value)) invalid()
      if (
        ['fillOpacity', 'sharpness', 'speed', 'pressure', 'stability', 'latency'].includes(key) &&
        !between(value, 0, 1)
      )
        invalid()
      if (key === 'borderDash' && !['solid', 'dash', 'dot'].includes(value)) invalid()
      if (key === 'borderWidth' && !between(value, 0, 4)) invalid()
      if (key === 'borderColor' && !color(value)) invalid()
      if (key === 'lineHeight' && !between(value, 0, 4)) invalid()
      if (
        key === 'language' &&
        (obj.type !== 'text' || (value !== '' && value !== 'auto' && !languages.includes(value)))
      )
        invalid()
      if (key === 'marks') {
        if (
          obj.type !== 'text' ||
          !Array.isArray(value) ||
          value.length > 100001 ||
          !value.every((n) => Number.isInteger(n) && n >= 0 && n <= 100000)
        )
          invalid()
        continue
      }
      if (key === 'src') {
        if (obj.type !== 'image') invalid()
        continue
      }
      if (key === 'points' || key === 'rawPoints' || key === 'elbowPoints') {
        if (!Array.isArray(value) || (points += value.length) > 500000 || !value.every(point)) invalid()
      } else if (key === 'start' || key === 'end') {
        if (
          value !== null &&
          (!plainKeys(value, ['id', 'edge', 't']) ||
            !id(value.id) ||
            !(Number.isInteger(value.edge) && between(value.edge, 0, 9)) ||
            !between(value.t, 0, 1))
        )
          invalid()
      } else if (key === 'bend') {
        if (value !== null && !point(value)) invalid()
      } else if (['color', 'colorPaper', 'textPaper', 'textColor', 'fill'].includes(key)) {
        if (!(key === 'fill' && value === 'none') && !color(value)) invalid()
      } else if (key === 'groupId') {
        if (!id(value)) invalid()
      } else if (key === 'link') {
        if (value && !id(value)) invalid()
      } else if (key === 'width' || key === 'size') {
        if (!between(value, 0.01, 4096)) invalid()
      } else if (key === 'opacity') {
        if (!between(value, 0, 1)) invalid()
      } else if (typeof value === 'string') {
        if (value.length > 100000 || (characters += value.length) > 2_000_000) invalid()
      } else if (typeof value !== 'boolean' && !coordinate(value) && value !== null) invalid()
    }
  }
  // Preserve labels in older v1 boards without carrying a retired tool into the editor.
  if (doc.objects.some((o) => o.type === 'equation'))
    return {
      ...doc,
      objects: doc.objects.map((o) => (o.type === 'equation' ? { ...o, type: 'text' } : o)),
    }
  return doc
}

function database() {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open('lazy-worker-whiteboard-library', 1)
    request.onupgradeneeded = () => {
      request.result.createObjectStore('boards', { keyPath: 'name' }).createIndex('recent', 'recent')
    }
    request.onblocked = () => reject(new Error('Cierra las otras pestañas de la pizarra y reintenta.'))
    request.onerror = () => reject(request.error)
    request.onsuccess = () => resolve(request.result)
  })
}

async function transaction(mode, task) {
  const db = await database()
  try {
    return await new Promise((resolve, reject) => {
      const tx = db.transaction('boards', mode)
      let result
      tx.oncomplete = () => resolve(result)
      tx.onabort = () => reject(tx.error || new Error('La operación se ha cancelado.'))
      task(tx.objectStore('boards'), (value) => {
        result = value
      })
    })
  } finally {
    db.close()
  }
}

function names() {
  return transaction('readonly', (boards, done) => {
    const rows = []
    const request = boards.index('recent').openKeyCursor(null, 'prev')
    request.onsuccess = () => {
      const cursor = request.result
      if (!cursor) {
        done(rows)
        return
      }
      rows.push(cursor.primaryKey)
      cursor.continue()
    }
  })
}

function readBoard(name) {
  return transaction('readwrite', (boards, done) => {
    const request = boards.get(name)
    request.onsuccess = () => {
      const row = request.result
      if (row) {
        row.recent = Date.now()
        boards.put(row)
        done(row.document)
      }
    }
  })
}

export function serialize(doc) {
  const blob = new Blob([JSON.stringify({ format: 'lwboard', version: 1, document: validate(doc) })], {
    type: 'application/json',
  })
  if (blob.size > maxFileBytes) invalid('La pizarra supera el límite de 32 MiB.')
  return blob
}

export async function importBoard(file) {
  if (file.size > maxFileBytes) invalid('El archivo supera el límite de 32 MiB.')
  const wrapper = JSON.parse(await file.text())
  if (
    !plainKeys(wrapper, ['format', 'version', 'document']) ||
    wrapper.format !== 'lwboard' ||
    wrapper.version !== 1
  )
    invalid('Formato o versión de pizarra no compatible.')
  const doc = validate(wrapper.document)
  for (const obj of doc.objects) {
    if (obj.type !== 'image') continue
    const image = new Image()
    image.src = obj.src
    try {
      await image.decode()
    } catch {
      invalid('El archivo contiene una imagen dañada.')
    }
  }
  return doc
}

const el = (tag, label) => {
  const node = document.createElement(tag)
  if (label !== undefined) node.textContent = label
  return node
}

export function files(action, doc, callbacks) {
  const dialog = el('dialog')
  dialog.className = 'wb-files'
  const form = el('form')
  const title = el(
    'h2',
    { open: 'Abrir pizarra', save: 'Guardar pizarra', finish: '¿Guardar los cambios?' }[action],
  )
  title.prepend(createElement(action === 'open' ? FolderOpen : Save))
  title.id = 'wb-files-title'
  dialog.setAttribute('aria-labelledby', title.id)
  const content = el('div')
  const message = el('p')
  message.className = 'wb-files-status'
  message.setAttribute('role', 'status')
  const footer = el('div')
  footer.className = 'wb-files-actions'
  form.append(title)
  if (action === 'finish') form.append(el('p', 'Guarda la pizarra antes de terminar.'))
  form.append(content, message, footer)
  dialog.append(form)
  document.body.append(dialog)
  let busy = false
  let confirmation
  const dismissConfirmation = () => {
    confirmation?.remove()
    confirmation = null
  }
  function confirmAt(button, question, verb, onConfirm) {
    dismissConfirmation()
    confirmation = el('div')
    confirmation.className = 'wb-files-confirm'
    const yes = makeButton(verb, () => {
      dismissConfirmation()
      onConfirm()
    })
    const no = makeButton('Cancelar', () => {
      dismissConfirmation()
      button.focus()
    })
    confirmation.append(el('strong', question), yes, no)
    dialog.append(confirmation)
    const anchor = button.getBoundingClientRect()
    const bounds = dialog.getBoundingClientRect()
    const above = anchor.top - bounds.top - confirmation.offsetHeight - 4
    const below = anchor.bottom - bounds.top + 4
    confirmation.style.top =
      dialog.scrollTop +
      Math.max(0, above >= 0 ? above : Math.min(below, bounds.height - confirmation.offsetHeight)) +
      'px'
    confirmation.style.right = Math.max(4, bounds.right - anchor.right) + 'px'
    no.focus()
  }
  const makeButton = (label, fn) => {
    const button = el('button', label)
    const icon = { Cancelar: X, Eliminar: Trash2, Descartar: Trash2, Reemplazar: RefreshCcw }[label]
    if (Array.isArray(icon)) button.prepend(createElement(icon))
    button.type = 'button'
    button.addEventListener('click', () => {
      if (!busy) fn(button)
    })
    return button
  }
  function error(err) {
    const text =
      err.name === 'QuotaExceededError'
        ? 'Sin espacio en este navegador. Puedes descargar una copia.'
        : err.name === 'SyntaxError'
          ? 'El archivo no contiene JSON válido.'
          : err.name === 'Error'
            ? err.message
            : 'No se ha podido completar la operación. Vuelve a intentarlo.'
    message.textContent = text
    callbacks.error?.(text)
  }
  async function run(fn) {
    if (busy) return
    busy = true
    form.setAttribute('aria-busy', 'true')
    try {
      await fn()
    } catch (err) {
      error(err)
    } finally {
      busy = false
      form.removeAttribute('aria-busy')
    }
  }
  dialog.addEventListener('cancel', (event) => {
    if (busy || confirmation) event.preventDefault()
    if (confirmation) dismissConfirmation()
  })
  dialog.addEventListener('close', () => dialog.remove(), { once: true })
  const cancel = makeButton('Cancelar', () => dialog.close())
  footer.append(cancel)
  form.addEventListener('submit', (event) => event.preventDefault())
  if (action === 'open') {
    const picker = el('input')
    picker.type = 'file'
    picker.hidden = true
    picker.accept = '.lwboard,application/json'
    picker.onchange = () =>
      run(async () => {
        const file = picker.files[0]
        picker.value = ''
        if (!file) return
        const opened = await importBoard(file)
        callbacks.opened(opened)
        dialog.close()
      })
    const choose = makeButton('Abrir archivo…', () => picker.click())
    choose.prepend(createElement(FolderOpen))
    choose.autofocus = true
    choose.className = 'wb-files-primary'
    footer.append(picker, choose)
    const list = el('ul')
    content.append(el('h3', 'Recientes'), list)
    const empty = () => {
      if (!list.childElementCount) list.append(el('li', 'Aún no hay pizarras guardadas.'))
    }
    names()
      .then((rows) => {
        for (const name of rows) {
          const item = el('li')
          const open = makeButton('', () =>
            run(async () => {
              const board = await readBoard(name)
              if (!board) invalid('Ya no se encuentra esta pizarra.')
              callbacks.opened(validate(board))
              dialog.close()
            }),
          )
          open.append(createElement(FileIcon), el('span', name), createElement(ChevronRight))
          open.title = 'Abrir ' + name
          open.setAttribute('aria-label', open.title)
          const remove = makeButton('', (button) =>
            confirmAt(button, '¿Eliminar «' + name + '» del navegador?', 'Eliminar', () =>
              run(async () => {
                await transaction('readwrite', (boards) => boards.delete(name))
                item.remove()
                empty()
                choose.focus()
              }),
            ),
          )
          remove.append(createElement(Trash2))
          remove.title = 'Eliminar ' + name
          remove.setAttribute('aria-label', remove.title)
          item.append(open, remove)
          list.append(item)
        }
        empty()
      })
      .catch(() => {
        message.textContent = 'La biblioteca no está disponible. Puedes abrir un archivo.'
      })
  } else {
    const label = el('label', 'Nombre de la pizarra')
    const input = el('input')
    input.autocomplete = 'off'
    input.setAttribute('data-1p-ignore', '')
    input.maxLength = 120
    input.required = true
    input.value =
      doc.name || 'Pizarra ' + new Intl.DateTimeFormat('es', { dateStyle: 'medium' }).format(new Date())
    label.append(input)
    content.append(label)
    const current = () => ({ ...doc, name: input.value.trim() })
    const save = makeButton('Guardar en el navegador', () => store(false))
    save.className = 'wb-files-primary'
    function store(overwrite) {
      run(async () => {
        const board = current()
        serialize(board)
        const row = { name: board.name, recent: Date.now(), document: board }
        try {
          await transaction('readwrite', (boards) => (overwrite ? boards.put(row) : boards.add(row)))
        } catch (err) {
          if (err.name !== 'ConstraintError') throw err
          confirmAt(save, '¿Reemplazar la copia de «' + board.name + '»?', 'Reemplazar', () =>
            store(input.value.trim() === board.name),
          )
          return
        }
        callbacks.saved(board.name)
        dialog.close()
      })
    }
    input.addEventListener('keydown', (event) => {
      if (event.key === 'Enter' && !event.isComposing) {
        event.preventDefault()
        save.click()
      }
    })
    const download = makeButton('Descargar .lwboard', () =>
      run(async () => {
        const board = current()
        const blob = serialize(board)
        const href = URL.createObjectURL(blob)
        const anchor = el('a')
        anchor.href = href
        anchor.download = board.name.replace(/[<>:"/\\|?*]/g, '-') + '.lwboard'
        document.body.append(anchor)
        anchor.click()
        anchor.remove()
        setTimeout(() => URL.revokeObjectURL(href), 60000)
        message.textContent = 'Descarga solicitada.'
      }),
    )
    download.prepend(createElement(Download))
    save.prepend(createElement(Monitor))
    const destinations = el('div')
    destinations.className = 'wb-destinations'
    destinations.append(save, download)
    content.append(destinations)
    if (action === 'finish')
      footer.append(
        makeButton('Descartar', (button) =>
          confirmAt(button, '¿Descartar los cambios sin guardar?', 'Descartar', () => {
            callbacks.discard()
            dialog.close()
          }),
        ),
      )
    input.autofocus = true
  }
  dialog.showModal()
}
