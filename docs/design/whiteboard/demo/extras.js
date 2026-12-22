import { segment } from './bar-motion.js'
import { emojis } from './emoji.js'
import { iconField } from './icon-field.js'
import { readPreferences, savePreferences } from './preferences.js'
import { showDegrees, signedDegrees } from './rotation.js'
import { showMedia } from './media.js'
import { world } from './drawing.js'
import {
  createElement,
  X,
  Upload,
  ArrowRight,
  Link2,
  Clipboard,
  Move,
  MoveHorizontal,
  RotateCw,
  Layers,
  History,
  Sticker,
  Smile,
  Image as ImageIcon,
  Plus,
} from 'lucide'
import { validate, validateMedia, maxMediaBytes } from './files.js'
import './extras.css'

const savedElementsKey = 'lw-whiteboard.elements.v1'
const recent = []
let modal, ruler
function el(tag, className, content) {
  const node = document.createElement(tag)
  if (className) node.className = className
  if (content !== undefined) node.textContent = content
  return node
}

function button(label, action, icon, onlyIcon = false) {
  const node = el('button', 'wx-button')
  node.type = 'button'
  if (icon) {
    const svg = createElement(icon)
    svg.setAttribute('aria-hidden', 'true')
    node.append(svg)
  }
  if (onlyIcon) {
    node.setAttribute('aria-label', label)
    node.title = label
  } else node.append(document.createTextNode(label))
  node.onclick = action
  return node
}

function dialog(title, icon) {
  if (modal) {
    modal.close()
    modal.remove()
  }
  const panel = el('dialog', 'wx-dialog')
  modal = panel
  const top = el('div', 'wx-heading')
  const heading = el('h2', '', title)
  heading.prepend(createElement(icon))
  heading.id = 'wx-dialog-title'
  panel.setAttribute('aria-labelledby', heading.id)
  top.append(
    heading,
    button('Cerrar', () => panel.close(), X, true),
  )
  panel.append(top)
  panel.addEventListener('close', () => {
    panel.remove()
    if (modal === panel) modal = null
  })
  panel.addEventListener('keydown', (event) => event.stopPropagation())
  panel.addEventListener('click', (event) => {
    if (event.target === panel && !inside(panel.getBoundingClientRect(), event)) panel.close()
  })
  document.body.append(panel)
  panel.showModal()
  return panel
}

function inside(rect, event) {
  return (
    event.clientX >= rect.left &&
    event.clientX <= rect.right &&
    event.clientY >= rect.top &&
    event.clientY <= rect.bottom
  )
}

function sticker(name, paint, color) {
  const canvas = el('canvas')
  canvas.width = canvas.height = 192
  const ctx = canvas.getContext('2d')
  ctx.scale(2, 2)
  ctx.lineWidth = 3
  ctx.fillStyle = color
  ctx.strokeStyle = '#303e38'
  ctx.lineJoin = ctx.lineCap = 'round'
  paint(ctx)
  return { name, src: canvas.toDataURL(), w: 112, h: 112 }
}

function shape(ctx, path, fill = true) {
  const outline = new Path2D(path)
  if (fill) ctx.fill(outline)
  ctx.stroke(outline)
}

