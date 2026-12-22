const motion = matchMedia('(prefers-reduced-motion: reduce)')
const mediaSources = new WeakMap()
const stills = new Map()

async function firstFrame(src) {
  const image = new Image()
  image.src = src
  await image.decode()
  const canvas = document.createElement('canvas')
  canvas.width = image.naturalWidth
  canvas.height = image.naturalHeight
  canvas.getContext('2d').drawImage(image, 0, 0)
  return canvas.toDataURL()
}

export async function showMedia(node, src, forceStill = false) {
  const attr = node.namespaceURI === 'http://www.w3.org/2000/svg' ? 'href' : 'src'
  node.setAttribute(attr, src)
  if (!src.startsWith('data:image/gif;')) return
  node.classList.add('wx-animated')
  mediaSources.set(node, src)
  if (motion.matches || forceStill) {
    if (!stills.has(src)) {
      if (stills.size >= 3) stills.delete(stills.keys().next().value)
      stills.set(src, firstFrame(src))
    }
    const still = await stills.get(src)
    if ((forceStill || motion.matches) && mediaSources.get(node) === src) node.setAttribute(attr, still)
  }
}

motion.addEventListener('change', () => {
  for (const node of document.querySelectorAll('.wx-animated')) {
    const src = mediaSources.get(node)
    if (src) showMedia(node, src).catch(() => {})
  }
})
