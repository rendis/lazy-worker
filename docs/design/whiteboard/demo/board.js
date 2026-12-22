import { selectionMotion, segment, barMotion, glideFit, panelMotion, hidePanel, showPanel } from './bar-motion.js'
import { opposite, textPaper } from './contrast.js'
import { emojis } from './emoji.js'
import { iconField } from './icon-field.js'
import { readPreferences, savePreferences, restoreControls } from './preferences.js'
import { handwriting, recognizeText } from './handwriting.js'
import { frameController } from './floating.js'
import {
  createElement,
  MousePointer2,
  MousePointerClick,
  History,
  Hand,
  PenTool,
  Pencil,
  Highlighter,
  ArrowUpRight,
  Shapes,
  Type,
  CaseSensitive,
  AlignLeft,
  Timer,
  StickyNote,
  Image as Picture,
  Sticker,
  Smile,
  WandSparkles,
  DraftingCompass,
  Eraser,
  Sun,
  Undo2,
  Redo2,
  Save,
  FolderOpen,
  FilePlus2,
  Download,
  Ellipsis,
  Share2,
  Search,
  Palette,
  Layers2,
  Group,
  Ungroup,
  Grid3X3,
  GripVertical,
  BoxSelect,
  Lasso,
  Spline,
  PencilLine,
  BrushCleaning,
  CornerDownRight,
  Blend,
  Slash as DiagonalLine,
  Pin,
  Minus,
  Plus,
  Scan,
  EyeOff,
  Eye,
  SlidersHorizontal,
  Copy,
  CopyPlus,
  Trash2,
  Lock,
  LockOpen,
  Camera,
  ClipboardPaste,
  Scissors,
  Ruler,
  Keyboard,
  Check,
  BringToFront,
  SendToBack,
  Maximize2,
  PaintBucket,
  Square,
  RectangleHorizontal,
  Circle,
  Diamond,
  Triangle,
  Star,
  Focus,
  Grid2X2,
  TextCursorInput,
  RefreshCcw,
  PanelTopClose,
  X,
  PaintRoller,
  FileImage,
  Move,
} from 'lucide'
import { obstacles, placeBar, position, addPanelGrip, resetPanel } from './placement.js'
import { Editor, uid } from './editor.js'
import { client, world, raster, svg } from './drawing.js'
import { bounds, transform, groupCommand } from './selection.js'
import { recognize } from './brush.js'
import { edit, formatBar, fitText } from './writing.js'
import { files, importBoard } from './files.js'
import { bindDrop, extras, snapRuler, decodeImage, pastedFiles, pastedImage, readClipboard } from './extras.js'
import { bindInput } from './input.js'
import { renderContextMenu } from './context-menu.js'
import { example } from './example.js'
const $ = (s) => document.querySelector(s)
const surface = $('#surface'),
  tools = $('#tools'),
  menu = $('#options'),
  context = $('#context')