let stickers
function samples() {
  return (stickers ??= [
    sticker(
      'Destello',
      (ctx) => shape(ctx, 'M49 7 Q54 39 83 46 Q53 52 47 86 Q42 55 13 48 Q43 41 49 7Z'),
      '#ffd358',
    ),
    sticker(
      'Hoja',
      (ctx) => {
        shape(ctx, 'M16 72 Q8 26 76 13 Q91 69 34 76Z')
        shape(ctx, 'M16 83 Q36 61 64 32 M34 62 L33 43 M46 50 L63 49', false)
      },
      '#94c4a1',
    ),
    sticker(
      'Idea',
      (ctx) => {
        shape(ctx, 'M32 62 C32 52 22 50 23 35 Q24 14 47 14 Q74 14 74 36 C74 50 62 54 61 64 L32 64Z')
        shape(ctx, 'M35 70 L58 70 M39 77 L54 77 M42 83 L50 83 M42 62 L37 40 L47 46 L57 40 L52 62', false)
      },
      '#ffd358',
    ),
    sticker(
      'Corazón',
      (ctx) => shape(ctx, 'M47 80 C37 72 8 54 10 34 C12 14 35 10 47 29 C65 6 89 17 86 38 Q84 57 47 80Z'),
      '#f39e92',
    ),
    sticker(
      'Mensaje',
      (ctx) => {
        shape(
          ctx,
          'M18 20 Q45 13 74 18 Q84 20 83 33 L80 62 Q80 68 70 69 L43 70 L26 83 L28 69 Q12 71 12 57 L13 32 Q13 23 18 20Z',
        )
        shape(ctx, 'M27 38 L69 34 M27 49 L58 47', false)
      },
      '#a9c4e0',
    ),
    sticker(
      'Hecho',
      (ctx) => {
        shape(
          ctx,
          'M48 9 L59 16 L72 16 L76 29 L86 39 L81 52 L82 65 L68 71 L60 82 L46 79 L33 84 L24 72 L13 67 L15 52 L10 40 L21 30 L24 17 L37 17Z',
        )
        shape(ctx, 'M29 47 L42 59 L66 31', false)
      },
      '#9bd4c1',
    ),
    ...[
      ['Estrella', '#ffcf5c', 'M48 6 60 34 90 37 67 57 74 87 48 71 21 87 29 57 6 37 36 34Z'],
      ['Rayo', '#ffb955', 'M46 7H75L53 40H78L25 90 39 56H17Z'],
      ['Bandera', '#fa9386', 'M22 14Q40 3 53 15T83 15V52Q67 64 51 52T22 52Z', 'M22 11V86M11 86H33'],
      ['Atención', '#ffd569', 'M42 16Q48 5 54 16L88 76Q91 83 82 83H14Q5 83 8 76Z', 'M48 36V55M48 65V68'],
      ['Pregunta', '#bcadf4', 'M48 8a40 40 0 1 1-.1 0Z', 'M34 37C35 14 71 24 60 41Q57 45 48 50V57M48 68V70'],
      ['Favorito', '#f4a4be', 'M22 11H74V86L48 65 22 86Z', 'M35 32H61M35 43H52'],
      ['Sonrisa', '#ffdc77', 'M48 8a40 40 0 1 1-.1 0Z', 'M33 33V40M63 33V40M27 55Q48 80 69 55'],
      ['Nube', '#abdafa', 'M22 73C-2 70 6 39 22 39C22 7 69 7 70 38C96 36 96 75 71 73Z'],
      [
        'Sol',
        '#ffca5e',
        'M48 22a26 26 0 1 1-.1 0Z',
        'M48 5V15M48 81V91M5 48H15M81 48H91M17 17L24 24M72 72L79 79M17 79L24 72M72 24L79 17',
      ],
      ['Luna', '#c6b5fa', 'M63 10C22 42 57 81 84 60C60 112 -4 73 17 31Q32 5 63 10Z'],
      [
        'Café',
        '#e6b28e',
        'M13 33H68V57Q68 79 43 79H38Q13 79 13 57Z',
        'M68 39C96 35 94 65 68 64M29 24Q23 17 29 9M47 24Q41 17 47 9M12 85H75',
      ],
      ['Ubicación', '#f69083', 'M48 88Q15 52 15 37A33 33 0 0 1 81 37Q81 52 48 88Z', 'M48 23a14 14 0 1 1-.1 0Z'],
      [
        'Objetivo',
        '#f5a6a0',
        'M47 12a37 37 0 1 1-.1 0Z',
        'M47 25a24 24 0 1 1-.1 0ZM47 39a10 10 0 1 1-.1 0ZM47 49L85 10M73 22V7M73 22H89',
      ],
      ['Avión', '#a5d5ed', 'M7 42 88 9 60 85 43 59 25 74 28 51Z', 'M28 51L88 9 43 59M28 51L25 74'],
      ['Calendario', '#b5dbc1', 'M12 20H84V83H12Z', 'M12 35H84M29 10V26M67 10V26M31 57L43 68 65 46'],
      [
        'Progreso',
        '#92dbcb',
        'M12 59H30V83H12ZM39 42H57V83H39ZM66 28H84V83H66Z',
        'M10 43L34 23 45 29 70 8M56 8H70V19',
      ],
      ['Flecha derecha', '#93c9ee', 'M9 32H51V12L89 48 51 84V64H9Z'],
      ['Pausa', '#d5baf2', 'M48 8a40 40 0 1 1-.1 0Z', 'M33 29H41V67H33ZM55 29H63V67H55Z'],
    ].map(([name, fill, outline, detail]) =>
      sticker(
        name,
        (ctx) => {
          shape(ctx, outline)
          if (detail) shape(ctx, detail, false)
        },
        fill,
      ),
    ),
  ])
}

