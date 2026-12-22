import { fitScale } from "./drawing";
import type { Box } from "./types";

/** What Copy, Save and Share accept (`MAX_BASE64_ASSET_LEN` in `whiteboard_ops.rs`), before base64. */
const MAX_PNG_BYTES = 18 * 1024 * 1024;

/**
 * Composites a captured desktop PNG underneath a transparent overlay PNG
 * at exact pixel alignment (zero duplicated ink, zero UI chrome). A display too large
 * for one picture, in pixels or in bytes, gives a smaller one.
 */
export async function compositeDesktopAndMarks(
  desktopPng: Uint8Array,
  marksPng: Uint8Array | null,
  source: Box,
  frame: Box & { angle?: number },
  clip: { x: number; y: number; width: number; height: number } | null,
): Promise<Uint8Array> {
  const desktopBitmap = await createImageBitmap(new Blob([desktopPng.slice()], { type: "image/png" }));
  const canvas = document.createElement("canvas");
  let marksBitmap: ImageBitmap | null = null;
  try {
    const target = frame.angle ? frame : source;
    if (marksPng) marksBitmap = await createImageBitmap(new Blob([marksPng.slice()], { type: "image/png" }));
    let scale = fitScale(target, desktopBitmap.width / source.w);
    for (;;) {
      const width = Math.max(1, Math.round(target.w * scale));
      const height = Math.max(1, Math.round(target.h * scale));
      canvas.width = width;
      canvas.height = height;
      const ctx = canvas.getContext("2d");
      if (!ctx) throw new Error("canvasUnavailable");
      // Work in display points. Only the selection frame fits in the output bitmap,
      // even when the native capture was clipped at the edge of the display.
      ctx.translate(width / 2, height / 2);
      ctx.scale(width / target.w, height / target.h);
      if (frame.angle) ctx.rotate((-frame.angle * Math.PI) / 180);
      ctx.translate(-target.x - target.w / 2, -target.y - target.h / 2);
      ctx.drawImage(desktopBitmap, source.x, source.y, source.w, source.h);
      if (marksBitmap) {
        if (clip) {
          ctx.beginPath();
          ctx.rect(clip.x, clip.y, clip.width, clip.height);
          ctx.clip();
        }
        ctx.drawImage(marksBitmap, source.x, source.y, source.w, source.h);
      }
      const blob = await new Promise<Blob>((resolve, reject) =>
        canvas.toBlob(res => (res ? resolve(res) : reject(new Error("pngEncodeFailed"))), "image/png"),
      );
      if (blob.size <= MAX_PNG_BYTES) return new Uint8Array(await blob.arrayBuffer());
      scale *= 0.95 * Math.sqrt(MAX_PNG_BYTES / blob.size);
    }
  } finally {
    desktopBitmap.close();
    marksBitmap?.close();
  }
}
