/**
 * CSP-safe media display for Whiteboard images.
 * Built-in stickers (`sticker:<id>`) render as crisp inline SVG elements.
 * External/imported images load through `'self'` or `board-asset://` URIs
 * (never `data:` URIs, honoring Lazy Worker's strict CSP).
 */

const ALLOWED_MEDIA_URI = /^(?:board-asset:\/\/|asset:\/\/|\/(?![\/\\])|\.{1,2}\/)/;

export function isAllowedMediaSrc(src: string): boolean {
  // URL parsing strips tabs and newlines, which can turn a path into a network URL.
  if (/[\t\r\n]/.test(src)) return false;
  return (typeof location !== "undefined" && location.protocol === "http:" && src.startsWith(`blob:${location.origin}/`)) || src.startsWith("sticker:") || ALLOWED_MEDIA_URI.test(src);
}

// Match BoardStore::import_lwboard before allocating either bytes or a base64 copy.
export async function readBoardFile(file: Blob): Promise<Uint8Array> {
  if (!file.size || file.size > 32 * 1024 * 1024) throw new Error("whiteboardInvalidImport");
  return new Uint8Array(await file.arrayBuffer());
}

export function boardImportMessage(t: (en: string, es: string) => string): string {
  return t("Choose a valid .lwboard file up to 32 MB.", "Elige un archivo .lwboard válido de hasta 32 MB.");
}

/** Scale both axes together, including very narrow selection captures. */
export function imageInsertSize(width: number, height: number) {
  const scale = Math.min(360 / Math.max(width, height), Math.max(1, 36 / Math.min(width, height)));
  return { w: width * scale, h: height * scale };
}

const motion = typeof window === "undefined" ? undefined : window.matchMedia?.("(prefers-reduced-motion: reduce)");
type MediaNode = SVGImageElement | HTMLImageElement;
const originals = new WeakMap<MediaNode, string>();

motion?.addEventListener("change", () => {
  document.querySelectorAll<MediaNode>(".wb-animated").forEach(node => {
    const src = originals.get(node);
    if (src) showMedia(node, src, true);
  });
});

// Only the browser preview uses object URLs. Cache the still across canvas redraws.
const previewStills = new Map<string, Promise<Blob>>();
async function previewStill(src: string): Promise<Blob> {
  const image = new Image();
  image.src = src;
  await image.decode();
  const canvas = document.createElement("canvas");
  canvas.width = image.naturalWidth;
  canvas.height = image.naturalHeight;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("canvasUnavailable");
  ctx.drawImage(image, 0, 0);
  return new Promise((resolve, reject) =>
    canvas.toBlob(blob => blob ? resolve(blob) : reject(new Error("pngEncodeFailed"))),
  );
}

export function showMedia(node: MediaNode, src: string, animated = false): void {
  if (!isAllowedMediaSrc(src)) {
    node.setAttribute("opacity", "0.5");
    return;
  }
  const attr = node.namespaceURI === "http://www.w3.org/2000/svg" ? "href" : "src";
  if (animated) {
    node.classList.add("wb-animated");
    originals.set(node, src);
    if (motion?.matches && src.startsWith("blob:")) {
      const still = previewStills.get(src) ?? previewStill(src);
      previewStills.set(src, still);
      if (previewStills.size > 3) previewStills.delete(previewStills.keys().next().value!);
      void still.then(blob => {
        if (!motion.matches || originals.get(node) !== src) return;
        const uri = URL.createObjectURL(blob);
        const release = () => URL.revokeObjectURL(uri);
        node.addEventListener("load", release, { once: true });
        node.addEventListener("error", release, { once: true });
        node.setAttribute(attr, uri);
      }).catch(() => previewStills.delete(src));
      return;
    }
    if (motion?.matches && src.startsWith("board-asset://")) {
      src += src.includes("?") ? "&still=1" : "?still=1";
    }
  }
  node.setAttribute(attr, src);
}