function savedElements() {
  try {
    const saved = JSON.parse(localStorage.getItem(savedElementsKey) || '[]')
    return Array.isArray(saved)
      ? saved.filter((entry) => typeof entry?.name === 'string' && Array.isArray(entry.objects))
      : []
  } catch {
    return []
  }
}

// Keep media out of synchronous control storage and the named board library.
function recentStorage(write) {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open('lw-board-recent-elements', 1)
    req.onupgradeneeded = () => req.result.createObjectStore('entries')
    req.onerror = () => reject(req.error)
    req.onsuccess = () => {
      const db = req.result
      const tx = db.transaction('entries', write ? 'readwrite' : 'readonly')
      const store = tx.objectStore('entries')
      const operation = write ? store.put(write, 'recent') : store.get('recent')
      tx.oncomplete = () => resolve(operation.result)
      tx.onabort = () => reject(tx.error)
      db.close()
    }
  })
}
function safeEntry(entry) {
  if (typeof entry?.name !== 'string' || entry.name.length > 512) return false
  if (entry.glyph) return typeof entry.glyph === 'string' && emojis(entry.glyph)[0] === entry.glyph
  if (!entry.src) return Array.isArray(entry.objects)
  try {
    validateMedia(entry.src)
    return [entry.w, entry.h].every((n) => Number.isFinite(n) && n > 0 && n <= 8192)
  } catch {
    return false
  }
}
const ready = recentStorage()
  .then((saved) => {
    if (Array.isArray(saved)) for (const entry of saved.slice(0, 12)) if (safeEntry(entry)) recent.push(entry)
  })
  .catch(() => {})
function remember(entry, api) {
  ready
    .then(() => {
      const index = recent.findIndex(
        (item) =>
          item === entry || (entry.glyph && entry.glyph === item.glyph) || (entry.src && item.src === entry.src),
      )
      if (index !== -1) recent.splice(index, 1)
      recent.unshift(entry)
      let bytes = 0
      for (let i = 0; i < recent.length; i++) {
        bytes += recent[i].src?.length || recent[i].glyph?.length || JSON.stringify(recent[i].objects).length
        if (i >= 12 || bytes > 16 * 1024 * 1024) {
          recent.length = i
          break
        }
      }
      return recentStorage(structuredClone(recent))
    })
    .catch(() => api.toast('No se pudo guardar el historial de elementos'))
}

function place(api, entry) {
  if (entry.glyph) api.insertEmoji([entry.glyph])
  else if (entry.objects) {
    const group = validate({
      name: entry.name,
      objects: entry.objects,
      viewport: { x: 0, y: 0, zoom: 1 },
      paper: { color: '#faf9f5', pattern: 'dots' },
    })
    api.insertGroup(structuredClone(group.objects))
  } else api.insertImage(entry.src, entry.w, entry.h)
  remember(entry, api)
}

// DataTransfer files are only readable while the paste event is dispatching.
export function pastedFiles(data) {
  if (data.files.length) return Array.from(data.files)
  return Array.from(data.items)
    .filter((item) => item.kind === 'file')
    .map((item) => item.getAsFile())
    .filter(Boolean)
}

const directURL = (text) => (/^https?:\/\/\S+$/i.test(text.trim()) ? text.trim() : undefined)

