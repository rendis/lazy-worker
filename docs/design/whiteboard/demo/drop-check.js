// Run on a disposable board before the engine tests replace the DOM.
export async function checkDrop() {
  const root = document.querySelector('#surface')
  const images = () => [...root.querySelectorAll('[data-object] image')]
  const before = images().length
  const canvas = document.createElement('canvas')
  canvas.width = 80
  canvas.height = 36
  canvas.getContext('2d').fillRect(0, 0, 80, 36)
  const blob = await new Promise((resolve) => canvas.toBlob(resolve))
  const dataTransfer = new DataTransfer()
  dataTransfer.items.add(new File([blob], 'photo.png', { type: 'image/png' }))
  function drop(target, dataTransfer) {
    const event = new DragEvent('drop', {
      dataTransfer,
      bubbles: true,
      cancelable: true,
      clientX: 220,
      clientY: 175,
    })
    if (target.dispatchEvent(event)) throw Error('drop allowed navigation')
  }
  const url = new DataTransfer()
  url.setData('text/uri-list', 'https://example.invalid/test.png')
  drop(root, url)
  drop(document.body, dataTransfer)
  const dialog = document.createElement('dialog')
  document.body.append(dialog)
  dialog.showModal()
  drop(root, dataTransfer)
  dialog.close()
  dialog.remove()
  document.querySelector('#zoom [aria-label="Acercar"]').click()
  drop(root, dataTransfer)
  const deadline = performance.now() + 2000
  while (images().length === before && performance.now() < deadline) await new Promise(requestAnimationFrame)
  if (images().length !== before + 1) throw Error('expected exactly one dropped file')
  const image = images().at(-1)
  const r = image.getBoundingClientRect()
  if (Math.abs(r.x + r.width / 2 - 220) > 0.1 || Math.abs(r.y + r.height / 2 - 175) > 0.1)
    throw Error('drop misplaced after zoom')
  if (image.getAttribute('href') !== canvas.toDataURL()) throw Error('dropped PNG changed')
  document.querySelector('#history [data-command="undo"]').click()
  if (images().length !== before) throw Error('drop undo')
  document.querySelector('#zoom [aria-label="Alejar"]').click()
  return true
}
