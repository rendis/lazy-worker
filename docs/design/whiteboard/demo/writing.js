import { foldSize, strokePattern } from './geometry.js'
import { segment, barMotion, glideFit } from './bar-motion.js'
import {
  codeLanguage,
  codeLines,
  codeBackground,
  lineHighlight,
  formatJSON,
  shiftMarks,
  toggleLines,
} from './code.js'
import {
  createElement,
  AlignLeft,
  AlignCenter,
  AlignRight,
  List,
  ListOrdered,
  WandSparkles,
  Braces,
  Highlighter,
} from 'lucide'
import { placeBar, addPanelGrip } from './placement.js'
import './writing.css'
import { contrast, opposite, textPaper } from './contrast.js'

const ns = 'http://www.w3.org/2000/svg'
const t = (en, es) => (document.documentElement.lang.startsWith('es') ? es : en)
const fonts = ['system-ui', 'Georgia', 'monospace', 'Helvetica', 'Verdana']
const color = (value) => (/^#[\da-f]{6}$/i.test(value || '') ? value : null)
const bounded = (value, low, high, fallback) =>
  Number.isFinite(value) ? Math.min(high, Math.max(low, value)) : fallback

function typography(o) {
  return {
    font: fonts.includes(o.font) ? o.font : 'system-ui',
    size: bounded(o.size, 6, 240, 20),
    textColor: color(o.textColor) || '#292923',
    align: ['left', 'right', 'center'].includes(o.align) ? o.align : o.type === 'shape' ? 'center' : 'left',
    lineHeight: bounded(o.lineHeight || 1.25, 0.8, 3, 1.25),
    padding: o.type === 'note' || o.language ? 12 : 5,
    bottom: o.type === 'note' ? Math.max(12, foldSize(o)) : 5,
    decoration: [o.underline && 'underline', o.strike && 'line-through'].filter(Boolean).join(' ') || 'none',
  }
}

function svg(name, attrs) {
  const el = document.createElementNS(ns, name)
  for (const [key, value] of Object.entries(attrs)) el.setAttribute(key, value)
  return el
}

let measure
function layout(o, style) {
  measure ||= document.createElement('canvas').getContext('2d')
  measure.font = (o.italic ? 'italic ' : '') + (o.bold ? 'bold ' : '') + style.size + 'px ' + style.font
  const width = Math.max(1, o.w - 2 * style.padding)
  const lines = []
  for (const [index, paragraph] of (o.text || '').split('\n').entries()) {
    const prefix = o.list === 'number' ? index + 1 + '. ' : o.list === 'bullet' ? '• ' : ''
    let row = prefix
    for (const word of paragraph.match(/\s+|\S+/gu) || []) {
      if (row.trim() && measure.measureText(row + word).width > width && word.trim()) {
        lines.push(row.trimEnd())
        row = ''
      }
      if (measure.measureText(word).width <= width) row += word
      else {
        for (const char of word) {
          if (row && measure.measureText(row + char).width > width) {
            lines.push(row)
            row = ''
          }
          row += char
        }
      }
    }
    lines.push(row)
  }
  return lines
}

function codeMeasure(style) {
  measure ||= document.createElement('canvas').getContext('2d')
  measure.font = style.size + 'px monospace'
  return measure.measureText('0').width
}
function expandTabs(line, offset = 0) {
  return line.replace(/\t/g, (_, index) => {
    const spaces = 4 - ((index + offset) % 4)
    offset += spaces - 1
    return ' '.repeat(spaces)
  })
}
export function fitText(o) {
  const style = typography(o)
  if (o.language) return fitCode(o, style)
  const lines = layout({ ...o, w: Infinity }, style)
  let width = style.size
  for (const line of lines) {
    const metric = measure.measureText(line)
    width = Math.max(width, metric.width, metric.actualBoundingBoxLeft + metric.actualBoundingBoxRight)
  }
  const content = Math.ceil(lines.length * style.size * style.lineHeight)
  const w = Math.ceil(width + 2 * style.padding + 3)
  if (o.type === 'note') {
    const base = content + style.padding
    const reserve = Math.max(12, foldSize({ w, h: base / (1 - 0.16) }))
    return { w, h: Math.ceil(base + reserve) }
  }
  const h = content + 2 * style.padding
  if (o.type !== 'shape' || !o.w || !o.h) return { w, h }
  // Keep the center, aspect ratio, rotation and connector references intact.
  const a = w / o.w,
    b = h / o.h
  const scale =
    { ellipse: Math.hypot(a, b), diamond: a + b, triangle: 2 * a + b, star: 3 * Math.max(a, b) }[o.shape] ||
    Math.max(a, b)
  return { w: o.w * scale, h: o.h * scale, x: o.x + (o.w * (1 - scale)) / 2, y: o.y + (o.h * (1 - scale)) / 2 }
}
function fitCode(o, style) {
  const unit = codeMeasure(style)
  const lines = o.text.split('\n')
  let width = unit
  for (const line of lines) {
    const expanded = expandTabs(line)
    width = Math.max(width, measure.measureText(expanded).width, unit * expanded.length)
  }
  return {
    w: Math.ceil(width + 2 * style.padding + 2),
    h: Math.ceil(lines.length * style.size * style.lineHeight + 2 * style.padding),
  }
}
function codeRows(o, style) {
  const columns = Math.max(1, Math.floor((o.w - 2 * style.padding) / codeMeasure(style)))
  const rows = [],
    marked = new Set(o.marks)
  codeLines(o.text, codeLanguage(o)).forEach((tokens, index) => {
    let row,
      offset = 0
    const start = () => {
      row = { marked: marked.has(index), runs: [] }
      rows.push(row)
      offset = 0
    }
    start()
    for (const { value, color } of tokens) {
      let text = expandTabs(value, offset)
      while (text) {
        if (offset === columns) start()
        const part = text.slice(0, columns - offset)
        row.runs.push({ text: part, color })
        text = text.slice(part.length)
        offset += part.length
      }
    }
  })
  return rows
}
function codeLettering(o, style) {
  const { x, y, w: width, h: height } = o
  const group = svg('svg', { x, y, width, height, overflow: 'hidden', 'data-lettering': o.id || '' })
  const step = style.size * style.lineHeight
  group.append(svg('rect', { width, height, rx: 8, fill: codeBackground }))
  codeRows(o, style).forEach((row, i) => {
    const top = style.padding + i * step
    if (row.marked)
      group.append(
        svg('rect', { x: 4, y: top, width: Math.max(0, width - 8), height: step, rx: 3, fill: lineHighlight }),
      )
    const line = svg('text', {
      x: style.padding,
      y: top + step / 2 + style.size * 0.33,
      'font-size': style.size,
      'font-family': 'monospace',
      'xml:space': 'preserve',
    })
    line.style.whiteSpace = 'pre'
    for (const run of row.runs) {
      const span = svg('tspan', { fill: run.color })
      span.textContent = run.text
      line.append(span)
    }
    group.append(line)
  })
  return group
}
// Draw inside the box so its handles, crop, and connector anchors stay on the outer edge.
function textBorder(o) {
  const width = o.type === 'text' ? Math.min(o.borderWidth || 0, o.w / 2, o.h / 2) : 0
  return { width, stroke: color(o.borderColor) || '#222523' }
}
export function lettering(o) {
  const group = textLettering(o)
  const { width, stroke } = textBorder(o)
  if (width > 0) {
    const inset = width / 2
    group.append(
      svg('rect', {
        x: (o.language ? 0 : o.x) + inset,
        y: (o.language ? 0 : o.y) + inset,
        width: o.w - width,
        height: o.h - width,
        rx: o.language ? 8 - inset : 0,
        fill: 'none',
        stroke,
        'stroke-width': width,
        'stroke-linecap': 'round',
        'stroke-dasharray': strokePattern(o.borderDash, width),
        'data-text-border': '',
      }),
    )
  }
  return group
}
function textLettering(o) {
  const style = typography(o)
  if (o.language) return codeLettering(o, style)
  const group = svg('g', { 'data-lettering': o.id || '' })
  if (o.type === 'text' && color(o.fill))
    group.append(svg('rect', { x: o.x, y: o.y, width: o.w, height: o.h, fill: o.fill }))
  const frame = svg('svg', { x: o.x, y: o.y, width: o.w, height: o.h, overflow: 'hidden' })
  const lines = layout(o, style)
  const x = style.align === 'center' ? o.w / 2 : style.align === 'right' ? o.w - style.padding : style.padding
  const step = style.size * style.lineHeight
  const top = o.type === 'shape' ? Math.max(0, (o.h - lines.length * step) / 2) : style.padding
  const text = svg('text', {
    'font-family': style.font,
    'font-size': style.size,
    'font-weight': o.bold ? 'bold' : 'normal',
    'font-style': o.italic ? 'italic' : 'normal',
    'text-decoration': style.decoration,
    fill: style.textColor,
    'text-anchor': { left: 'start', center: 'middle', right: 'end' }[style.align],
    'xml:space': 'preserve',
  })
  lines.forEach((line, i) => {
    const span = svg('tspan', { x, y: top + (i + 0.5) * step + style.size * 0.33 })
    span.textContent = line
    text.append(span)
  })
  frame.append(text)
  group.append(frame)
  return group
}

function element(tag, className) {
  const node = document.createElement(tag)
  if (className) node.className = className
  return node
}

function label(node, name) {
  node.setAttribute('aria-label', name)
  node.title = name
  return node
}

function button(title, caption, act) {
  const node = label(element('button'), title)
  node.type = 'button'
  node.textContent = caption
  node.onclick = act
  return node
}

function select(title, choices, value, change) {
  const node = label(element('select'), title)
  for (const [key, caption] of choices) node.add(new Option(caption, key))
  node.value = String(value)
  node.onchange = () => change(node.value)
  return node
}

function picker(title, type, value, change) {
  const input = label(element('input'), title)
  input.type = type
  input.value = value
  input.onchange = () => change(input.value)
  return input
}

function iconButton(title, icon, action) {
  const b = button(title, '', action)
  const graphic = createElement(icon)
  graphic.setAttribute('aria-hidden', 'true')
  b.append(graphic)
  return b
}
export function formatBar(o, update, editorActions, section = 'all') {
  const bar = element('div', 'wb-format')
  bar.setAttribute('role', 'group')
  label(bar, t('Text formatting', 'Formato del texto'))
  const style = typography(o)
  const patch = (key, value) => update({ [key]: value })
  if (section !== 'paragraph') {
    const preset = select(
      t('Text preset', 'Estilo de texto'),
      [
        ['', t('Style', 'Estilo')],
        ['plain', t('Plain', 'Normal')],
        ['heading', t('Heading', 'Título')],
        ['label', t('Label', 'Etiqueta')],
        ...(o.type === 'text' || editorActions?.text ? [['code', t('Code', 'Código')]] : []),
      ],
      o.language ? 'code' : '',
      (value) => {
        if (!value) return
        if (value === 'code') {
          update({
            language: 'auto',
            font: 'monospace',
            size: 16,
            lineHeight: 1.5,
            list: 'none',
            align: 'left',
            bold: false,
            italic: false,
            underline: false,
            strike: false,
          })
          return
        }
        update({
          ...(o.language ? { language: '', marks: [] } : {}),
          font: 'system-ui',
          size: { plain: 20, heading: 32, label: 14 }[value],
          bold: value !== 'plain',
          italic: false,
          underline: false,
          strike: false,
          lineHeight: 0,
          list: 'none',
        })
        preset.value = ''
      },
    )
    const size = picker(t('Font size', 'Tamaño de letra'), 'number', style.size, (value) => {
      if (value && size.validity.valid) patch('size', +value)
      else size.value = style.size
    })
    size.min = 6
    size.max = 240
    size.step = 0.5
    if (o.language) {
      const lang = codeLanguage(o)
      bar.append(preset)
      if (section === 'all') bar.append(size)
      if (editorActions) {
        if (lang === 'JSON')
          bar.append(iconButton(t('Format JSON', 'Formatear JSON'), Braces, editorActions.format))
        bar.append(
          iconButton(t('Toggle line highlight', 'Marcar o desmarcar líneas'), Highlighter, editorActions.mark),
          iconButton(t('Fit code to content', 'Ajustar código al contenido'), WandSparkles, editorActions.fit),
        )
      }
      return bar
    }
    bar.append(
      preset,
      select(
        t('Font', 'Fuente'),
        fonts.map((f) => [f, f === 'system-ui' ? t('System', 'Sistema') : f]),
        style.font,
        (v) => patch('font', v),
      ),
    )
    if (section === 'all')
      bar.append(
        size,
        picker(t('Text color', 'Color de texto'), 'color', style.textColor, (v) => patch('textColor', v)),
      )
    for (const [key, title, caption] of [
      ['bold', t('Bold', 'Negrita'), 'B'],
      ['italic', t('Italic', 'Cursiva'), 'I'],
      ['underline', t('Underline', 'Subrayado'), 'U'],
      ['strike', t('Strikethrough', 'Tachado'), 'S'],
    ]) {
      const b = button(title, caption, () => {
        const on = b.getAttribute('aria-pressed') !== 'true'
        b.setAttribute('aria-pressed', String(on))
        patch(key, on)
      })
      b.dataset.format = key
      b.setAttribute('aria-pressed', String(Boolean(o[key])))
      bar.append(b)
    }
  }
  if (section === 'font') return bar
  for (const [key, title, choices] of [
    [
      'align',
      t('Alignment', 'Alineación'),
      [
        ['left', t('Left', 'Izquierda'), AlignLeft],
        ['center', t('Center', 'Centro'), AlignCenter],
        ['right', t('Right', 'Derecha'), AlignRight],
      ],
    ],
    [
      'list',
      t('List', 'Lista'),
      [
        ['bullet', t('Bullets', 'Viñetas'), List],
        ['number', t('Numbered', 'Numerada'), ListOrdered],
      ],
    ],
  ]) {
    const group = label(element('div', 'wb-text-group'), title)
    group.setAttribute('role', 'group')
    for (const [value, name, icon] of choices) {
      const b = iconButton(name, icon, () => {
        const selected = key === 'list' && b.ariaPressed === 'true' ? 'none' : value
        for (const sibling of group.children)
          sibling.setAttribute('aria-pressed', String(sibling === b && selected === value))
        patch(key, selected)
      })
      b.setAttribute('aria-pressed', String((key === 'align' ? style.align : o.list) === value))
      group.append(segment(b, key))
    }
    bar.append(group)
  }
  if (editorActions)
    bar.append(iconButton(t('Fit to content', 'Ajustar al contenido'), WandSparkles, editorActions.fit))
  const heights = [...new Set([0, 1, 1.25, 1.5, 2, o.lineHeight || 0])].sort((a, b) => a - b)
  bar.append(
    select(
      t('Line height', 'Interlineado'),
      heights.map((n) => [n, n ? n + '×' : t('Auto height', 'Interl. auto')]),
      o.lineHeight || 0,
      (v) => patch('lineHeight', +v),
    ),
  )
  if (section === 'all' && (o.type === 'text' || o.type === 'note')) {
    const bg = t('Background color', 'Color de fondo')
    const swatch = picker(bg, 'color', color(o.fill) || '#faf9f5', (v) => patch('fill', v))
    const field = element('label', 'wb-format-fill')
    field.textContent = t('Fill', 'Fondo')
    field.append(swatch)
    if (o.type === 'text') {
      const transparent = button(t('Remove background', 'Quitar fondo'), '', () => patch('fill', 'none'))
      transparent.className = 'transparent'
      transparent.setAttribute('aria-pressed', String(!color(o.fill)))
      bar.append(transparent)
    }
    bar.append(field)
  }
  return bar
}

export function edit(o, viewport, commit, cancel, previewObject, paper = '#ffffff') {
  const draft = { ...o }
  const field = element('textarea', 'wb-write-field')
  label(field, t('Edit text', 'Editar texto'))
  if (o.type === 'shape') field.classList.add('wb-edit-shape')
  else field.placeholder = t('Type here', 'Escribe aquí')
  field.maxLength = 100000
  field.value = o.text || ''
  const dock = element('div', 'wb-write-dock')
  if (o.type === 'shape') dock.classList.add('wb-shape-dock')
  const preview = element('pre', 'wb-code-preview')
  preview.setAttribute('aria-hidden', 'true')
  const message = element('span', 'wb-code-error')
  message.setAttribute('role', 'alert')
  function syncScroll() {
    preview.scrollTop = field.scrollTop
    preview.scrollLeft = field.scrollLeft
  }
  field.onscroll = syncScroll
  function paintCode() {
    field.classList.toggle('wb-code-input', !!draft.language)
    field.wrap = draft.language ? 'off' : 'soft'
    preview.hidden = !draft.language
    if (!draft.language) return
    preview.dataset.language = codeLanguage(draft)
    preview.style.cssText = field.style.cssText
    preview.style.backgroundColor = codeBackground
    preview.style.color = '#edf4fa'
    const marks = new Set(draft.marks)
    const lines = codeLines(field.value, preview.dataset.language).map((tokens, index) => {
      const line = element('span')
      if (marks.has(index)) line.style.backgroundColor = lineHighlight
      for (const token of tokens) {
        const part = element('span')
        part.style.color = token.color
        part.textContent = token.value
        line.append(part)
      }
      if (!line.childNodes.length) line.textContent = ' '
      return line
    })
    preview.replaceChildren(...lines)
    syncScroll()
  }
  let previousSize, cancelFit, visibleBox
  const editorActions = {
    fit() {
      const from = visibleBox || { ...draft }
      cancelFit?.()
      if (previousSize) {
        Object.assign(draft, previousSize)
        previousSize = null
      } else {
        previousSize = { x: draft.x, y: draft.y, w: draft.w, h: draft.h }
        Object.assign(draft, fitText(draft))
      }
      const frame = (box) => {
        visibleBox = box
        if (draft.type === 'note' || draft.type === 'shape') previewObject?.(box)
        position(box)
      }
      cancelFit = glideFit(
        dock,
        from,
        { ...draft },
        () => {
          frame(draft)
          placeBar(dock, field.getBoundingClientRect())
        },
        frame,
      )
      field.focus()
    },
    text: o.type === 'text',
    mark() {
      draft.marks = toggleLines(field.value, draft.marks, field.selectionStart, field.selectionEnd)
      field.focus()
      paintCode()
    },
    format() {
      try {
        const result = formatJSON(field.value, draft.marks)
        previousSize = null
        Object.assign(draft, result)
        field.value = result.text
        message.textContent = ''
        position()
      } catch {
        message.textContent = 'No se pudo formatear. Revisa el JSON o su tamaño. Se conservó el original.'
      }
      field.focus()
    },
  }
  if (o.type === 'note') field.classList.add('wb-edit-note')
  let bar,
    done = false,
    composing = false
  field.spellcheck = false
  field.setAttribute('autocorrect', 'off')
  function clean() {
    done = true
    cancelFit?.()
    document.removeEventListener('pointerdown', outside, true)
    window.removeEventListener('resize', position)
    preview.remove()
    field.remove()
    dock.remove()
  }
  function finish(save) {
    if (done || composing) return
    draft.text = field.value
    if (save && ['text', 'note'].includes(draft.type)) {
      const style = typography(draft)
      const content =
        (draft.language ? codeRows(draft, style) : layout(draft, style)).length * style.size * style.lineHeight
      draft.h = Math.max(draft.h, Math.ceil(content + style.padding + style.bottom))
    }
    clean()
    if (save) commit(draft)
    else cancel()
  }
  function outside(e) {
    if (dock.contains(e.target) || e.target === field) return
    const canvas = e.target.closest('#surface')
    if (canvas) {
      e.preventDefault()
      e.stopPropagation()
    }
    finish(true)
    canvas?.focus({ preventScroll: true })
  }
  function position(frame) {
    const animating = frame?.type === draft.type
    const box = animating ? frame : draft
    if (!animating) {
      cancelFit?.()
      visibleBox = null
      if (cancelFit && (draft.type === 'note' || draft.type === 'shape')) previewObject?.(draft)
      cancelFit = null
    }
    const s = typography(box),
      z = viewport.zoom
    const left = viewport.x + box.x * z,
      top = viewport.y + box.y * z
    const padding = s.padding * z
    const vertical =
      box.type === 'shape'
        ? Math.max(0, ((box.h - layout(box, s).length * s.size * s.lineHeight) * z) / 2)
        : padding
    const note = box.type === 'note'
    const bottom = note ? s.bottom * z : 0
    const shape = box.type === 'shape'
    const background = shape ? textPaper(box, paper) : note ? color(box.fill) || '#faf9f5' : '#faf9f5'
    const border = textBorder(box)
    const pattern = { dash: 'dashed', dot: 'dotted' }[box.borderDash]
    const thickness = border.width * z
    const foreground = shape && contrast(s.textColor, background) < 4.5 ? opposite(background) : s.textColor
    Object.assign(field.style, {
      left: left + 'px',
      top: top + 'px',
      width: Math.max(1, box.w * z) + 'px',
      height: Math.max(1, box.h * z - bottom) + 'px',
      transformOrigin: 'center ' + (box.h * z) / 2 + 'px',
      fontFamily: s.font,
      fontSize: s.size * z + 'px',
      fontWeight: box.bold ? 'bold' : 'normal',
      fontStyle: box.italic ? 'italic' : 'normal',
      textAlign: s.align,
      lineHeight: String(s.lineHeight),
      textDecoration: s.decoration,
      color: foreground,
      padding: vertical + 'px ' + padding + 'px ' + (note ? 0 : padding) + 'px',
      backgroundColor: shape
        ? 'transparent'
        : contrast(s.textColor, background) >= 4.5
          ? note
            ? 'transparent'
            : background
          : opposite(s.textColor),
      boxShadow: border.width && !pattern ? `inset 0 0 0 ${thickness}px ${border.stroke}` : '',
      outline: border.width ? (pattern ? `${thickness}px ${pattern} ${border.stroke}` : 'none') : '',
      outlineOffset: border.width && pattern ? -thickness + 'px' : '',
      caretColor: foreground,
      transform: 'rotate(' + (box.angle || 0) + 'deg)',
    })
    if (animating) {
      if (box.language) {
        for (const prop of ['left', 'top', 'width', 'height', 'transformOrigin'])
          preview.style[prop] = field.style[prop]
        syncScroll()
      }
    } else {
      paintCode()
      placeBar(dock, field.getBoundingClientRect())
    }
  }
  function controls() {
    dock.classList.toggle('wb-code-dock', !!draft.language)
    if (draft.type === 'note') previewObject?.(draft)
    const next = formatBar(
      draft,
      (patch) => {
        message.textContent = ''
        previousSize = null
        if (patch.language && !draft.language) {
          draft.w = Math.max(draft.w, Math.min(360, innerWidth - 32) / viewport.zoom)
          draft.h = Math.max(draft.h, Math.min(156, innerHeight / 2) / viewport.zoom)
        }
        const transition = barMotion(dock)
        Object.assign(draft, patch)
        controls()
        position()
        transition?.()
        field.focus()
      },
      editorActions,
    )
    if (bar) bar.replaceWith(next)
    else dock.prepend(next)
    bar = next
  }
  dock.append(message)
  addPanelGrip(dock)
  controls()
  document.body.append(preview, field, dock)
  field.oninput = () => {
    message.textContent = ''
    previousSize = null
    const previousLanguage = codeLanguage(draft)
    if (draft.language) draft.marks = shiftMarks(draft.text || '', field.value, draft.marks)
    draft.text = field.value
    if (previousLanguage !== codeLanguage(draft)) controls()
    position()
  }
  field.oncompositionstart = () => {
    composing = true
  }
  field.oncompositionend = () => {
    composing = false
  }
  function keys(e) {
    e.stopPropagation()
    if (e.isComposing || composing) return
    if ((e.metaKey || e.ctrlKey) && !e.shiftKey && e.key.toLowerCase() === 'z') {
      e.preventDefault()
      finish(false)
      return
    }
    if (e.key === 'Escape' || ((e.metaKey || e.ctrlKey) && e.key === 'Enter')) {
      e.preventDefault()
      finish(true)
    }
    if (e.target !== field || !(e.ctrlKey || e.metaKey)) return
    const prop = { b: 'bold', i: 'italic', u: 'underline' }[e.key.toLowerCase()]
    if (prop) {
      e.preventDefault()
      draft[prop] = !draft[prop]
      controls()
      position()
    }
  }
  field.onkeydown = dock.onkeydown = keys
  field.onkeyup = dock.onkeyup = (e) => e.stopPropagation()
  field.onwheel = dock.onwheel = (e) => e.stopPropagation()
  position()
  document.addEventListener('pointerdown', outside, true)
  window.addEventListener('resize', position)
  field.focus({ preventScroll: true })
  field.setSelectionRange(field.value.length, field.value.length)
  return clean
}