export function pastedImage(data, files) {
  return (
    files.find((file) => file.type.startsWith('image/')) ??
    directURL(data.getData('text/plain')) ??
    directURL(data.getData('text/uri-list'))
  )
}

export async function readClipboard() {
  const items = await navigator.clipboard.read()
  for (const item of items) {
    const type = item.types.find((mime) => /^image\/(png|jpeg|gif|webp)$/.test(mime))
    if (type) return { image: await item.getType(type) }
  }
  if (items.some((item) => item.types.some((type) => type.startsWith('image/'))))
    throw new Error('Formato de imagen no compatible.')
  for (const item of items) {
    if (item.types.includes('text/plain')) {
      const text = await (await item.getType('text/plain')).text()
      return { text, image: directURL(text) }
    }
  }
  return {}
}

// Keep the original bytes, including GIF frames and transparency. Never proxy a blocked request.
async function fetchImage(text) {
  let url
  try {
    url = new URL(text)
  } catch {}
  if (!url || !directURL(text) || url.username || url.password)
    throw new Error('Usa una URL directa http o https sin credenciales.')
  const controller = new AbortController()
  const timer = setTimeout(() => controller.abort(), 15000)
  try {
    const response = await fetch(url, {
      credentials: 'omit',
      referrerPolicy: 'no-referrer',
      signal: controller.signal,
    })
    if (!response.ok)
      throw new Error('El servidor respondió con HTTP ' + response.status + '. Prueba con un archivo local.')
    const type = response.headers.get('content-type')?.split(';')[0].trim().toLowerCase()
    if (!/^image\/(png|jpeg|webp|gif)$/.test(type))
      throw new Error('La URL debe devolver una imagen PNG, JPEG, WebP o GIF, no una página web.')
    const reader = response.body?.getReader()
    if (!reader) throw new Error('El servidor no devolvió una imagen.')
    const parts = []
    let bytes = 0
    while (true) {
      const { value, done } = await reader.read()
      if (done) break
      bytes += value.byteLength
      if (bytes > maxMediaBytes) throw new Error('La imagen supera el límite de 8 MB.')
      parts.push(value)
    }
    return new Blob(parts, { type })
  } catch (error) {
    if (controller.signal.aborted) throw new Error('La descarga tardó más de 15 segundos.')
    if (error instanceof TypeError)
      throw new Error(
        'No se pudo descargar la imagen. Revisa la conexión o los permisos del sitio (CORS). Prueba con un archivo local.',
      )
    throw error
  } finally {
    clearTimeout(timer)
    controller.abort()
  }
}

export async function decodeImage(blob) {
  if (!blob) return
  if (typeof blob === 'string') blob = await fetchImage(blob)
  if (blob.size > maxMediaBytes) throw new Error('La imagen supera el límite de 8 MB.')
  const reader = new FileReader()
  const src = await new Promise((resolve, reject) => {
    reader.onload = () => resolve(reader.result)
    reader.onerror = () => reject(new Error('No se pudo leer la imagen.'))
    reader.readAsDataURL(blob)
  })
  const { width, height } = validateMedia(src)
  const image = new Image()
  image.src = src
  try {
    await image.decode()
  } catch {
    throw new Error('No se pudo decodificar la imagen. Comprueba el archivo original.')
  }
  const scale = Math.min(1, 360 / Math.max(width, height))
  return { name: blob.name || 'Imagen pegada', src, w: width * scale, h: height * scale }
}

