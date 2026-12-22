import { groupCommand } from './selection.js'
import { handwriting } from './handwriting.js'
const titles = {
  pen: 'Pluma',
  pencil: 'Lápiz',
  highlight: 'Resaltador',
  tape: 'Cinta',
  shape: 'Figura',
  arrow: 'Flecha',
  text: 'Texto',
  note: 'Nota',
  image: 'Imagen',
  emoji: 'Emoji',
}

const editable = ['shape', 'text', 'note']

export function contextActions(items) {
  if (!items.length) return [['paste']]
  const single = items.length === 1 ? items[0] : null
  const locked = items.some((o) => o.locked)
  if (locked) return [['lock'], ['copy', 'duplicate', 'paste'], ['capture', 'create']]

  const primary = []
  if (handwriting(items)) primary.push('transcribe')
  if (single && editable.includes(single.type)) primary.push('label')
  if (single?.type === 'tape') primary.push('reveal')
  const styled = items.some((o) => !['image', 'emoji'].includes(o.type))
  if (styled) primary.push('style')
  const grouping = groupCommand(items)
  if (grouping) primary.push(grouping)
  primary.push('position')
  if (
    single &&
    (['pen', 'pencil', 'note'].includes(single.type) || (single.type === 'shape' && single.rawPoints?.length))
  )
    primary.push('convert')

  const clipboard = ['cut', 'copy', 'duplicate', 'paste']
  if (styled) clipboard.push('apply')
  return [primary, clipboard, ['front', 'backward', 'back', 'lock'], ['capture', 'create'], ['delete']]
}

function navigate(event) {
  const buttons = [...event.currentTarget.querySelectorAll('button:enabled')]
  const index = buttons.indexOf(event.target)
  const last = buttons.length - 1
  const next = {
    ArrowDown: index === last ? 0 : index + 1,
    ArrowUp: index <= 0 ? last : index - 1,
    Home: 0,
    End: last,
  }
  if (!Object.hasOwn(next, event.key)) return
  event.preventDefault()
  event.stopPropagation()
  buttons[next[event.key]].focus()
}

export function renderContextMenu(menu, items, btn, perform) {
  const first = items[0]
  const title = !items.length ? 'Pizarra' : items.length === 1 ? titles[first.type] : items.length + ' objetos'
  const labels = {
    reveal: first?.revealed ? 'Cubrir con cinta' : 'Revelar contenido',
    label: first?.type === 'shape' && !first.text ? 'Añadir texto' : 'Editar texto',
    style:
      items.length > 1
        ? 'Recolorear'
        : { shape: 'Editar figura', arrow: 'Editar flecha' }[first?.type] || 'Estilo',
    convert:
      first?.type === 'note'
        ? 'Convertir en texto'
        : first?.type === 'shape'
          ? 'Volver a trazo'
          : 'Convertir en figura',
  }
  const aliases = { reveal: 'tape' }
  const list = document.createElement('div')
  list.className = 'object-menu'
  list.setAttribute('role', 'group')
  list.setAttribute('aria-label', title)
  list.onkeydown = navigate
  const heading = document.createElement('h3')
  heading.textContent = title
  list.append(heading)
  for (const [index, group] of contextActions(items).entries()) {
    if (index) list.append(document.createElement('hr'))
    for (const id of group) {
      const button = btn(aliases[id] || id, true)
      if (aliases[id]) {
        button.dataset.command = id
        button.onclick = () => perform(id)
        button.querySelector('kbd')?.remove()
      }
      if (labels[id]) {
        button.setAttribute('aria-label', labels[id])
        button.title = labels[id]
        for (const child of button.childNodes)
          if (child.nodeType === Node.TEXT_NODE) child.textContent = labels[id]
      }
      list.append(button)
    }
  }
  menu.append(list)
  menu.scrollTop = 0
  list.querySelector('button:enabled')?.focus({ preventScroll: true })
}
