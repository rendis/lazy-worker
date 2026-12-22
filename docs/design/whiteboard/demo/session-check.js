// Run twice in separate WebKit processes, using the same disposable data store.
export async function sessionCheck(reopen) {
  const $ = (s) => document.querySelector(s)
  const click = (selector) => {
    const target = $(selector)
    if (!target) throw Error(selector)
    target.click()
  }
  const tool = (k) => click('#tools [data-command=' + k + ']')
  const quick = (name) => click('#quick [aria-label="' + name + '"]')
  const wait = async (selector) => {
    const deadline = performance.now() + 3000
    while (!$(selector) && performance.now() < deadline) await new Promise(requestAnimationFrame)
    if (!$(selector)) throw Error('Missing ' + selector)
  }
  const source = '{\n\t"title": "a  b",\n\n  "active": true\n}'
  const surface = $('#surface')
  const key = (key, target = surface, metaKey = false) =>
    target.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, metaKey }))
  const mark = () => click('[aria-label="Marcar o desmarcar líneas"]')
  const format = () => click('[aria-label="Formatear JSON"]')
  const pressed = (name) => {
    if (!$('#quick [aria-label="' + name + '"][aria-pressed=true]')) throw Error('Expected ' + name)
  }
  if (!reopen) {
    pressed('Pluma')
    pressed('Reconocer formas al mantener pulsado')
    if (!$('#quick [data-picker=swatches]').title.includes('#d52e36')) throw Error('default red pen')
    tool('select')
    pressed('Lazo rectangular')
    quick('Lazo libre')
    tool('shape')
    pressed('Rectángulo')
    if ($('#quick [aria-label="Ajustar a figuras"]')) throw Error('manual shape alignment')
    quick('Redondeado')
    tool('arrow')
    pressed('Recta')
    if ($('#quick [aria-label="Anclar a figuras al dibujar"], #quick [aria-label="Desaparecer tras 3 s"]'))
      throw Error('obsolete arrow controls')
    quick('Curva')
    tool('pan')
    pressed('Desplazar y seleccionar')
    tool('laser')
    pressed('Línea temporal')
    pressed('Estela al mantener pulsado')
    quick('Duración')
    const duration = $('#options input[type=range]')
    if (duration.valueAsNumber !== 1.5) throw Error('default duration')
    duration.value = '2.35'
    duration.dispatchEvent(new Event('change'))
    quick('Duración')
    tool('pen')
    click('#history [data-command=paper]')
    click('#options [aria-label=Negro]')
    click('#options [aria-label=Cuadrícula]')
    tool('elements')
    await wait('[aria-label=Sol]')
    click('[aria-label=Sol]')
    tool('elements')
    const height = $('.wx-dialog').offsetHeight
    for (const i of [2, 3, 1, 2]) {
      click('.wx-tabs button:nth-child(' + i + ')')
      if ($('.wx-dialog').offsetHeight !== height) throw Error('gallery jumped')
    }
    const grid = $('.wx-grid')
    grid.scrollTop = grid.scrollHeight
    if (
      grid.scrollTop === 0 ||
      grid.scrollWidth > grid.clientWidth ||
      $('.wx-dialog').getBoundingClientRect().right - grid.getBoundingClientRect().right > 6
    )
      throw Error('emoji scrolling or spacing')
    grid.scrollTop = 0
    click('.wx-emoji')
    key('ArrowRight')
    tool('text')
    quick('Borde de texto')
    const border = $('#options input[type=range]')
    if (border.valueAsNumber !== 0) throw Error('default border')
    border.value = '2'
    border.dispatchEvent(new Event('input'))
    border.dispatchEvent(new Event('change'))
    click('#options [aria-label="#1674ce"]')
    quick('Borde de texto')
    for (const k of ['F6', ' ', 'ArrowRight', ' ']) key(k)
    const field = $('.wb-write-field')
    if (!field) throw Error('No keyboard text field')
    if (!field.style.boxShadow.includes('2px')) throw Error('missing editor border')
    const style = $('[aria-label="Estilo de texto"]')
    style.value = 'code'
    style.dispatchEvent(new Event('change'))
    const write = (text) => {
      field.value = text
      field.dispatchEvent(new Event('input'))
    }
    const language = () => $('.wb-code-preview').dataset.language
    if ($('[aria-label="Lenguaje"]')) throw Error('unexpected selector')
    write('package main\nfunc main() {\n\tfmt.Println("Hola")\n}')
    if (language() !== 'Go' || $('[aria-label="Formatear JSON"]')) throw Error('Go detection')
    write('something + other')
    if (language() || $('.wb-code-preview').textContent !== field.value) throw Error('unknown source')
    write('{"oops":}')
    format()
    if (field.value !== '{"oops":}' || !$('.wb-code-error').textContent) throw Error('Invalid JSON modified')
    write('{\n"title":"a  b",\n"active":true}')
    if (language() !== 'JSON') throw Error('JSON detection')
    field.setSelectionRange(3, 3)
    mark()
    format()
    if (field.value !== '{\n  "title": "a  b",\n  "active": true\n}') throw Error('format JSON')
    write(source)
    if (!$('.wb-code-preview > span:nth-child(2)').style.backgroundColor) throw Error('lost mark')
    const fit = async () => {
      click('[aria-label="Ajustar código al contenido"]')
      await new Promise((r) => setTimeout(r, 340))
      await new Promise(requestAnimationFrame)
    }
    const initial = field.offsetWidth
    await fit()
    if (field.offsetWidth >= initial || field.value !== source || field.style.fontSize !== '16px')
      throw Error(
        'editor fit ' +
          JSON.stringify([
            initial,
            field.offsetWidth,
            field.style.fontSize,
            field.value === source,
            document.hasFocus(),
          ]),
      )
    await fit()
    if (field.offsetWidth !== initial) throw Error('restore editor size')
    key('Enter', field, true)
    const block = () => $('#surface [data-lettering]')
    click('#context [data-picker=text-border]')
    for (const label of ['Discontinuo', 'Continuo', 'Punteado']) {
      click('#options [aria-label="' + label + '"]')
      if (!$('#options [aria-label="' + label + '"][aria-pressed=true]')) throw Error('border picker ' + label)
    }
    click('#context [data-picker=text-border]')
    const before = block().getBoundingClientRect()
    await fit()
    const fitted = block().getBoundingClientRect()
    if (
      fitted.width >= before.width ||
      fitted.height !== 144 ||
      block().querySelector('text').getAttribute('font-size') !== '16'
    )
      throw Error('block fit ' + JSON.stringify([before, fitted, document.hasFocus()]))
    for (const line of block().querySelectorAll('text'))
      if (line.getComputedTextLength() > fitted.width - 22) throw Error('line clipped')
    key('z', surface, true)
    if (block().getBoundingClientRect().width !== before.width) throw Error('undo fit')
    tool('eraser')
    pressed('Parcial')
    pressed('Tamaño 1')
    quick('Trazo completo')
    quick('Tamaño 2')
    for (const i of [1, 2, 3]) {
      quick('Tamaño ' + i)
      quick('Tamaño ' + i)
      const slider = $('#options input[type=range]')
      slider.value = 11 * i
      slider.dispatchEvent(new Event('change'))
      quick('Tamaño ' + i)
    }
    tool('pan')
    quick('Solo desplazar')
    tool('laser')
    quick('Estela al mantener pulsado')
    tool('pen')
    click('#quick .recognize')
    quick('Resaltador')
    quick('Grosor')
    click('#options [aria-label="Grosor 30 px"]')
    quick('Trazo recto')
    quick('Color')
    click('#options [aria-label="Elegir color"]')
    const custom = $('#options .color-row input:last-child')
    custom.value = '#8356de'
    custom.dispatchEvent(new Event('change'))
    click('#options [aria-label="Quitar #88cdff"]')
    click('#options [aria-label="Fijar en Resaltador"]')
    click('#document [data-command=save]')
    $('.wb-files label input').value = 'QA ' + 'a'.repeat(115)
    click('.wb-files-primary')
    await wait('body:not(:has(.wb-files))')
    await new Promise((resolve) => setTimeout(resolve, 500))
  } else {
    await wait('#tools [data-command=highlight][aria-pressed=true]')
    await wait('#quick [aria-label="Trazo recto"][aria-pressed=true]')
    quick('Grosor')
    await wait('#options [aria-label="Grosor 30 px"][aria-pressed=true]')
    quick('Color')
    if ($('#options .swatch').ariaLabel !== '#8356de' || !$('#options .swatch').classList.contains('chosen'))
      throw Error('missing pin')
    click('#options [aria-label="Elegir color"]')
    click('#options [aria-label=Recientes]')
    await wait('#options .chosen[aria-label="#8356de"]')
    click('#history [data-command=paper]')
    await wait('#options [aria-label=Negro][aria-pressed=true]')
    await wait('#options [aria-label=Cuadrícula][aria-pressed=true]')
    tool('elements')
    click('.wx-tabs button:last-child')
    await wait('.wx-grid .wx-tile')
    if (
      ![...document.querySelectorAll('.wx-tile')].some((tile) => tile.textContent === 'Sol') ||
      $('.wx-tile').textContent !== '😀'
    )
      throw Error('missing sticker or emoji')
    click('.wx-heading button')
    click('#document [data-command=open]')
    await wait('.wb-files li button')
    const remove = $('.wb-files li button:last-child')
    const name = $('.wb-files li span').textContent
    if (
      !name.startsWith('QA ') ||
      remove.getAttribute('aria-label') !== 'Eliminar ' + name ||
      remove.textContent ||
      !remove.querySelector('svg')
    )
      throw Error('recent item actions')
    if ($('.wb-files ul').scrollWidth > $('.wb-files ul').clientWidth) throw Error('recent item overflow')
    remove.click()
    if (!$('.wb-files-confirm strong').textContent.includes(name)) throw Error('missing deletion target')
    click('.wb-files-confirm button:last-child')
    click('.wb-files li button')
    await wait('#surface [data-object] image')
    if ($('#surface [data-object] > text')?.textContent !== '😀') throw Error('Lost emoji')
    const border = $('#surface [data-text-border]')
    if (border?.getAttribute('stroke') !== '#1674ce' || border.getAttribute('stroke-width') !== '2')
      throw Error('saved code border')
    if (border.getAttribute('stroke-dasharray') !== '0.01 4.8') throw Error('lost dotted border')
    const box = $('#surface [data-lettering]').getBoundingClientRect()
    surface.dispatchEvent(
      new MouseEvent('contextmenu', {
        clientX: box.right - 10,
        clientY: box.top + 12,
        bubbles: true,
        cancelable: true,
      }),
    )
    click('#options [data-command=label]')
    const field = $('.wb-write-field')
    if (field.style.outlineStyle !== 'dotted') throw Error('border during code edit')
    if (field.value !== source || !$('.wb-code-preview > span:nth-child(2)').style.backgroundColor)
      throw Error('code or marks changed on reopen')
    field.setSelectionRange(4, 4)
    mark()
    if ($('.wb-code-preview > span:nth-child(2)').style.backgroundColor || field.value !== source)
      throw Error('unmark')
    key('Enter', field, true)
    tool('text')
    quick('Borde de texto')
    if ($('#options input[type=range]').valueAsNumber !== 2 || $('#options input[type=color]').value !== '#1674ce')
      throw Error('text border preference')
    quick('Borde de texto')
    tool('select')
    pressed('Lazo libre')
    tool('shape')
    pressed('Redondeado')
    tool('arrow')
    pressed('Curva')
    tool('eraser')
    pressed('Trazo completo')
    if ($('#quick .eraser-size[aria-pressed=true]').ariaLabel !== 'Tamaño 3') throw Error('lost active preset')
    for (const i of [1, 2, 3]) {
      quick('Tamaño ' + i)
      quick('Tamaño ' + i)
      if ($('#options input[type=range]').valueAsNumber !== 11 * i) throw Error('lost eraser size')
      quick('Tamaño ' + i)
    }
    tool('pan')
    if ($('#quick [aria-label="Desplazar y seleccionar"]').getAttribute('aria-pressed') !== 'false')
      throw Error('lost hand preference')
    tool('laser')
    quick('Duración')
    if ($('#options input[type=range]').valueAsNumber !== 2.35) throw Error('lost laser duration')
    quick('Duración')
    if ($('#quick [aria-label="Estela al mantener pulsado"]').getAttribute('aria-pressed') !== 'false')
      throw Error('lost laser preference')
    key('p')
    if ($('#quick .recognize').getAttribute('aria-pressed') !== 'false') throw Error('lost recognition preference')
  }
  return true
}