export function bindDrop(editor, api) {
  const busy = () => editor.editing || editor.drag || document.querySelector('dialog[open]')
  const onCanvas = (event) => editor.root.contains(event.target) && !busy()
  document.addEventListener('dragover', (event) => {
    if (!event.dataTransfer) return
    event.preventDefault()
    event.dataTransfer.dropEffect =
      onCanvas(event) && Array.from(event.dataTransfer.types).includes('Files') ? 'copy' : 'none'
  })
  document.addEventListener('drop', async (event) => {
    // Cancel navigation even for URLs, unsupported files and drops outside the board.
    event.preventDefault()
    if (!onCanvas(event)) return
    const files = event.dataTransfer?.files
    if (!files?.length) return
    if (files.length !== 1) return api.toast('Arrastra una imagen a la vez')
    const location = world([event.clientX, event.clientY], editor.v)
    const doc = editor.log
    try {
      const entry = await decodeImage(files[0])
      if (doc !== editor.log || busy()) return
      api.insertImage(entry.src, entry.w, entry.h, location)
      editor.root.focus({ preventScroll: true })
    } catch (error) {
      api.toast(error.message || 'No se pudo insertar la imagen.')
    }
  })
}

async function importBlob(blob, api, panel) {
  const entry = await decodeImage(blob)
  if (!entry || !panel.open) return
  if (entry.src.startsWith('data:image/gif;')) place(api, entry)
  else api.insertImage(entry.src, entry.w, entry.h)
  panel.close()
}

function imports(panel, api, gallery) {
  const row = el('div', 'wx-import')
  if (!gallery) panel.classList.add('wx-image-dialog')
  const input = el('input')
  input.type = 'file'
  input.accept = gallery ? 'image/gif' : 'image/png,image/jpeg,image/webp,image/gif'
  input.hidden = true
  const error = el('p', 'wx-error')
  error.setAttribute('role', 'alert')
  function report(cause) {
    error.textContent = cause.message || 'No se pudo insertar la imagen.'
  }
  async function insert(source) {
    if (panel.ariaBusy === 'true') return
    panel.ariaBusy = 'true'
    error.textContent = ''
    try {
      await importBlob(source, api, panel)
    } catch (cause) {
      report(cause)
    } finally {
      panel.ariaBusy = 'false'
    }
  }
  input.onchange = () => insert(input.files[0])
  row.append(
    input,
    button(gallery ? 'Elegir GIF' : 'Elegir archivo', () => input.click(), Upload),
  )
  if (!gallery) {
    row.append(
      button(
        'Pegar imagen',
        async () => {
          try {
            const { image } = await readClipboard()
            if (image) return insert(image)
            report(new Error('Copia una imagen o su URL directa.'))
          } catch {
            report(new Error('Prueba con ⌘V o Ctrl+V, o elige un archivo.'))
          }
        },
        Clipboard,
      ),
    )
    const submit = button('Insertar desde URL', null, ArrowRight, true)
    const { field: urlRow, input: url } = iconField('url', 'URL directa de imagen o GIF', Link2, submit)
    url.required = true
    url.title = 'Para conservar la animación, copia la dirección del GIF original. Máximo 8 MB y 120 cuadros.'
    urlRow.onsubmit = (event) => {
      event.preventDefault()
      insert(url.value.trim())
    }
    row.append(urlRow)
    panel.onpaste = (event) => {
      if (event.target === url) return
      const item = pastedImage(event.clipboardData, pastedFiles(event.clipboardData))
      if (!item) return
      event.preventDefault()
      event.stopPropagation()
      insert(item)
    }
  }
  panel.append(row, error)
}

const emojiChoices =
  '😀 😃 😁 😂 🥹 😊 😍 😎 🤩 🤓 🤔 🧐 🤯 😅 😴 😬 😢 😡 👍 👎 👏 🙌 💪 🤝 👉 👀 ❤️ 💚 💙 💜 🔥 ✨ 🎉 🚀 💡 🎯 📌 📝 📣 ⏰ 🐛 🧩 🛠️ 💻 🌍 ☀️ 🌈 🌱 ✅ ❌ ⚠️ ❓ 💯 🏆 👩‍💻 🧑🏽‍🚀 🥳 🤖 🐱 🐶'
    .split(' ')
    .map((glyph) => ({ name: 'Emoji ' + glyph, glyph }))
