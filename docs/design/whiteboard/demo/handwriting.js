import { bounds } from './selection.js'

export function handwriting(items) {
  return items.length > 0 && items.every((o) => !o.locked && ['pen', 'pencil'].includes(o.type))
}

// Normalize only the selected centerlines. Leave paper, colors and other objects out.
export async function recognizeText(items, signal) {
  if (!handwriting(items)) throw Error('Selecciona trazos de pluma o lápiz')
  if (location.hostname !== '127.0.0.1' || location.protocol !== 'http:')
    throw Error('El reconocimiento requiere la demo local en 127.0.0.1')
  const box = bounds(items)
  const canvas = document.createElement('canvas')
  // Keep letter height near 64 px. Oversized glyphs give poor segmentation.
  const heights = items.map((o) => bounds([o]).h).sort((a, b) => a - b)
  const letterHeight = Math.max(1, heights[Math.floor(heights.length * 0.8)])
  const scale = Math.min(4, 1900 / box.w, 900 / box.h, 64 / letterHeight)
  const w = (canvas.width = Math.ceil(box.w * scale) + 48)
  const h = (canvas.height = Math.ceil(box.h * scale) + 48)
  const ctx = canvas.getContext('2d')
  ctx.fillStyle = 'white'
  ctx.fillRect(0, 0, w, h)
  ctx.lineJoin = ctx.lineCap = 'round'
  ctx.lineWidth = Math.max(2, Math.min(10, letterHeight * scale * 0.08))
  for (const o of items) {
    ctx.beginPath()
    const x = (v) => (v - box.x) * scale + 24,
      y = (v) => (v - box.y) * scale + 24
    ctx.moveTo(x(o.points[0][0]), y(o.points[0][1]))
    for (const [px, py] of o.points) ctx.lineTo(x(px), y(py))
    ctx.stroke()
  }
  const rgba = ctx.getImageData(0, 0, w, h).data
  const pixels = new Uint8Array(w * h)
  for (let i = 0; i < pixels.length; i++) pixels[i] = rgba[4 * i]
  const response = await fetch('/__ink-text', {
    method: 'POST',
    signal,
    mode: 'same-origin',
    redirect: 'error',
    credentials: 'omit',
    headers: { 'Content-Type': 'application/octet-stream', 'X-Ink-Width': String(w), 'X-Ink-Height': String(h) },
    body: pixels,
  })
  if (!response.ok || !response.headers.get('content-type')?.startsWith('text/plain'))
    throw Error('El reconocimiento local no está disponible')
  return (await response.text()).trim()
}