const e = new Editor(surface, { changed, write, insertionCenter })
const laserPointer = [
  ['path', { d: 'M3 17 11 9l4 4-8 8a1.5 1.5 0 0 1-2 0l-2-2a1.5 1.5 0 0 1 0-2ZM9 11l4 4' }],
  ['path', { d: 'M13 11l6-6', stroke: '#ff4958', 'stroke-width': 2.2 }],
  ['circle', { cx: 20, cy: 4, r: 2.6, fill: '#ff4958', stroke: 'none' }],
  ['path', { d: 'M13 3h2M21 9v2', stroke: '#ff4958' }],
]
const names = {
  select: ['Seleccionar · Lazo', MousePointer2, 'V'],
  pan: ['Desplazar', Hand, 'M'],
  pen: ['Pluma', PenTool, 'P'],
  pencil: ['Lápiz', Pencil, 'D'],
  highlight: ['Resaltador', Highlighter, 'H'],
  tape: ['Cinta', PaintRoller, 'K'],
  shape: ['Figuras', Shapes, 'G'],
  arrow: ['Flecha', ArrowUpRight, 'A'],
  text: ['Texto', Type, 'T'],
  note: ['Nota', StickyNote, 'N'],
  image: ['Imagen', Picture],
  emoji: ['Emoji', Smile],
  elements: ['Elementos', Sticker],
  eraser: ['Borrador', Eraser, 'E'],
  laser: ['Láser', laserPointer, 'L'],
  focus: ['Foco', Sun, 'F'],
  ruler: ['Regla', Ruler, 'R'],
  float: ['Pizarra flotante', Maximize2, '⇧ ↵'],
  save: ['Guardar', Save, '⌘ S'],
  open: ['Abrir', FolderOpen, '⌘ O'],
  new: ['Nueva pizarra', FilePlus2],
  export: ['Exportar PNG', Download, '⌘ E'],
  undo: ['Deshacer', Undo2, '⌘ Z'],
  redo: ['Rehacer', Redo2, '⌘ ⇧ Z'],
  paper: ['Fondo', Grid2X2],
  more: ['Más herramientas', Ellipsis],
  style: ['Estilo', SlidersHorizontal, 'C'],
  hide: ['Ocultar contenido', EyeOff, 'I'],
  bar: ['Mostrar u ocultar barra', PanelTopClose, '⇧ B'],
  keys: ['Acciones y atajos', Keyboard, '?'],
  clear: ['Vaciar pizarra', Trash2],
  fit: ['Ajustar al contenido', Scan, '0'],
  origin: ['Volver al origen', Focus],
  example: ['Abrir ejemplo editable', FileImage],
  copy: ['Copiar', Copy, '⌘ C'],
  paste: ['Pegar', ClipboardPaste, '⌘ V'],
  cut: ['Cortar', Scissors, '⌘ X'],
  group: ['Agrupar', Group, '⌘ G'],
  ungroup: ['Desagrupar', Ungroup, '⇧ ⌘ G'],
  duplicate: ['Duplicar', CopyPlus, '⌘ D'],
  delete: ['Eliminar', Trash2, '⌫'],
  lock: ['Bloquear', Lock],
  front: ['Traer al frente', BringToFront],
  backward: ['Retroceder un nivel', Layers2],
  back: ['Enviar al fondo', SendToBack],
  create: ['Crear elemento', Sticker],
  capture: ['Capturar selección', Camera],
  convert: ['Convertir', RefreshCcw],
  transcribe: ['Convertir en texto', Type],
  label: ['Editar texto', TextCursorInput],
  position: ['Posición, tamaño y giro', Move],
  apply: ['Pegar estilo', PaintBucket],
  actions: ['Operaciones del objeto', Ellipsis],
  finish: ['Terminar', X, '⌘ W'],
}
const basic = [
  'select',
  'pan',
  'pen',
  'pencil',
  'highlight',
  'tape',
  'arrow',
  'shape',
  'text',
  'note',
  'eraser',
  'laser',
  'focus',
  'elements',
  'image',
]
const available = [...basic, 'ruler', 'hide', 'paper', 'undo', 'redo']
const palette = ['#222523', '#d52e36', '#ffdf35', '#11816c', '#1674ce', '#ffffff']
const paperColors = ['#ffffff', '#f9f8ed', '#3b3b3b']
const shapes = {
  rect: 'Rectángulo',
  round: 'Redondeado',
  ellipse: 'Elipse',
  diamond: 'Rombo',
  triangle: 'Triángulo',
  star: 'Estrella',
}
const tips = { none: 'Ninguna', open: 'Abierta', filled: 'Rellena', dot: 'Punto' }
const actionSet = [
  'copy',
  'cut',
  'duplicate',
  'group',
  'ungroup',
  'paste',
  'delete',
  'front',
  'back',
  'backward',
  'position',
  'lock',
  'capture',
  'create',
  'apply',
  'convert',
  'transcribe',
  'label',
]
const config = readPreferences()
restoreControls(e, config)
if (e.defaultPaper) e.reset({ paper: e.defaultPaper })
const shortcutTools = Object.keys(names).filter((k) => /^[A-Z]$/.test(names[k][2] || ''))
function shortcut(key) {
  return shortcutTools.find((k) => names[k][2] === key.toUpperCase())
}
let recent = Array.isArray(config.recent) ? config.recent.filter((c) => /^#[\da-f]{6}$/i.test(c)) : []
let clip = [],
  clipLabel,
  popup = '',
  anchorButton,
  menuPoint,
  barHidden = false,
  toastTimer
function trackColor(c) {
  recent = [c, ...recent.filter((value) => value !== c)].slice(0, 6)
}
function persist(extra = {}) {
  try {
    savePreferences({ recent, pins, styles: e.styles, prefs: e.prefs, lastInk, ...extra })
  } catch {
    toast('No se pudieron guardar las preferencias')
  }
}
function el(tag, body, cls) {
  const node = document.createElement(tag)
  if (cls) node.className = cls
  if (body != null) node.append(body)
  return node
}
function toast(text) {
  const f = $('#feedback')
  f.textContent = text
  f.hidden = false
  clearTimeout(toastTimer)
  toastTimer = setTimeout(() => (f.hidden = true), text.length > 65 ? 5500 : 2400)
}
function dismissHint() {
  document.querySelector('.control-hint')?.remove()
}
function hint(b) {
  const text = b.title
  b.removeAttribute('title')
  b.onpointerenter = (event) => {
    if (event.buttons || event.pointerType === 'touch') return
    dismissHint()
    const tip = el('div', text, 'control-hint')
    document.body.append(tip)
    const r = b.getBoundingClientRect()
    const row = b.parentElement.getBoundingClientRect()
    place(
      tip,
      r.left + (r.width - tip.offsetWidth) / 2,
      row.top > tip.offsetHeight + 14 ? row.top - tip.offsetHeight - 6 : row.bottom + 6,
    )
  }
  b.onpointerleave = b.onpointerdown = b.onblur = dismissHint
}
function button(label, icon, fn, show = false, key) {
  const b = el('button')
  b.type = 'button'
  b.title = label + (key ? ' · ' + key : '')
  b.setAttribute('aria-label', label)
  if (icon) b.append(createElement(icon))
  if (!icon || show) b.append(label)
  if (key && show) b.append(el('kbd', key))
  b.onclick = () => fn(b)
  return b
}
function btn(k, show = false) {
  let [title, icon, key] = names[k]
  if (k === 'lock' && e.selected.some((o) => o.locked)) {
    title = 'Desbloquear'
    icon = LockOpen
  }
  if (k === 'float' && e.frame) title = 'Ampliar pizarra'
  if (k === 'hide' && e.hidden) {
    title = 'Mostrar contenido'
    icon = Eye
  }
  const b = button(title, icon, (b) => run(k, b), show, key)
  b.dataset.command = k
  if (show) b.classList.add('item')
  if (e.tool === k) {
    b.classList.add('active')
    b.setAttribute('aria-pressed', 'true')
  }
  b.disabled =
    (k === 'undo' && !e.log.undoable) || (k === 'redo' && !e.log.redoable) || (k === 'apply' && !clip.length)
  return b
}
const divider = () => el('i', null, 'divider')
function dialog(title, icon) {
  const d = el('dialog', el('h2', title), 'question')
  d.querySelector('h2').prepend(createElement(icon))
  d.setAttribute('aria-label', title)
  d.addEventListener('close', () => d.remove())
  document.body.append(d)
  return d
}
function ask(title, value, accept, confirm = 'Listo') {
  const d = dialog(title, value === null ? Trash2 : Pencil),
    f = el('footer')
  if (value === null) d.id = 'clear-board'
  const input = value === null ? null : el('input')
  if (input) {
    input.value = value
    input.setAttribute('aria-label', title)
    d.append(input)
  }
  const yes = button(confirm, null, () => {
    d.close()
    accept(input?.value)
  })
  yes.prepend(createElement(value === null ? Trash2 : Check))
  yes.className = 'active'
  f.append(
    button('Cancelar', X, () => d.close(), true),
    yes,
  )
  d.append(f)
  d.showModal()
  if (input) {
    input.select()
    input.onkeydown = (ev) => {
      if (ev.key === 'Enter') yes.click()
    }
  }
}
function revealOptions(node) {
  for (const motion of node.getAnimations()) if (motion.id === 'options-in') motion.cancel()
  if (!matchMedia('(prefers-reduced-motion: reduce)').matches)
    node.animate(
      node === context
        ? [{ opacity: 0 }, { opacity: 1 }]
        : [
            { opacity: 0.32, translate: '0 3px' },
            { opacity: 1, translate: '0 0' },
          ],
      { id: 'options-in', duration: node === context ? 180 : 140, easing: 'ease-out' },
    )
}
function close() {
  dismissHint()
  hidePanel(menu)
  document.querySelector('.sample-picker.active')?.classList.remove('active')
  popup = ''
  menuPoint = null
}
function clamp(v, lo, hi) {
  return Math.max(lo, Math.min(hi, v))
}
function place(node, cx, cy) {
  node.style.left = clamp(cx, 7, innerWidth - node.offsetWidth - 7) + 'px'
  node.style.top = clamp(cy, 7, innerHeight - node.offsetHeight - 7) + 'px'
}
function show(k, b, render) {
  const resize = panelMotion(menu)
  const entering = menu.hidden || popup !== k
  if (k === 'style' && !quick.contains(b)) {
    const active = e.selected.length
      ? context.querySelector('[data-command=style]')
      : quick.querySelector('[data-command=style]') ||
        quick.querySelector('.active') ||
        tools.querySelector('.active')
    if (active?.getClientRects().length) b = active
  }
  const rect =
    b?.isConnected && b.getClientRects().length
      ? b.getBoundingClientRect()
      : anchorButton || tools.getBoundingClientRect()
  anchorButton = rect
  menu.replaceChildren()
  showPanel(menu)
  popup = k
  document.querySelector('.sample-picker.active')?.classList.remove('active')
  if (b?.dataset.picker === k) b.classList.add('active')
  menu.dataset.panel = k
  render()
  if (e.ids.length && (context.contains(b) || ['actions', 'position', 'style', 'color'].includes(k)))
    addPanelGrip(menu)
  if (entering) revealOptions(menu)
  // Leave the selection grip clear even when its button sits on a lower row.
  const strip = context.contains(b)
    ? context.getBoundingClientRect()
    : quick.contains(b)
      ? quick.getBoundingClientRect()
      : rect
  const above = strip.top - 16,
    below = innerHeight - strip.bottom - 16
  menu.style.maxHeight = ''
  if (
    [
      'stroke',
      'tips',
      'swatches',
      'ink',
      'text-fill',
      'text-border',
      'measure',
      'fill',
      'diameter',
      'radius',
      'opacity',
      'shape',
      'recolor',
    ].includes(k)
  ) {
    place(
      menu,
      rect.left + (rect.width - menu.offsetWidth) / 2,
      above >= menu.offsetHeight ? strip.top - menu.offsetHeight - 7 : strip.bottom + 7,
    )
  } else if (Math.max(above, below) < 200) {
    const x =
      rect.right + menu.offsetWidth + 16 <= innerWidth ? rect.right + 10 : rect.left - menu.offsetWidth - 10
    place(menu, x, rect.top + (rect.height - menu.offsetHeight) / 2)
  } else {
    menu.style.maxHeight = Math.max(above, below) + 'px'
    place(
      menu,
      rect.left + (rect.width - menu.offsetWidth) / 2,
      above >= below ? strip.top - menu.offsetHeight - 9 : strip.bottom + 9,
    )
  }
  resize?.()
}
function changed() {
  const title = button(e.name, null, () =>
    ask('Nombre de la pizarra', e.name, (value) => {
      if (value.trim()) {
        e.name = value.trim().slice(0, 120)
        e.commit(e.objects)
      }
    }),
  )
  title.className = 'name'
  title.textContent = e.name + (e.log.dirty ? ' •' : '')
  $('#document').replaceChildren(btn('open'), title, btn('save'), btn('export'))
  $('#history').replaceChildren(btn('undo'), btn('redo'), divider(), btn('paper'), btn('keys'))
  $('#zoom').replaceChildren(
    button('Alejar', Minus, () => e.zoom(e.v.zoom / 1.2)),
    button(+(e.v.zoom * 100).toPrecision(4) + '%', null, () => e.zoom(1)),
    button('Acercar', Plus, () => e.zoom(e.v.zoom * 1.2)),
    divider(),
    btn('fit'),
    btn('origin'),
  )
  toolbar()
  selectionBar()
}
const writingTools = ['pen', 'pencil', 'highlight', 'tape']
const laserPalette = ['#ff313c', '#0dbe80', '#1674ce', '#ffdf35']
const pinLimit = 4

function presetsFor(type) {
  if (type === 'laser') return laserPalette
  if (type === 'note') return noteColors
  if (['pencil', 'highlight', 'tape'].includes(type)) return quickColors[type]
  return palette
}
const quickColors = {
  pen: ['#d52e36', '#242928', '#1674ce', '#11816c'],
  pencil: ['#41413e', '#889296', '#99664c', '#365797'],
  highlight: ['#fff100', '#89efbb', '#ffa5c6', '#88cdff'],
  tape: ['#fa5967', '#ffbb48', '#55b5bb', '#a88be9'],
  shape: ['#222523', '#d52e36', '#1674ce', '#11816c'],
  arrow: ['#222523', '#d52e36', '#1674ce', '#11816c'],
  laser: laserPalette,
  note: ['#ffea83', '#b3ebc2', '#ffc2df', '#a7d9ff'],
  text: ['#272923', '#d52e36', '#1674ce', '#11816c'],
}
const pins = Object.fromEntries(
  Object.entries(quickColors).map(([type, defaults]) => {
    const saved = config.pins?.[type]
    return [
      type,
      Array.isArray(saved) && saved.length <= pinLimit && saved.every((c) => /^#[a-f0-9]{6}$/i.test(c))
        ? saved.map((c) => c.toLowerCase())
        : defaults,
    ]
  }),
)
const quick = $('#quick')
let collapsedTool = null
const shapeIcons = [Square, RectangleHorizontal, Circle, Diamond, Triangle, Star]
// Keep the hot spot on the small cross. The tool badge sits clear of the click.
function creationCursor(icon) {
  const badge = createElement(icon).innerHTML
  const mark = (width) =>
    '<path d="M2 7h10M7 2v10"/><g transform="translate(10 10) scale(.75)" stroke-width="' +
    width +
    '">' +
    badge +
    '</g>'
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="30" height="30" fill="none" stroke-linecap="round" stroke-linejoin="round"><g stroke="white" stroke-width="4">${mark(5)}</g><g stroke="#172827" stroke-width="1.6">${mark(2.4)}</g></svg>`
  return 'url("data:image/svg+xml,' + encodeURIComponent(svg) + '") 7 7, crosshair'
}
const creationCursors = {
  arrow: creationCursor(ArrowUpRight),
  text: creationCursor(Type),
  note: creationCursor(StickyNote),
  ...Object.fromEntries(Object.keys(shapes).map((key, i) => [key, creationCursor(shapeIcons[i])])),
}

let lastInk = writingTools.includes(config.lastInk) ? config.lastInk : 'pen'
function alignQuick() {
  if (quick.hidden) return
  const r = tools.getBoundingClientRect()
  const active = tools.querySelector('.active')?.getBoundingClientRect() || r
  place(
    quick,
    active.left + (active.width - quick.offsetWidth) / 2,
    r.top > quick.offsetHeight + 76 || r.bottom + quick.offsetHeight + 14 > innerHeight
      ? r.top - quick.offsetHeight - 7
      : r.bottom + 7,
  )
}
function chosenColors(o, patch) {
  const paper = e.log.state.paper.color
  if (patch.color) patch.colorPaper = paper
  if (patch.textColor) patch.textPaper = textPaper({ ...o, ...patch }, paper)
  return patch
}
const paths = [
  ['straight', 'Recta', DiagonalLine],
  ['curve', 'Curva', Spline],
  ['elbow', 'Ortogonal', CornerDownRight],
  ['free', 'Libre', PenTool],
]
function tipIcon(start, end) {
  const icon = [['path', { d: 'M2 12H22' }]]
  for (const [kind, transform] of [
    [start, 'translate(24 0) scale(-1 1)'],
    [end, ''],
  ]) {
    if (kind === 'open') icon.push(['path', { d: 'M16 6l6 6-6 6', transform }])
    if (kind === 'filled') icon.push(['path', { d: 'M15 7l7 5-7 5Z', fill: 'currentColor', transform }])
    if (kind === 'dot') icon.push(['circle', { cx: 19, cy: 12, r: 3, fill: 'currentColor', transform }])
  }
  return icon
}
const strokes = { solid: 'Continuo', dash: 'Discontinuo', dot: 'Punteado' }
const strokeIcon = (dash) => [
  ['path', { d: 'M2 12H22', 'stroke-dasharray': { solid: 'none', dash: '5 3', dot: '0.1 4.9' }[dash] }],
]

function lineControls(bar, style, apply) {
  const s = style
  function option(label, icon, key, value, keepOpen = false) {
    const b = button(label, icon, () => {
      if (!keepOpen) close()
      if (s[key] === value) return
      s[key] = value
      apply({ [key]: value })
      if (keepOpen)
        for (const item of b.parentElement.querySelectorAll('button'))
          item.setAttribute('aria-pressed', String(item === b))
    })
    b.setAttribute('aria-pressed', String(s[key] === value))
    return segment(b, key)
  }
  for (const [path, label, icon] of paths) {
    const b = option(label, icon, 'path', path)
    if (path === 'free') b.title = 'Libre · Sigue el ratón al dibujar'
    bar.append(b)
  }
  bar.append(divider())
  const ends = picker(bar, 'Puntas', tipIcon(s.headStart, s.headEnd), 'tips', () => {
    for (const [key, label] of [
      ['headStart', 'Inicio'],
      ['headEnd', 'Final'],
    ]) {
      const row = el('div', null, 'tip-row')
      row.append(el('span', label))
      for (const [tip, name] of Object.entries(tips)) {
        const icon = key === 'headStart' ? tipIcon(tip, 'none') : tipIcon('none', tip)
        row.append(option(label + ' · ' + name, icon, key, tip, true))
      }
      menu.append(row)
    }
  })
  ends.title += ' · Inicio: ' + tips[s.headStart] + ' · Final: ' + tips[s.headEnd]
}

const sizePresets = {
  pen: [1, 2.4, 5],
  pencil: [1, 2, 4],
  highlight: [9, 17, 30],
  tape: [14, 26, 38],
  shape: [1, 1.7, 4],
  arrow: [1, 1.7, 4],
  focus: [80, 130, 240],
}
function picker(bar, label, icon, panel, render) {
  const b = button(label, icon, () => {
    dismissHint()
    if (popup === panel) close()
    else show(panel, b, render)
  })
  b.className = 'sample-picker'
  b.dataset.picker = panel
  if (popup === panel) b.classList.add('active')
  b.title = label + ' · Ver opciones'
  bar.append(b)
  return b
}
const thicknessIcon = [
  ['path', { d: 'M3 5H21', 'stroke-width': 1 }],
  ['path', { d: 'M3 11H21', 'stroke-width': 2.5 }],
  ['path', { d: 'M3 18H21', 'stroke-width': 4.5 }],
]
const radiusIcon = [
  ['path', { d: 'M3 5h7a9 9 0 0 1 9 9v7' }],
  ['path', { d: 'M13 5h6v6', 'stroke-dasharray': '1 3' }],
]
function widthSample(w) {
  return svg(
    'svg',
    { viewBox: '0 0 22 18' },
    svg('path', {
      d: 'M3 9H19',
      stroke: 'currentColor',
      'stroke-linecap': 'round',
      'stroke-width': Math.min(12, w),
    }),
  )
}
function sizeControl(bar, type, s, apply) {
  const mm = ['arrow', 'shape'].includes(type)
  const key = type === 'focus' ? 'radius' : 'width'
  const label = mm ? 'Ancho' : type === 'focus' ? 'Radio' : 'Grosor'
  const value = s[key] ?? 20
  const display = mm ? +((value * 25.4) / 96).toFixed(2) : value
  const [min, max, step] = mm ? [0.05, 10, 0.01] : type === 'focus' ? [40, 400, 5] : [0.2, 80, 0.1]
  const sample = (n) =>
    widthSample(Math.min(12, type === 'focus' ? n / 20 : ['highlight', 'tape'].includes(type) ? n / 4 : n))
  const b = picker(bar, label, thicknessIcon, 'measure', () => {
    const widths = el('div', null, 'chips widths')
    const extra = key !== 'width' ? [] : ['highlight', 'tape'].includes(type) ? [5, 48] : [0.5, 9]
    for (const n of [...new Set([...sizePresets[type], ...extra])].sort((a, b) => a - b)) {
      const item = button(label + ' ' + n + ' px', null, () => {
        close()
        if (value !== n) apply({ [key]: n })
      })
      item.replaceChildren(sample(n))
      item.setAttribute('aria-pressed', String(n === value))
      widths.append(item)
    }
    menu.append(widths)
    number(label + (mm ? ' (mm)' : ' (px)'), display, min, max, step, (v) => {
      apply({ [key]: mm ? (v * 96) / 25.4 : v })
      for (const item of widths.children) item.setAttribute('aria-pressed', 'false')
    })
  })
  b.title = label + ' · ' + display + (mm ? ' mm' : ' px')
}
function colorControl(bar, type, s, apply) {
  const key = 'color'
  const label = { arrow: 'Color de flecha', shape: 'Contorno' }[type] || 'Color'
  const swatch = picker(bar, label, Palette, 'swatches', () => {
    const presets = type === 'pencil' ? palette : presetsFor(type)
    for (const c of new Set([...pins[type], ...presets])) {
      const b = button(c, null, () => {
        close()
        trackColor(c)
        if (s[key] !== c) apply(chosenColors(s, { [key]: c }))
        persist()
      })
      b.replaceChildren()
      b.className = 'swatch' + (s[key] === c ? ' chosen' : '')
      b.style.background = c
      menu.append(b)
    }
    menu.append(button('Elegir color', Plus, (b) => showColorPicker(b, type, s, key, apply)))
  })
  swatch.replaceChildren(el('i'))
  swatch.style.setProperty('--pigment', s[key] || '#272923')
  swatch.title = label + ' · ' + s[key]
}
function textColorControl(bar, type, s, key, apply) {
  const ink = key === 'textColor'
  const label = ink ? 'Color de texto' : 'Color de fondo'
  const value = s[key] || (ink ? '#272923' : 'none')
  const pinned = (ink && type === 'text') || (!ink && type === 'note')
  const b = picker(bar, label, Type, ink ? 'ink' : 'text-fill', () => {
    if (!ink && type === 'text') return fillColors({ ...s, type }, apply)
    const presets = pinned ? [...new Set([...pins[type], ...presetsFor(type)])].slice(0, 6) : palette
    const chips = colors(
      label,
      value,
      (c) => {
        const patch = chosenColors(s, { [key]: c })
        Object.assign(s, patch)
        apply(patch)
      },
      presets,
    )
    if (pinned)
      chips.append(
        button('Gestionar colores fijados', Pin, () => {
          const anchor = bar.querySelector('[data-picker="' + b.dataset.picker + '"]')
          showColorPicker(anchor || b, type, s, key, apply)
        }),
      )
  })
  b.classList.add(ink ? 'text-ink' : 'text-paper')
  b.style.setProperty('--pigment', value === 'none' ? 'var(--clear-paper)' : value)
  b.style.setProperty('--letter', ink ? 'currentColor' : value === 'none' ? '#182128' : opposite(value))
  b.title = label + ' · ' + (value === 'none' ? 'Sin relleno' : value)
  b.oncontextmenu = (event) => {
    event.preventDefault()
    if (pinned) showColorPicker(b, type, s, key, apply)
    else b.click()
  }
}

function fontSizeControl(bar, size, apply) {
  const display = (n) => String(n).replace('.', ',')
  const b = picker(bar, 'Tamaño de letra', Type, 'font-size', () => {
    const list = el('div', null, 'font-sizes')
    const sizes = [
      ...new Set([
        6,
        8,
        9,
        10,
        11,
        12,
        14,
        16,
        18,
        20,
        22,
        24,
        28,
        32,
        36,
        40,
        48,
        56,
        64,
        72,
        96,
        120,
        144,
        192,
        240,
        size,
      ]),
    ].sort((a, b) => a - b)
    function choose(n) {
      close()
      if (size !== n) apply({ size: n })
    }
    for (const n of sizes) {
      const item = button(display(n), null, () => choose(n))
      item.setAttribute('aria-pressed', String(n === size))
      list.append(item)
    }
    const custom = el('input')
    custom.type = 'text'
    custom.inputMode = 'decimal'
    custom.placeholder = 'Otro…'
    custom.title = 'Escribe un tamaño y pulsa Intro'
    custom.setAttribute('aria-label', 'Tamaño personalizado')
    custom.onkeydown = (event) => {
      if (event.key !== 'Enter') return
      event.preventDefault()
      const n = Number(custom.value.trim().replace(',', '.'))
      if (n >= 6 && n <= 240 && Number.isInteger(n * 2)) choose(n)
      else toast('Elige de 6 a 240 en pasos de 0,5')
    }
    menu.append(list, custom)
    const selected = list.querySelector('[aria-pressed=true]')
    list.scrollTop = selected.offsetTop - (list.clientHeight - selected.offsetHeight) / 2
  })
  b.replaceChildren(display(size))
  b.title = 'Tamaño de letra · ' + display(size)
}

function textBorderControl(bar, s, apply) {
  const width = s.borderWidth ?? 0
  const color = s.borderColor ?? '#222523'
  const dash = s.borderDash ?? 'solid'
  const b = picker(bar, 'Borde de texto', Square, 'text-border', () => {
    const choices = el('div', null, 'chips widths')
    for (const [key, label] of Object.entries(strokes)) {
      const choice = button(label, strokeIcon(key), () => {
        if (choice.getAttribute('aria-pressed') === 'true') return
        for (const item of choices.children) item.setAttribute('aria-pressed', String(item === choice))
        apply({ borderDash: key })
      })
      choice.setAttribute('aria-pressed', String(dash === key))
      choices.append(segment(choice, 'border-dash'))
    }
    menu.append(choices)
    number('Grosor (px)', width, 0, 4, 0.5, (borderWidth) => apply({ borderWidth }), true)
    colors('Color de borde', color, (borderColor) => apply({ borderColor }))
  })
  const icon = b.querySelector('svg')
  // Use the toolbar foreground for the outline, even for dark board colors.
  icon.style.strokeWidth = width && dash === 'dot' ? '3.5' : '2.5'
  if (!width) icon.append(svg('path', { d: 'M3 21L21 3' }))
  else icon.setAttribute('stroke-dasharray', { solid: 'none', dash: '5 4', dot: '0.1 5.6' }[dash])
  b.title = 'Borde de texto · ' + (width ? strokes[dash] + ' · ' + width + ' px · ' + color : 'Sin borde')
}

function textControls(bar, type, s, apply) {
  const start = bar.childElementCount
  if (!s.language) {
    textColorControl(bar, type, s, 'textColor', apply)
    textColorControl(bar, type, s, 'fill', apply)
  }
  fontSizeControl(bar, s.size ?? 20, apply)
  if (type === 'text') textBorderControl(bar, s, apply)
  const textPicker = (section, label, icon) => {
    picker(bar, label, icon, section, () => {
      const update = (patch) => {
        apply(patch)
        if ('font' in patch) close()
      }
      menu.append(formatBar({ ...s, type }, update, null, section))
    })
  }
  textPicker('font', 'Tipografía', CaseSensitive)
  if (!s.language) textPicker('paragraph', 'Párrafo', AlignLeft)
  for (const b of [...bar.children].slice(start)) hint(b)
}

function styleControls(bar, type, style, apply) {
  const s = { ...style }
  if (type === 'note' || type === 'text') return textControls(bar, type, s, apply)
  if (type === 'arrow') lineControls(bar, s, apply)
  if (pins[type]) colorControl(bar, type, s, apply)
  if (sizePresets[type]) sizeControl(bar, type, s, apply)
  if (['shape', 'arrow'].includes(type)) {
    const dash = picker(bar, 'Trazo', strokeIcon(s.dash), 'stroke', () => {
      for (const [key, label] of Object.entries(strokes)) {
        const b = button(label, strokeIcon(key), () => {
          close()
          if (s.dash !== key) apply({ dash: key })
        })
        b.setAttribute('aria-pressed', String(s.dash === key))
        menu.append(b)
      }
    })
    dash.title = 'Trazo · ' + strokes[s.dash]
    if (type === 'arrow' ? s.path === 'elbow' : s.shape === 'round') {
      const label = type === 'arrow' ? 'Redondeo de codos' : 'Radio'
      picker(bar, label, radiusIcon, 'radius', () =>
        number(label, s.radius, 0, 90, 1, (radius) => apply({ radius }), true),
      )
    }
  }
  if (type === 'highlight')
    picker(bar, 'Opacidad', Blend, 'opacity', () =>
      number('Opacidad (%)', Math.round(s.opacity * 100), 5, 95, 1, (n) => apply({ opacity: n / 100 }), true),
    )
  if (bar === context && ['highlight', 'tape'].includes(type)) {
    const straight = button('Trazo recto', DiagonalLine, () => {
      close()
      apply({ straight: !s.straight })
    })
    straight.setAttribute('aria-pressed', String(s.straight))
    bar.append(straight)
  }
  if (type === 'shape') {
    if (bar === context)
      picker(bar, 'Forma', shapeIcons[Object.keys(shapes).indexOf(s.shape)] || Shapes, 'shape', () => {
        for (const [i, [shape, name]] of Object.entries(shapes).entries()) {
          const b = button(name, shapeIcons[i], () => {
            close()
            apply({ shape })
          })
          b.setAttribute('aria-pressed', String(shape === s.shape))
          menu.append(b)
        }
      })
    picker(bar, 'Relleno', PaintBucket, 'fill', () => {
      fillColors(s, apply)
      number(
        'Opacidad (%)',
        Math.round(s.fillOpacity * 100),
        0,
        100,
        1,
        (v) => apply({ fillOpacity: v / 100 }),
        true,
      )
    })
  }
}

function showColorPicker(b, type, s, key, apply) {
  if (popup === 'color') return close()
  show('color', b, () => {
    const title = names[type][0]
    heading('Color · ' + title)
    const fixed = pins[type]
    const pin = button(
      'Fijar en ' + title,
      Pin,
      () => {
        if (fixed.length >= pinLimit || fixed.includes(s[key].toLowerCase())) return
        fixed.unshift(s[key].toLowerCase())
        persist()
        close()
        toolbar()
      },
      true,
    )
    function refreshPins() {
      pin.disabled = fixed.length >= pinLimit || fixed.includes(s[key].toLowerCase())
      group.replaceChildren(el('span', 'Fijados ' + fixed.length + '/' + pinLimit))
      for (const c of fixed) {
        const remove = button('Quitar ' + c, Minus, () => {
          fixed.splice(fixed.indexOf(c), 1)
          persist()
          toolbar()
          refreshPins()
        })
        remove.style.setProperty('--pigment', c)
        group.append(remove)
      }
      hint.hidden = fixed.length < pinLimit
    }
    const group = el('div', null, 'pin-row')
    const hint = el('small', 'Quita un color para fijar otro.')
    colors(
      'Color',
      s[key],
      (color) => {
        const patch = chosenColors(s, { [key]: color })
        Object.assign(s, patch)
        apply(patch)
        refreshPins()
      },
      presetsFor(type),
    )
    refreshPins()
    pin.className = 'item'
    menu.append(el('hr'), group, hint, pin)
  })
}

function eraserControls(s) {
  const drawSize = (b, i) => {
    const diameter = s.sizes[i]
    b.title =
      'Tamaño ' +
      (i + 1) +
      ' · ' +
      +diameter.toFixed(1) +
      ' px · ' +
      (i === s.slot ? 'Clic para ajustar' : 'Clic para usar')
    b.style.setProperty('--diameter', Math.min(23, Math.max(5, Math.sqrt(diameter) * 3)) + 'px')
    b.setAttribute('aria-pressed', String(i === s.slot))
  }
  s.sizes.forEach((diameter, i) => {
    const b = button('Tamaño ' + (i + 1), Circle, () => {
      if (i !== s.slot) {
        close()
        s.slot = i
        s.size = diameter
        persist()
        toolbar()
        return
      }
      if (popup === 'diameter') return close()
      show('diameter', b, () => {
        const update = (value) => {
          s.sizes[i] = s.size = value
          drawSize(b, i)
          e.updateEraser()
        }
        number(
          'Diámetro',
          s.size,
          2,
          100,
          1,
          (v) => {
            update(v)
            persist()
          },
          true,
          '',
          update,
        )
      })
    })
    b.className = 'eraser-size'
    b.replaceChildren(el('i'))
    drawSize(b, i)
    quick.append(segment(b, 'diameter'))
  })
  quick.append(divider(), btn('clear'))
}

function removeTapes() {
  close()
  const ids = e.objects.filter((o) => o.type === 'tape' && !o.locked).map((o) => o.id)
  if (ids.length) e.remove(ids)
}
function collapseQuick() {
  if (quick.hidden) return
  collapsedTool = e.tool
  hidePanel(quick)
  const active = tools.querySelector('button.active')
  if (active) {
    active.setAttribute('aria-expanded', 'false')
    active.title = active.title.replace('Ocultar barra rápida', 'Mostrar barra rápida')
  }
}
function quickControls() {
  const type = e.tool,
    s = e.styles[type]
  const changing = quick.dataset.tool !== type || quick.hidden
  const writing = writingTools.includes(type)
  const previous = writing && !quick.hidden && quick.querySelector('.ink-options')
  const entering = changing && !previous
  const transition = entering ? panelMotion(quick) : barMotion(previous || quick)
  quick.dataset.tool = type
  if (type !== collapsedTool) collapsedTool = null
  if (collapsedTool === type || barHidden || e.hidden || e.ids.length || e.editing || !s) return hidePanel(quick)
  showPanel(quick)
  if (!previous) quick.replaceChildren()
  let controls = quick
  if (writing) {
    controls = previous || el('div', null, 'ink-options')
    if (!previous) quick.append(...writingTools.map((k) => btn(k)), divider(), controls)
    else {
      controls.replaceChildren()
      for (const b of quick.querySelectorAll(':scope > button')) {
        const active = b.dataset.command === type
        b.classList.toggle('active', active)
        b.setAttribute('aria-pressed', String(active))
      }
    }
  }
  quick.setAttribute('aria-label', 'Opciones de ' + names[type][0])
  function choice(label, icon, active, patch) {
    const b = button(label, icon, () => {
      close()
      if (type === 'laser' && 'fixed' in patch) {
        if (!patch.fixed && s.fixed) e.clearLaser(true)
        e.laserEraser = false
      }
      Object.assign(s, chosenColors(s, patch))
      const color = patch.color || patch.textColor || patch.fill
      if (color) trackColor(color)
      persist()
      toolbar()
    })
    b.setAttribute('aria-pressed', String(active))
    if (['eraser', 'select', 'shape'].includes(type) || 'fixed' in patch) segment(b, 'mode')
    controls.append(b)
    return b
  }
  if (type === 'pen' || type === 'pencil') {
    const hold = button('Reconocer formas al mantener pulsado', DraftingCompass, (b) => {
      close()
      e.prefs.hold = !e.prefs.hold
      persist()
      updateHold(b)
    })
    function updateHold(b) {
      b.setAttribute('aria-pressed', String(e.prefs.hold))
      b.title =
        b.ariaLabel + ' · ' + (e.prefs.hold ? 'Encendido · Clic para apagar' : 'Apagado · Clic para encender')
    }
    hold.className = 'recognize'
    updateHold(hold)
    controls.append(hold)
  }
  if (type === 'eraser') {
    choice('Trazo completo', Eraser, !s.partial, { partial: false }).append('Trazo completo')
    choice('Parcial', Scissors, s.partial, { partial: true }).append('Parcial')
    quick.append(divider())
    eraserControls(s)
  }
  if (type === 'pan') {
    const modes = el('div', null, 'hand-modes')
    function sync() {
      for (const [i, b] of [...modes.children].entries())
        b.setAttribute('aria-pressed', String(Boolean(i) === s.clickSelect))
    }
    for (const [label, icon, select] of [
      ['Solo desplazar', Hand, false],
      ['Desplazar y seleccionar', MousePointerClick, true],
    ]) {
      modes.append(
        button(label, icon, () => {
          close()
          s.clickSelect = select
          sync()
          persist()
        }),
      )
    }
    for (const b of modes.children) segment(b, 'hand')
    sync()
    quick.append(modes)
  }
  if (type === 'select') {
    choice('Lazo rectangular', BoxSelect, !s.free, { free: false }).append('Rectangular')
    choice('Lazo libre', Lasso, s.free, { free: true }).append('Libre')
  }
  if (type === 'shape')
    Object.entries(shapes).forEach(([shape, label], i) =>
      choice(label, shapeIcons[i], shape === s.shape, { shape }),
    )
  if (type === 'laser') {
    choice('Punto', Circle, !s.line && !s.fixed, { line: false, fixed: false })
    choice('Línea temporal', Spline, s.line && !s.fixed, { line: true, fixed: false })
    const fixed = choice('Estela fija', PencilLine, s.fixed && !e.laserEraser, { line: false, fixed: true })
    fixed.title = 'Estela fija · Arrastra para marcar hasta salir de este modo'
    if (s.fixed) {
      const rubber = button('Goma del láser', Eraser, () => {
        close()
        e.laserEraser = !e.laserEraser
        toolbar()
      })
      rubber.setAttribute('aria-pressed', String(e.laserEraser))
      rubber.title = e.laserEraser ? 'Volver a dibujar la estela' : 'Goma del láser · Borra solo la estela fija'
      quick.append(
        divider(),
        rubber,
        button('Limpiar estela', BrushCleaning, () => {
          close()
          e.clearLaser()
          toolbar()
        }),
      )
    } else if (s.line) {
      quick.append(divider())
      const press = choice('Estela al mantener pulsado', MousePointerClick, s.onPress, { onPress: !s.onPress })
      press.title =
        press.ariaLabel +
        ' · ' +
        (s.onPress ? 'Encendido · Clic para usar estela continua' : 'Apagado · Clic para encender')
    }
  }
  if (type === 'focus') choice('Puntero láser', laserPointer, s.laser, { laser: !s.laser })
  if (['highlight', 'tape'].includes(type)) {
    choice('Trazo recto', DiagonalLine, s.straight, { straight: !s.straight })
  }
  if (type === 'shape' || type === 'laser') quick.append(divider())
  styleControls(controls, type, s, (patch) => {
    Object.assign(s, patch)
    persist()
    toolbar()
  })
  if (type === 'tape') controls.append(button('Quitar todas las cintas', Trash2, removeTapes))
  if (type === 'laser' && s.line && !s.fixed) {
    picker(quick, 'Duración', Timer, 'duration', () =>
      number(
        'Duración',
        s.duration,
        0.3,
        5,
        0.01,
        (v) => {
          s.duration = v
          persist()
        },
        true,
        's',
        (v) => {
          s.duration = v
        },
      ),
    )
  }
  if (type === 'focus') quick.append(btn('style'))
  alignQuick()
  transition?.()
  if (entering) revealOptions(quick)
}
function moveBar(x, y) {
  tools.style.transform = 'none'
  tools.style.bottom = 'auto'
  place(tools, x, y)
  alignQuick()
}
for (const strip of [tools, quick])
  strip.addEventListener('keydown', (ev) => {
    if (!ev.key.startsWith('Arrow')) return
    ev.preventDefault()
    const dir = ['ArrowLeft', 'ArrowUp'].includes(ev.key) ? -1 : 1
    if (ev.target.classList.contains('grip') && ev.shiftKey) {
      const r = tools.getBoundingClientRect()
      const dx = ['ArrowLeft', 'ArrowRight'].includes(ev.key) ? dir * 12 : 0
      moveBar(r.left + dx, r.top + (dx ? 0 : dir * 12))
      persist({ bar: [tools.offsetLeft, tools.offsetTop] })
      return
    }
    const buttons = [...strip.querySelectorAll('button:not(:disabled)')]
    buttons[(buttons.indexOf(ev.target) + dir + buttons.length) % buttons.length].focus()
  })
// Arm only on actual movement. Rebuilding the toolbar after a click can
// otherwise fire pointerenter under a stationary pointer and undo the close.
function revealOnHover(button, key) {
  let timer
  button.onpointerleave = button.onpointerdown = () => clearTimeout(timer)
  button.onpointermove = (event) => {
    clearTimeout(timer)
    if (event.buttons || event.pointerType === 'touch' || collapsedTool !== key) return
    timer = setTimeout(() => {
      if (
        !button.isConnected ||
        !button.matches(':hover') ||
        key !== e.tool ||
        collapsedTool !== key ||
        e.drag ||
        e.editing ||
        e.hidden ||
        e.ids.length ||
        popup ||
        barHidden
      )
        return
      collapsedTool = null
      toolbar()
    }, 350)
  }
}
function toolbar() {
  surface.style.cursor = e.hidden
    ? 'default'
    : {
        pan: e.drag?.tool === 'pan' ? 'grabbing' : 'grab',
        select: 'default',
        eraser: 'none',
        arrow: creationCursors.arrow,
        text: creationCursors.text,
        note: creationCursors.note,
        shape: creationCursors[e.styles.shape.shape],
        laser: 'none',
        focus: 'none',
      }[e.tool] || 'crosshair'
  dismissHint()
  const focused = document.activeElement
  const owner = focused.closest('#tools,#quick')
  const index = owner ? [...owner.querySelectorAll('button')].indexOf(focused) : -1
  const grip = button('Mover barra', GripVertical, () => {})
  grip.title += ' · Shift + flechas'
  grip.className = 'grip'
  grip.onpointerdown = (ev) => {
    close()
    const r = tools.getBoundingClientRect(),
      dx = ev.clientX - r.left,
      dy = ev.clientY - r.top
    grip.setPointerCapture(ev.pointerId)
    grip.onpointermove = (event) => moveBar(event.clientX - dx, event.clientY - dy)
    grip.onlostpointercapture = () => {
      grip.onpointermove = null
      persist({ bar: [tools.offsetLeft, tools.offsetTop] })
    }
  }
  if (writingTools.includes(e.tool)) lastInk = e.tool
  const count = Math.max(3, Math.floor((innerWidth - 132) / 36))
  const items = [
    'select',
    'pan',
    lastInk,
    'eraser',
    'shape',
    'arrow',
    'text',
    'note',
    'elements',
    'image',
    'laser',
  ].slice(0, count)
  if (!items.includes(e.tool)) items[items.length === 3 ? 1 : items.length - 1] = e.tool
  const controls = [grip]
  for (const key of items) {
    if ([lastInk, 'shape', 'text', 'laser'].includes(key)) controls.push(divider())
    const b = btn(key)
    if (e.styles[key]) {
      b.setAttribute('aria-controls', 'quick')
      if (key === e.tool) revealOnHover(b, key)
      const open = key === e.tool && collapsedTool !== key && !e.ids.length && !e.hidden && !e.editing
      b.setAttribute('aria-expanded', String(open))
      b.title += open ? ' · Ocultar barra rápida' : ' · Mostrar barra rápida'
    }
    if (key === lastInk) b.title += ' · Herramientas de escritura'
    controls.push(b)
  }
  const slideTool = selectionMotion(tools, ':scope > button.active')
  const slideInk = selectionMotion(quick, ':scope > button[data-command].active')
  const transition = barMotion(tools)
  tools.replaceChildren(...controls, btn('more'))
  tools.hidden = barHidden
  if (!barHidden && tools.style.transform === 'none') place(tools, tools.offsetLeft, tools.offsetTop)
  quickControls()
  transition?.()
  slideTool?.()
  slideInk?.()
  if (owner && !owner.hidden) owner.querySelectorAll('button')[index]?.focus({ preventScroll: true })
}
function selectionColor(items) {
  const tones = [
    ...new Set(
      items
        .filter((o) => !['image', 'emoji'].includes(o.type))
        .map((o) => (['text', 'note'].includes(o.type) ? o.textColor : o.color))
        .filter(Boolean),
    ),
  ]
  if (!tones.length) return
  const mixed = tones.length > 1
  const chip = picker(context, 'Recolorear', Palette, 'recolor', () => {
    colors('Color', mixed ? null : tones[0], (color) => {
      e.commit(
        e.objects.map((o) => {
          if (!e.ids.includes(o.id) || o.locked || ['image', 'emoji'].includes(o.type)) return o
          if (['text', 'note'].includes(o.type))
            return { ...o, textColor: color, textPaper: textPaper(o, e.log.state.paper.color) }
          return {
            ...o,
            color,
            colorPaper: e.log.state.paper.color,
            ...(o.type === 'shape' ? { fill: color } : {}),
          }
        }),
      )
    })
  })
  chip.title = mixed ? 'Recolorear · Varios colores' : 'Recolorear · ' + tones[0]
  chip.replaceChildren(el('i'))
  const sample = tones.slice(0, 4)
  chip.style.setProperty(
    '--pigment',
    mixed
      ? 'conic-gradient(' +
          sample
            .map((c, i) => c + ' ' + (100 * i) / sample.length + '% ' + (100 * (i + 1)) / sample.length + '%')
            .join(',') +
          ')'
      : tones[0],
  )
}
let panelSelection
function selectionBar() {
  const items = e.selected,
    o = items[0]
  const selection = JSON.stringify(e.ids)
  const changedSelection = selection !== panelSelection
  if (changedSelection) resetPanel(context)
  panelSelection = selection
  if (!items.length || e.drag || e.editing || e.hidden) return hidePanel(context)
  const entering = context.hidden || changedSelection
  const transition = entering ? null : barMotion(context)
  showPanel(context)
  context.replaceChildren()
  const single = items.length === 1
  const locked = items.some((item) => item.locked)
  if (!locked) {
    if (single) {
      styleControls(context, o.type, o, (patch) => e.patch(patch))
      if (['text', 'note', 'shape'].includes(o.type)) {
        context.append(button(o.text ? 'Editar texto' : 'Añadir texto', TextCursorInput, () => write(o)))
      }
      if (o.type === 'tape')
        context.append(
          button(o.revealed ? 'Cubrir con cinta' : 'Revelar contenido', o.revealed ? EyeOff : Eye, () => {
            close()
            e.patch({ revealed: !o.revealed })
          }),
        )
      if (['image', 'emoji'].includes(o.type)) context.append(btn('position'), btn('backward'), btn('front'))
    } else {
      selectionColor(items)
      context.append(btn(groupCommand(items)))
      context.append(btn('position'), btn('capture'))
    }
    context.append(divider())
  }
  if (single && !locked && ['text', 'note', 'shape'].includes(o.type) && o.text) {
    context.append(
      button(o.language ? 'Ajustar código al contenido' : 'Ajustar al contenido', WandSparkles, () => {
        const size = fitText(o)
        if (o.w !== size.w || o.h !== size.h) {
          close()
          e.cancelFit = glideFit(
            context,
            o,
            { ...o, ...size },
            () => e.patch(size),
            (frame) => e.previewFit(frame),
          )
        }
      }),
    )
  }
  if (locked) context.append(btn('lock'))
  else context.append(btn('duplicate'), btn('delete'))
  context.append(btn('actions'))
  addPanelGrip(context, close)
  // Tip geometry changes the ink bounds, but should never move the controls under the pointer.
  const line = single && o.type === 'arrow'
  const b = bounds(line ? [{ ...o, headStart: 'none', headEnd: 'none' }] : items, e.objects)
  const [x, y] = client([b.x, b.y], e.v)
  placeBar(context, { x, y, width: b.w * e.v.zoom, height: b.h * e.v.zoom })
  if (entering) revealOptions(context)
  transition?.()
}

function insertionCenter(w, h) {
  const { x, y, w: width, h: height } = e.frameRect
  const pw = w * e.v.zoom,
    ph = h * e.v.zoom
  const [left, top] = position({ x, y, width, height }, pw, ph, obstacles())
  return world([left + pw / 2, top + ph / 2], e.v)
}
function write(o) {
  if (o.locked) {
    toast('Objeto bloqueado')
    return
  }
  close()
  const exists = e.objects.includes(o)
  // A fading selection strip would show through the editor glass.
  hidePanel(context, true)
  hidePanel(menu, true)
  e.editing = o.id
  e.paint()
  edit(
    o,
    e.v,
    (item) => {
      e.editing = null
      if (item.textColor !== o.textColor) item.textPaper = textPaper(item, e.log.state.paper.color)
      if (!item.text.trim() && item.type === 'text') {
        if (exists) e.remove([item.id])
        else e.paint()
        return
      }
      if (exists) {
        e.select([item])
        e.commit(e.objects.map((old) => (old === o ? item : old)))
      } else e.insert([item])
    },
    () => {
      e.editing = null
      e.paint()
    },
    (draft) => e.paint([...e.objects.filter((item) => item.id !== draft.id), draft], true),
    e.log.state.paper.color,
  )
}
function item(k) {
  menu.append(btn(k, true))
}
function heading(s) {
  menu.append(el('h3', s))
}
function row(label, control) {
  const r = el('label', label)
  r.append(control)
  menu.append(r)
  return r
}
function choose(label, value, choices, fn) {
  const sel = el('select')
  for (const [k, v] of Object.entries(choices)) sel.add(new Option(v, k))
  sel.value = value
  sel.onchange = () => fn(sel.value)
  row(label, sel)
}
function number(label, value, min, max, step, fn, range = false, unit = '', live) {
  const input = el('input')
  Object.assign(input, { type: range ? 'range' : 'number', min, max, step, value })
  const r = row(label, input)
  if (range) {
    const out = el('small')
    out.style.inlineSize = unit ? '6ch' : '4ch'
    r.append(out)
    input.setAttribute('aria-label', label)
    if (unit) r.className = 'duration-row'
    input.oninput = (event) => {
      if (event) live?.(input.valueAsNumber)
      out.textContent = unit ? input.valueAsNumber.toFixed(2).replace('.', ',') + ' ' + unit : input.value
      input.setAttribute('aria-valuetext', out.textContent)
    }
    input.oninput()
  }
  input.onchange = () => {
    input.value = clamp(+input.value, min, max)
    fn(+input.value)
  }
}
function toggle(label, value, fn) {
  const input = el('input')
  input.type = 'checkbox'
  input.checked = value
  input.onchange = () => fn(input.checked)
  return row(label, input)
}
const noteColors = ['#ffc2df', '#ffd09c', '#ffea83', '#b3ebc2', '#a7d9ff', '#dcc5ff']
function fillColors(s, update) {
  const text = s.type === 'text'
  const chips = colors(
    text ? 'Color de fondo' : 'Color de relleno',
    s.fill === 'none' ? '#ffffff' : s.fill,
    (fill) => update(text ? { fill } : { fill, filled: true }),
  )
  const clear = button('Sin relleno', null, () => {
    for (const b of chips.children) b.classList.toggle('chosen', b === clear)
    update(text ? { fill: 'none' } : { filled: false })
  })
  clear.replaceChildren()
  clear.className = 'swatch transparent'
  chips.prepend(segment(clear, 'swatch'))
  if (text ? !s.fill || s.fill === 'none' : !s.filled) {
    chips.querySelector('.chosen')?.classList.remove('chosen')
    clear.classList.add('chosen')
  }
}
function colors(label, value, fn, presets = palette, baseRow) {
  const input = el('input')
  input.type = 'color'
  input.value = value || '#222523'
  const r = row(label, input),
    hex = el('input')
  hex.value = value || ''
  if (!value) hex.placeholder = 'Mixto'
  hex.setAttribute('aria-label', label + ' HEX')
  r.className = 'color-row'
  input.setAttribute('aria-label', label)
  r.append(hex)
  function apply(c) {
    if (!/^#[a-f0-9]{6}$/i.test(c)) {
      toast('Usa un color HEX de seis dígitos')
      return
    }
    c = c.toLowerCase()
    trackColor(c)
    input.value = hex.value = c
    fn(c)
    persist()
    for (const b of chips.children) b.classList.toggle('chosen', b.title === c)
  }
  input.onchange = () => apply(input.value)
  hex.onchange = () => apply(hex.value.startsWith('#') ? hex.value : '#' + hex.value)
  const chips = el('div', null, 'chips swatches')
  const base = presets.length ? presets : paperColors
  const history = [...new Set(recent.map((c) => c.toLowerCase()))].filter((c) => !base.includes(c))
  function swatch(c) {
    const b = button(c, null, () => apply(c))
    b.replaceChildren()
    b.className = 'swatch' + (value === c ? ' chosen' : '')
    b.style.background = c
    return segment(b, 'swatch')
  }
  chips.append(...presets.map(swatch))
  if (presets === laserPalette) {
    const strip = el('div', null, 'laser-colors')
    r.firstChild.remove()
    strip.append(chips, r)
    menu.append(strip)
  } else {
    if (presets.length) {
      chips.classList.add('drawing-colors')
      menu.append(chips)
    }
    if (['paper', 'color'].includes(popup) && history.length && menu.querySelector('h3')) {
      const header = menu.querySelector('h3')
      const deck = el('div', null, 'color-deck')
      const basic = baseRow || chips
      const recentChips = el('div', null, 'chips swatches')
      recentChips.append(...history.map(swatch))
      basic.replaceWith(deck)
      deck.append(basic, recentChips)
      recentChips.inert = true
      const toggle = button(
        'Recientes',
        History,
        (b) => {
          const showRecent = recentChips.inert
          recentChips.inert = !showRecent
          basic.inert = showRecent
          b.setAttribute('aria-pressed', String(showRecent))
          revealOptions(showRecent ? recentChips : basic)
        },
        true,
      )
      toggle.setAttribute('aria-pressed', 'false')
      header.append(toggle)
    }
  }
  return chips
}
function settingsPanel() {
  const one = e.selected[0],
    type = one?.type || e.tool,
    s = { ...(one || e.styles[type]) }
  const update = (patch) => {
    Object.assign(s, chosenColors(s, patch))
    if (one) e.patch(patch)
    else {
      Object.assign(e.styles[type], patch)
      persist()
      if (
        Object.keys(patch).some((k) =>
          [
            'width',
            'size',
            'radius',
            'color',
            'fill',
            'textColor',
            'straight',
            'partial',
            'shape',
            'path',
            'free',
            'laser',
          ].includes(k),
        )
      )
        toolbar()
    }
  }
  const set = (k) => (v) => update({ [k]: v })
  heading(names[type][0])
  if (one?.locked) {
    item('lock')
    return
  }
  if (type === 'pan') {
    item('fit')
    item('origin')
    return
  }
  if (type === 'image' || type === 'emoji') {
    item('position')
    item('actions')
    return
  }
  if (type === 'focus') {
    number('Radio', s.radius, 40, 400, 5, set('radius'), true)
    number('Intensidad', s.dim, 0.1, 0.9, 0.05, set('dim'), true)
    toggle('Puntero láser', s.laser, set('laser'))
    return
  }
  const hasQuickControls = !one && !quick.hidden
  if (type === 'shape' && !hasQuickControls) {
    const chips = el('div', null, 'chips')

    Object.entries(shapes).forEach(([k, title], i) => {
      const b = button(title, shapeIcons[i], () => {
        update({ shape: k })
        for (const other of chips.children) other.classList.toggle('active', b === other)
      })
      if (k === s.shape) b.className = 'active'
      chips.append(segment(b, 'shape'))
    })
    menu.append(chips)
  }
  const tabs = el('div', null, 'shape-tabs')
  if (type === 'shape') menu.append(tabs)
  colors(type === 'shape' ? 'Contorno' : 'Color', s.color, set('color'), presetsFor(type))
  const mm = type === 'shape'
  number(
    mm ? 'Ancho (mm)' : 'Grosor',
    mm ? +((s.width * 25.4) / 96).toFixed(2) : s.width,
    mm ? 0.05 : 0.2,
    mm ? 10 : 80,
    mm ? 0.01 : 0.1,
    (v) => update({ width: mm ? (v * 96) / 25.4 : v }),
  )
  if (mm) {
    choose('Trazo', s.dash, strokes, set('dash'))
    number('Radio', s.radius, 0, 90, 1, set('radius'), true)
    const outlinePanel = el('div')
    while (tabs.nextSibling) outlinePanel.append(tabs.nextSibling)
    fillColors(s, update)
    number(
      'Opacidad (%)',
      Math.round(s.fillOpacity * 100),
      0,
      100,
      1,
      (v) => update({ fillOpacity: v / 100 }),
      true,
    )
    const fillPanel = el('div')
    while (tabs.nextSibling) fillPanel.append(tabs.nextSibling)
    const panels = el('div', null, 'shape-panels')
    panels.append(outlinePanel, fillPanel)
    menu.append(panels)
    const switchTo = (panel) => {
      for (const [i, section] of [...panels.children].entries()) {
        section.inert = section !== panel
        tabs.children[i].setAttribute('aria-pressed', String(panel === section))
      }
    }
    tabs.append(
      button('Contorno', Square, () => switchTo(outlinePanel), true),
      button('Relleno', PaintBucket, () => switchTo(fillPanel), true),
    )
    for (const b of tabs.children) segment(b, 'shape-style')
    switchTo(outlinePanel)
  }
  if (['highlight', 'tape'].includes(type)) toggle('Trazo recto', s.straight, set('straight'))
  if (type === 'highlight') number('Opacidad', s.opacity, 0.05, 0.95, 0.05, set('opacity'), true)
  if (type === 'tape') menu.append(button('Quitar todas las cintas', Trash2, removeTapes, true))
}
function exportPanel() {
  heading('Exportar PNG')
  const choices = {
    view: 'Vista actual',
    ...(e.objects.length ? { all: 'Todo el dibujo' } : {}),
    ...(e.ids.length ? { selection: 'Selección' } : {}),
  }
  let mode = e.ids.length ? 'selection' : 'view',
    scale = 1
  choose('Región', mode, choices, (v) => (mode = v))
  choose('Escala', 1, { '.25': '25 %', '.5': '50 %', 1: '100 %', 2: '200 %', 4: '400 %' }, (v) => (scale = +v))
  menu.append(button('Vista previa', Camera, () => preview(mode, scale), true))
}
let sharing = false
async function preview(mode, scale = 1) {
  close()
  let b = mode === 'view' ? e.viewport : mode === 'selection' ? e.selectionFrame : bounds(e.objects)
  if (!b) return
  if (mode === 'view') scale *= e.v.zoom
  if (mode === 'all') {
    b = { x: b.x - 18, y: b.y - 18, w: b.w + 36, h: b.h + 36 }
  }
  try {
    const blob = await raster(e.doc, b, scale),
      url = URL.createObjectURL(blob)
    const d = dialog('Vista previa', Camera),
      img = el('img'),
      f = el('footer'),
      file = new File([blob], e.name + '.png', { type: 'image/png' })
    d.classList.add('capture-preview')
    img.src = url
    img.alt = 'Imagen de la pizarra'
    f.append(button('Cancelar', X, () => d.close(), true))
    if (navigator.canShare?.({ files: [file] }))
      f.append(
        button(
          'Compartir',
          Share2,
          async (control) => {
            if (sharing) return
            sharing = control.disabled = true
            control.setAttribute('aria-busy', 'true')
            try {
              await navigator.share({ files: [file] })
            } catch (err) {
              if (err.name !== 'AbortError') {
                const status = d.querySelector('[role=status]') || el('p')
                status.setAttribute('role', 'status')
                status.textContent =
                  err.name === 'InvalidStateError'
                    ? 'Cierra la hoja de compartir anterior y vuelve a intentarlo.'
                    : 'No se pudo compartir. Prueba con Copiar o Guardar.'
                d.append(status)
              }
            } finally {
              sharing = control.disabled = false
              control.removeAttribute('aria-busy')
            }
          },
          true,
        ),
      )
    if (navigator.clipboard?.write && window.ClipboardItem)
      f.append(
        button(
          'Copiar',
          Copy,
          async () => {
            try {
              await navigator.clipboard.write([new ClipboardItem({ 'image/png': blob })])
              d.close()
              toast('Imagen copiada')
            } catch {
              toast('No se pudo copiar la imagen')
            }
          },
          true,
        ),
      )
    const save = button(
      window.showSaveFilePicker ? 'Guardar como…' : 'Descargar PNG',
      Download,
      async () => {
        if (window.showSaveFilePicker) {
          try {
            const handle = await window.showSaveFilePicker({
              suggestedName: file.name,
              types: [{ description: 'Imagen PNG', accept: { 'image/png': ['.png'] } }],
            })
            const stream = await handle.createWritable()
            await stream.write(blob)
            await stream.close()
            d.close()
          } catch (error) {
            if (error.name !== 'AbortError') toast('No se pudo guardar el PNG')
          }
          return
        }
        const a = el('a')
        a.download = file.name
        a.href = url
        a.click()
        d.close()
      },
      true,
    )
    save.className = 'active'
    f.append(save)
    d.append(img, f)
    d.onclose = () => setTimeout(() => URL.revokeObjectURL(url), 10000)
    d.showModal()
  } catch (err) {
    toast(err.message)
  }
}
function openBoard(doc) {
  e.reset(doc)
  barHidden = false
  e.paint()
}
function fileAction(action, next) {
  const snapshot = e.log.state
  files(action, e.doc, {
    saved(name) {
      e.name = name
      e.log.markSaved(snapshot)
      changed()
      toast('Guardado en este navegador')
      if (!e.log.dirty) queueMicrotask(() => next?.())
    },
    opened: openBoard,
    discard: () => queueMicrotask(() => next?.()),
    error: toast,
  })
}
function replace(next) {
  if (e.log.dirty) fileAction('finish', next)
  else next()
}
function transformSelection(to, a = 0) {
  const b = bounds(e.selected, e.objects)
  if (!b) return
  const updates = transform(e.selected, b, { ...b, ...to }, a)
  const map = new Map(updates.map((o) => [o.id, o]))
  e.commit(e.objects.map((o) => map.get(o.id) || o))
}
function openContext([x, y]) {
  close()
  menuPoint = world([x, y], e.v)
  anchorButton = new DOMRect(x, y, 0, 0)
  menu.replaceChildren()
  showPanel(menu)
  menu.style.maxHeight = ''
  popup = 'actions'
  menu.dataset.panel = popup
  actionMenu()
  if (e.ids.length) addPanelGrip(menu)
  revealOptions(menu)
  place(menu, x + menu.offsetWidth + 12 < innerWidth ? x + 5 : x - menu.offsetWidth - 5, y + 4)
}

async function transcribe(items) {
  if (!handwriting(items)) return
  const original = e.objects
  const d = dialog('Convertir en texto', Type)
  const status = el('p', 'Reconociendo los trazos en este Mac…')
  status.setAttribute('role', 'status')
  const field = el('textarea')
  field.setAttribute('aria-label', 'Texto reconocido')
  field.hidden = true
  field.spellcheck = false
  field.setAttribute('autocorrect', 'off')
  const accept = button(
    'Convertir',
    Check,
    () => {
      const text = field.value.trim()
      if (!text || original !== e.objects) return
      const b = bounds(items),
        first = items[0]
      const size = e.styles.text.size
      const label = {
        ...e.styles.text,
        id: first.id,
        type: 'text',
        x: b.x,
        y: b.y,
        w: Math.max(b.w, 240),
        h: Math.max(b.h, size * 1.4 * text.split('\n').length + 12),
        angle: 0,
        text,
      }
      const ids = new Set(items.map((o) => o.id))
      e.select([label])
      e.commit(original.flatMap((o) => (o === first ? [label] : ids.has(o.id) ? [] : [o])))
      d.close()
    },
    true,
  )
  accept.className = 'active'
  accept.disabled = true
  field.oninput = () => (accept.disabled = !field.value.trim())
  const footer = el('footer')
  footer.append(
    button('Cancelar', X, () => d.close(), true),
    accept,
  )
  d.append(status, field, footer)
  const controller = new AbortController()
  d.onclose = () => controller.abort()
  d.showModal()
  try {
    const result = await recognizeText(items, controller.signal)
    if (!d.open) return
    status.textContent = result
      ? 'Revisa el texto antes de sustituir los trazos.'
      : 'No se reconoció texto. Puedes transcribirlo o cancelar.'
    field.hidden = false
    field.value = result
    accept.disabled = !result
    field.focus()
  } catch (error) {
    status.textContent = error.message
  }
}

function actionMenu() {
  renderContextMenu(menu, e.selected, btn, () => {
    close()
    e.patch({ revealed: !e.selected[0].revealed })
  })
}
function commands() {
  const { field: search, input } = iconField('search', 'Buscar acción o atajo', Search)
  const results = el('div', null, 'action-results')
  const groups = [
    ['Edición', [...actionSet, 'actions']],
    ['Herramientas', [...basic, 'ruler', 'style', 'more']],
    ['Vista', ['fit', 'origin', 'paper', 'float', 'bar', 'hide', 'keys']],
    ['Pizarra', ['undo', 'redo', 'new', 'open', 'save', 'export', 'example', 'finish']],
  ]
  const normalize = (s) => s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase()
  function filter() {
    results.replaceChildren()
    const query = normalize(input.value.trim())
    for (const [title, keys] of groups) {
      const matches = []
      for (const k of keys) {
        if (['group', 'ungroup'].includes(k) && groupCommand(e.selected) !== k) continue
        if (k === 'transcribe' && !handwriting(e.selected)) continue
        if (title === 'Edición' && !e.ids.length && k !== 'paste') continue
        const b = btn(k, true)
        if (normalize(b.title + ' ' + title).includes(query)) matches.push(b)
      }
      if (matches.length) results.append(el('h3', title), ...matches)
    }
    if (!results.childElementCount) results.append(el('h3', 'Sin resultados'))
    results.scrollTop = 0
  }
  input.oninput = filter
  menu.append(search, results)
  const navigate = (event) => {
    const buttons = [...results.querySelectorAll('button:enabled')]
    if (!buttons.length) return
    if (event.key === 'Enter' && event.target === input) buttons[0].click()
    if (!['ArrowDown', 'ArrowUp'].includes(event.key)) return
    event.preventDefault()
    const index = buttons.indexOf(event.target) + (event.key === 'ArrowDown' ? 1 : -1)
    if (index === -1) input.focus()
    else (buttons[index] || buttons.at(index < 0 ? -1 : 0)).focus()
  }
  search.onkeydown = results.onkeydown = navigate
  filter()
  input.focus()
}
const api = {
  toast,
  zoom: () => e.v.zoom,
  selection: () => e.selected,
  insertGroup: (objects) => e.paste(objects),
  insertEmoji(glyphs, location) {
    const size = 72 / e.v.zoom,
      columns = Math.min(glyphs.length, 6)
    const w = columns * size,
      h = Math.ceil(glyphs.length / columns) * size
    const [x, y] = location ?? insertionCenter(w, h)
    e.insert(
      glyphs.map((glyph, i) => ({
        id: uid(),
        type: 'emoji',
        glyph,
        x: x - w / 2 + (i % columns) * size,
        y: y - h / 2 + Math.floor(i / columns) * size,
        w: size,
        h: size,
        angle: 0,
      })),
    )
  },
  insertImage(src, w, h, location) {
    const z = Math.min(1, 400 / w, 300 / h, (e.frameRect.w - 16) / w, (e.frameRect.h - 16) / h) / e.v.zoom
    const [x, y] = location ?? insertionCenter(w * z, h * z)
    e.insert([
      { type: 'image', id: uid(), src, x: x - (w * z) / 2, y: y - (h * z) / 2, w: w * z, h: h * z, angle: 0 },
    ])
  },
}
bindDrop(e, api)

function onBoard(event) {
  return (
    !event.defaultPrevented &&
    !e.drag &&
    !e.editing &&
    !document.querySelector('dialog[open]') &&
    !event.target.closest?.('input,textarea,select,[contenteditable=true]')
  )
}

function copySelection(cut, data) {
  clip = e.selected
  // Replace a previous system image on explicit copy. Object data stays in this tab.
  const label = 'Pizarra · ' + (clip.length === 1 ? names[clip[0].type][0] : clip.length + ' objetos')
  clipLabel = label
  if (data) data.setData('text/plain', label)
  else navigator.clipboard?.writeText?.(label).catch(() => toast('Selección copiada solo en esta pestaña'))
  if (cut) e.remove()
  toast('Selección copiada')
}

for (const eventName of ['copy', 'cut']) {
  document.addEventListener(eventName, (event) => {
    if (!onBoard(event) || !e.selected.length) return
    event.preventDefault()
    copySelection(eventName === 'cut', event.clipboardData)
  })
}

async function pasteBoard(data, location) {
  const doc = e.log
  close()
  try {
    const incoming = data ? pastedFiles(data) : []
    const boards = incoming.filter((file) => /\.lwboard$/i.test(file.name))
    if (boards.length > 1) return toast('Pega una sola pizarra a la vez.')
    if (boards.length) {
      try {
        const opened = await importBoard(boards[0])
        if (doc === e.log && !e.editing && !e.drag && !document.querySelector('dialog[open]'))
          replace(() => openBoard(opened))
      } catch (error) {
        toast(error.name === 'Error' ? error.message : 'No se pudo leer la pizarra. Usa Abrir → Abrir archivo.')
      }
      return
    }
    const { image, text } = data
      ? { image: pastedImage(data, incoming), text: data.getData('text/plain') }
      : await readClipboard()
    if (doc !== e.log) return
    if (image) {
      const entry = await decodeImage(image)
      if (doc === e.log && !e.drag && !e.editing && !document.querySelector('dialog[open]'))
        api.insertImage(entry.src, entry.w, entry.h, location)
    } else if (doc === e.log) {
      const glyphs = emojis(text)
      if (glyphs.length) return api.insertEmoji(glyphs, location)
      if (clip.length && !incoming.length && text === clipLabel) e.paste(clip, undefined, location)
      else toast('No hay contenido compatible. Para .lwboard usa Abrir → Abrir archivo.')
    }
  } catch (error) {
    toast(
      error.name === 'NotAllowedError' || (!data && !navigator.clipboard?.read)
        ? 'Usa ⌘V o Ctrl+V sobre el lienzo para pegar'
        : 'No se pudo pegar la imagen. ' + error.message,
    )
  }
}

document.addEventListener('paste', (event) => {
  if (!onBoard(event) || !event.clipboardData) return
  event.preventDefault()
  pasteBoard(event.clipboardData)
})

function run(k, b) {
  const old = popup,
    location = menuPoint
  close()
  if (old === k && ['style', 'more', 'paper', 'actions', 'keys'].includes(k)) return
  const selected = e.selected,
    o = selected[0]
  if (['ruler', 'image', 'elements', 'create'].includes(k)) {
    extras(k, api)
    return
  }
  if (e.styles[k]) {
    if (k === e.tool && !e.hidden && !selected.length) {
      if (tools.contains(b)) {
        collapsedTool = quick.hidden ? null : k
        toolbar()
      }
    } else {
      collapsedTool = null
      e.use(k)
      persist({ tool: k })
    }
    return
  }
  if (!o && [...actionSet, 'actions'].includes(k) && k !== 'paste') {
    toast('Selecciona un objeto')
    return
  }
  switch (k) {
    case 'more':
      show(k, b, () => {
        heading('Herramientas')
        const strip = el('div', null, 'chips')
        for (const key of available)
          if (
            !tools.querySelector('[data-command=' + key + ']') &&
            (quick.hidden || !quick.querySelector('[data-command=' + key + ']'))
          )
            strip.append(btn(key))
        menu.append(strip, el('hr'))
        for (const id of ['new', 'example', 'float', 'paste', 'hide', 'bar', 'origin', 'clear', 'finish']) item(id)
      })
      break
    case 'style':
      if (selected.length > 1) {
        if (old !== 'recolor') context.querySelector('[data-picker=recolor]')?.click()
        return
      }
      if (!o && collapsedTool === e.tool) {
        collapsedTool = null
        toolbar()
      }
      if (!o?.locked && ['note', 'text', 'laser'].includes(o?.type || e.tool)) {
        const strip = o ? context : quick
        const target =
          strip.querySelector('[data-picker=font], [data-picker=duration]') ||
          strip.querySelector('[data-picker=swatches], [data-picker=measure]')
        if (target && old !== target.dataset.picker) target.click()
        return
      }
      if ((o?.type || e.tool) === 'arrow' && selected.length <= 1 && !o?.locked) {
        if (old !== 'measure') (o ? context : quick).querySelector('[data-picker=measure]')?.click()
        return
      }
      if (!o && e.tool === 'eraser') {
        if (old === 'diameter') return
        quick.querySelector('.eraser-size[aria-pressed=true]')?.click()
        return
      }
      if (!o && e.tool === 'select') {
        quick.querySelector('[aria-pressed=true]')?.focus()
        return
      }
      show(k, b, settingsPanel)
      break
    case 'keys':
      show(k, b, commands)
      break
    case 'float':
      toggleFrame()
      break
    case 'paper':
      show(k, b, function paperPanel() {
        heading('Fondo')
        const paper = e.log.state.paper
        const patterns = el('div', null, 'paper-choices')
        const shades = el('div', null, 'paper-choices')
        const set = (patch) => {
          e.defaultPaper = { ...e.log.state.paper, ...patch }
          e.commit(e.objects, e.defaultPaper)
          persist({ paper: e.defaultPaper })
        }
        function choice(row, label, icon, patch, active) {
          const b = button(
            label,
            icon,
            () => {
              set(patch)
              show('paper', null, paperPanel)
            },
            true,
          )
          b.setAttribute('aria-pressed', String(active))
          if (patch.color) {
            const dot = el('i')
            dot.style.background = patch.color === '#f9f8ed' ? '#ffe287' : patch.color
            b.prepend(dot)
          }
          row.append(segment(b, patch.color ? 'paper-color' : 'paper-pattern'))
        }
        for (const [id, label, icon] of [
          ['plain', 'Liso', Square],
          ['dots', 'Puntos', Grid2X2],
          ['grid', 'Cuadrícula', Grid3X3],
        ])
          choice(patterns, label, icon, { pattern: id }, paper.pattern === id)
        for (const [color, label] of [
          [paperColors[0], 'Blanco'],
          [paperColors[1], 'Amarillo'],
          [paperColors[2], 'Negro'],
        ])
          choice(shades, label, null, { color }, paper.color === color)
        menu.append(patterns, shades)
        colors(
          'Personalizado',
          paper.color,
          (color) => {
            set({ color })
            for (const [i, b] of [...shades.children].entries())
              b.setAttribute('aria-pressed', String(paperColors[i] === color))
          },
          [],
          shades,
        )
        menu.append(
          button(
            'Restablecer',
            RefreshCcw,
            () => {
              set({ pattern: 'dots', color: '#f9f8ed' })
              close()
            },
            true,
          ),
        )
      })
      break
    case 'hide':
      e.hidden = !e.hidden
      e.select()
      e.paint()
      toast(e.hidden ? 'Contenido oculto · I para mostrar' : 'Contenido visible')
      break
    case 'bar':
      barHidden = !barHidden
      toolbar()
      toast(barHidden ? 'Barra oculta · Shift B para mostrar' : 'Barra visible')
      break
    case 'clear':
      if (e.objects.length)
        ask(
          '¿Vaciar toda la pizarra, incluso fuera de la vista?',
          null,
          () => {
            e.select()
            e.commit([])
          },
          'Vaciar',
        )
      break
    case 'save':
      fileAction('save')
      break
    case 'open':
      replace(() => fileAction('open'))
      break
    case 'finish':
    case 'new':
      replace(() => {
        e.reset()
        e.paint()
      })
      break
    case 'example':
      replace(() => {
        e.reset(example())
        e.fit()
        e.log.push({ ...e.log.state })
        changed()
      })
      break
    case 'undo':
    case 'redo':
      e.undo(k === 'redo')
      break
    case 'fit':
      e.fit()
      break
    case 'origin':
      e.v = { zoom: 1, x: 0, y: 0 }
      e.paint()
      break
    case 'export':
      show(k, b, exportPanel)
      break
    case 'capture':
      preview('selection')
      break
    case 'actions':
      show(k, b, actionMenu)
      break
    case 'copy':
    case 'cut':
      copySelection(k === 'cut')
      break
    case 'paste':
      pasteBoard(null, location)
      break
    case 'group':
    case 'ungroup':
      e.group(k)
      break
    case 'duplicate':
      e.paste(selected, 22 / e.v.zoom)
      break
    case 'lock':
      e.patch({ locked: !selected.some((o) => o.locked) }, true)
      break
    case 'delete':
      e.remove()
      break
    case 'label':
      if (['shape', 'text', 'note'].includes(o.type)) write(o)
      else toast('Selecciona texto o una figura')
      break
    case 'apply': {
      const keys =
        'width color opacity fill filled fillOpacity dash radius font size textColor bold italic underline strike align lineHeight list'.split(
          ' ',
        )
      if (clip[0]?.type === 'text' && selected.every((item) => item.type === 'text'))
        keys.push('borderWidth', 'borderColor', 'borderDash')
      e.patch(Object.fromEntries(Object.entries(clip[0] || {}).filter(([key]) => keys.includes(key))))
      break
    }
    case 'backward': {
      const next = e.objects.slice()
      const movable = new Set(selected.filter((o) => !o.locked))
      for (let i = 1; i < next.length; i++) {
        if (movable.has(next[i]) && !movable.has(next[i - 1])) [next[i - 1], next[i]] = [next[i], next[i - 1]]
      }
      if (next.some((o, i) => o !== e.objects[i])) e.commit(next)
      break
    }
    case 'front':
    case 'back': {
      const move = e.objects.filter((i) => e.ids.includes(i.id) && !i.locked),
        rest = e.objects.filter((i) => !move.includes(i))
      e.commit(k === 'front' ? [...rest, ...move] : [...move, ...rest])
      break
    }
    case 'position':
      show(k, b, () => {
        heading('Transformar')
        const start = bounds(selected, e.objects),
          to = { ...start }
        let angle = 0
        for (const [key, label] of Object.entries({ x: 'X', y: 'Y', w: 'Ancho', h: 'Alto' }))
          number(
            label,
            +start[key].toFixed(2),
            key === 'w' || key === 'h' ? 0.01 : -1e9,
            1e9,
            0.01,
            (v) => (to[key] = v),
          )
        number('Girar (°)', 0, -360, 360, 1, (v) => (angle = v))
        menu.append(
          button(
            'Aplicar',
            Check,
            () => {
              close()
              transformSelection(to, angle)
            },
            true,
          ),
        )
      })
      break
    case 'transcribe':
      transcribe(selected)
      break
    case 'convert': {
      let count = 0
      const objects = e.objects.map((item) => {
        if (item.locked || !selected.includes(item)) return item
        if (item.type === 'note') {
          count++
          return { ...item, type: 'text', fill: 'none' }
        }
        if (item.type === 'shape' && item.rawPoints) {
          count++
          return { type: 'pen', id: item.id, ...e.styles.pen, points: item.rawPoints, color: item.color }
        }
        if (!['pen', 'pencil'].includes(item.type)) return item
        const shape = recognize(item.points)
        if (!shape) return item
        count++
        return e.freeShape(item, shape)
      })
      if (count) {
        e.commit(objects)
      } else toast('No se reconoció una figura cerrada')
      break
    }
  }
}
document.addEventListener('pointerdown', (ev) => {
  if (!menu.contains(ev.target) && !ev.target.closest('.glass')) close()
})
onbeforeunload = (ev) => {
  if (e.log.dirty) {
    ev.preventDefault()
    ev.returnValue = ''
  }
}
const toggleFrame = frameController(e, close)
bindInput(e, {
  creationCursors,
  collapseQuick,
  persist,
  run,
  shortcut,
  toast,
  close,
  write,
  menu,
  snapRuler,
  transformSelection,
  openContext,
})
if (new URLSearchParams(location.search).has('example')) {
  e.reset(example())
  e.fit()
  e.tool = 'select'
}
if (typeof config.tool === 'string' && Object.hasOwn(e.styles, config.tool)) e.tool = config.tool
if (Array.isArray(config.bar) && config.bar.length === 2 && config.bar.every(Number.isFinite)) {
  e.paint()
  moveBar(...config.bar)
}
e.paint()