function gallery(api) {
  const panel = dialog('Elementos', Sticker)
  const tabs = el('div', 'wx-tabs')
  const pages = el('div', 'wx-pages')
  let active
  function show(index, refresh = false) {
    if (index === active && !refresh) return
    const direction = Math.sign(index - (active ?? index))
    active = index
    Array.from(tabs.children).forEach((tab, i) => tab.setAttribute('aria-pressed', String(i === index)))
    const entries = index === 0 ? [...samples(), ...savedElements()] : index === 1 ? emojiChoices : recent
    const previous = pages.firstElementChild
    const grid = el('div', 'wx-grid')
    pages.prepend(grid)
    if (previous && direction && !matchMedia('(prefers-reduced-motion: reduce)').matches) {
      previous.inert = true
      // Only the incoming page exposes selectable tiles while recents load.
      for (const tile of previous.children) tile.classList.remove('wx-tile')
      const offset = direction * 10 + 'px'
      const out = previous.animate(
        [
          { opacity: getComputedStyle(previous).opacity, translate: getComputedStyle(previous).translate },
          { opacity: 0, translate: direction * -10 + 'px' },
        ],
        { duration: 125, easing: 'ease-out', fill: 'forwards' },
      )
      out.onfinish = out.oncancel = () => previous.remove()
      grid.animate(
        [
          { opacity: 0, translate: offset },
          { opacity: 1, translate: '0px' },
        ],
        { duration: 185, easing: 'ease-out' },
      )
    } else previous?.remove()
    grid.classList.toggle('icons', index !== 2)
    for (const entry of entries) {
      const tile = button(entry.name, () => {
        try {
          place(api, entry)
          panel.close()
        } catch {
          api.toast('No se pudo insertar el elemento.')
        }
      })
      tile.classList.add('wx-tile')
      if (index === 0 && entry.src) {
        tile.title = entry.name
        tile.setAttribute('aria-label', entry.name)
        tile.replaceChildren()
      }
      if (entry.glyph) {
        tile.title = entry.name
        tile.setAttribute('aria-label', entry.name)
        tile.classList.add('wx-emoji')
        tile.textContent = entry.glyph
      } else if (entry.src) {
        const img = el('img')
        img.alt = ''
        showMedia(img, entry.src).catch(() => {
          img.alt = 'Vista previa no disponible'
        })
        tile.prepend(img)
      } else tile.prepend(createElement(Layers))
      grid.append(tile)
    }
    if (!entries.length) grid.append(el('p', 'wx-empty', 'Aquí aparecerán los elementos que insertes.'))
  }
  const labels = ['Pegatinas', 'Emojis', 'Recientes']
  labels.forEach((name, i) =>
    tabs.append(
      segment(
        button(name, () => show(i), [Sticker, Smile, History][i]),
        'gallery',
      ),
    ),
  )
  panel.append(tabs, pages)
  imports(panel, api, true)
  show(0)
  ready.then(() => {
    if (panel.open && active === 2) show(2, true)
  })
}

function create(api) {
  const objects = api.selection()
  if (!objects?.length) return api.toast('Selecciona uno o más objetos para crear un elemento.')
  const panel = dialog('Crear elemento', Layers)
  const form = el('form', 'wx-form')
  const label = el('label', '', 'Nombre del elemento')
  const input = el('input')
  input.maxLength = 64
  input.required = true
  input.value = 'Elemento ' + (recent.length + 1)
  label.append(input)
  const save = button('Añadir a Recientes', null, Plus)
  save.type = 'submit'
  form.append(label, save)
  form.onsubmit = (event) => {
    event.preventDefault()
    const name = input.value.trim()
    if (!name) return input.focus()
    remember({ name, objects: structuredClone(objects) }, api)
    panel.close()
    api.toast('Elemento añadido a Recientes')
  }
  panel.append(form)
  input.focus()
  input.select()
}

function positionRuler(r) {
  Object.assign(r.node.style, {
    width: r.width + 'px',
    left: r.x - r.width / 2 + 'px',
    top: r.y + 'px',
    transform: 'rotate(' + r.angle + 'deg)',
  })
  r.reset.textContent = Math.round(r.angle) + '°'
  r.reset.style.transform = Math.abs(r.angle) > 90 ? 'rotate(180deg)' : ''
}
function rulerPoint(r, along, across = 0) {
  const a = (r.angle * Math.PI) / 180
  return [r.x + along * Math.cos(a) - across * Math.sin(a), r.y + along * Math.sin(a) + across * Math.cos(a)]
}
// End rotation holds the opposite top corner. Center rotation holds the physical center.
function turn(r, start, side, angle) {
  const local = [(-side * start.width) / 2, side ? 0 : r.node.offsetHeight / 2]
  const fixed = rulerPoint(start, ...local)
  r.angle = signedDegrees(angle)
  const moved = rulerPoint(r, ...local)
  r.x += fixed[0] - moved[0]
  r.y += fixed[1] - moved[1]
  positionRuler(r)
}
function lengthen(r, start, side, step) {
  r.width = Math.max(240, Math.min(Math.hypot(innerWidth, innerHeight), start.width + step))
  ;[r.x, r.y] = rulerPoint(start, (side * (r.width - start.width)) / 2)
  positionRuler(r)
}
export function snapRuler(point) {
  if (!ruler) return null
  const angle = (ruler.angle * Math.PI) / 180
  const dx = point[0] - ruler.x,
    dy = point[1] - ruler.y
  const along = dx * Math.cos(angle) + dy * Math.sin(angle)
  const across = -dx * Math.sin(angle) + dy * Math.cos(angle)
  const height = ruler.node.offsetHeight
  const edge = across > height / 2 ? height : 0
  if (Math.abs(across - edge) > 14 || Math.abs(along) > ruler.width / 2) return null
  // Lock to the chosen edge until release, even when the pointer drifts away.
  const x = ruler.x,
    y = ruler.y,
    c = Math.cos(angle),
    s = Math.sin(angle)
  return ([px, py]) => {
    const offset = (px - x) * c + (py - y) * s
    return [x + offset * c - edge * s, y + offset * s + edge * c]
  }
}

function toggleRuler(api) {
  if (ruler) {
    cancelAnimationFrame(ruler.frame)
    ruler.node.onlostpointercapture()
    ruler.node.remove()
    ruler = null
    return
  }
  const node = el('div', 'wx-ruler')
  node.setAttribute('role', 'group')
  node.setAttribute('aria-label', 'Regla')
  const canvas = el('canvas')
  const grip = button('Mover regla (flechas)', () => {}, Move, true)
  const controls = el('div', 'wx-ruler-controls')
  const reset = button('Restablecer a 0°', () => {
    turn(r, r, 0, 0)
    saveRuler()
  })
  reset.title = 'Restablecer a 0°'
  reset.setAttribute('aria-label', reset.title)
  controls.append(
    grip,
    reset,
    button('Ocultar regla', () => toggleRuler(api), X, true),
  )
  node.append(canvas, controls)
  document.body.append(node)
  const r = (ruler = {
    node,
    reset,
    x: innerWidth / 2,
    y: innerHeight * 0.6,
    width: Math.min(410, innerWidth - 32),
    angle: 0,
  })
  const saved = readPreferences().ruler
  if (Number.isFinite(saved?.width)) r.width = Math.max(240, Math.min(innerWidth - 24, saved.width))
  if (Number.isFinite(saved?.angle)) r.angle = signedDegrees(saved.angle)
  function saveRuler() {
    try {
      savePreferences({ ruler: { width: r.width, angle: r.angle } })
    } catch {
      api.toast('No se pudo guardar el ajuste de regla')
    }
  }
  const move = (x, y) => {
    r.x = Math.min(innerWidth - 40, Math.max(40, x))
    r.y = Math.min(innerHeight - 60, Math.max(60, y))
    positionRuler(r)
  }
  function handle(kind, side, title, icon) {
    const b = button(title, () => {}, icon, true)
    b.classList.add('wx-' + kind)
    b.dataset.side = side
    b.dataset.kind = kind
    b.onkeydown = (ev) => {
      const delta = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 }[ev.key]
      if (!delta) return
      ev.preventDefault()
      if (kind === 'turn') turn(r, r, side, r.angle + delta * (ev.shiftKey ? 15 : 1))
      else lengthen(r, { ...r }, side, side * delta * (ev.shiftKey ? 10 : 1))
      saveRuler()
    }
    node.append(b)
  }
  for (const side of [-1, 1]) {
    handle('length', side, side < 0 ? 'Ajustar longitud izquierda' : 'Ajustar longitud derecha', MoveHorizontal)
    handle(
      'turn',
      side,
      side < 0 ? 'Girar con esquina derecha fija' : 'Girar con esquina izquierda fija',
      RotateCw,
    )
  }
  handle('turn', 0, 'Girar desde el centro', RotateCw)
  let drag
  node.onpointerdown = (ev) => {
    if (ev.button !== 0 || drag) return
    const target = ev.target.closest('button')
    if (target && target !== grip && !target.dataset.kind) return
    const side = Number(target?.dataset.side || 0)
    const fixed = rulerPoint(r, (-side * r.width) / 2, side ? 0 : node.offsetHeight / 2)
    drag = {
      kind: target?.dataset.kind,
      side,
      start: { ...r },
      x: ev.clientX,
      y: ev.clientY,
      bearing: (x, y) => Math.atan2(y - fixed[1], x - fixed[0]),
    }
    node.setPointerCapture(ev.pointerId)
    node.dataset.drag = drag.kind || 'move'
  }
  node.onpointermove = (ev) => {
    if (!drag) return
    const { start, side, x, y, bearing, kind } = drag,
      dx = ev.clientX - x,
      dy = ev.clientY - y
    if (kind === 'turn') {
      const angle = start.angle + ((bearing(ev.clientX, ev.clientY) - bearing(x, y)) * 180) / Math.PI
      turn(r, start, side, ev.shiftKey ? Math.round(angle / 15) * 15 : angle)
      showDegrees(drag, r.angle, [ev.clientX, ev.clientY])
    } else if (kind === 'length') {
      const a = (start.angle * Math.PI) / 180
      lengthen(r, start, side, side * (dx * Math.cos(a) + dy * Math.sin(a)))
    } else move(start.x + dx, start.y + dy)
  }
  node.onlostpointercapture = () => {
    if (drag?.kind) saveRuler()
    drag?.badge?.remove()
    drag = null
    delete node.dataset.drag
  }
  grip.onkeydown = (ev) => {
    const offset = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[ev.key]
    if (!offset) return
    ev.preventDefault()
    const step = ev.shiftKey ? 10 : 1
    move(r.x + offset[0] * step, r.y + offset[1] * step)
  }
  node.onkeydown = (ev) => ev.stopPropagation()
  let last
  function draw() {
    const zoom = api.zoom(),
      ratio = devicePixelRatio
    const key = [zoom, r.width, innerWidth, innerHeight, ratio].join('/')
    if (key !== last) {
      last = key
      positionRuler(r)
      canvas.width = Math.ceil(r.width * ratio)
      canvas.height = Math.ceil(30 * ratio)
      const ctx = canvas.getContext('2d')
      ctx.scale(ratio, ratio)
      ctx.strokeStyle = ctx.fillStyle = '#53736d'
      ctx.font = '9px system-ui'
      const unit = 10 ** Math.floor(Math.log10(11 / zoom))
      const step = (unit * zoom < 5 ? 5 : unit * zoom < 9 ? 2 : 1) * unit
      for (let i = 0; 8 + i * step * zoom < r.width - 4; i++) {
        const x = 8 + i * step * zoom
        ctx.fillRect(x, 0, 1, i % 5 === 0 ? 11 : 5)
        if (i % 5 === 0) ctx.fillText(Number((i * step).toPrecision(5)), x, 22)
      }
    }
    r.frame = requestAnimationFrame(draw)
  }
  draw()
  api.toast('Arrastra para mover · ↔ Longitud · ↻ Giro · Mayús ajusta cada 15°')
  grip.focus()
}

export function extras(action, api) {
  switch (action) {
    case 'elements':
      return gallery(api)
    case 'image':
      return imports(dialog('Insertar imagen', ImageIcon), api, false)
    case 'create':
      return create(api)
    case 'ruler':
      return toggleRuler(api)
  }
}
