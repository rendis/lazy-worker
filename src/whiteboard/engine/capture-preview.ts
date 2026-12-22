/**
 * CSP-safe PNG capture preview dialog matching `docs/design/whiteboard/design/capture.png`.
 * Renders raw PNG bytes directly into a `<canvas>` via `createImageBitmap`
 * (zero `data:` or `blob:` image URLs), informs the user that explicit PNG
 * exports are unencrypted copies, and offers Cancel, Share, Copy, and Save as….
 */
import { Camera, Copy, Download, Share2, X, createElement } from "lucide";
import { desktop } from "../../bridge/desktop";
import type { Box } from "./types";
import { swap } from "../../ui/motion";

const t = (en: string, es: string): string => (document.documentElement.lang?.startsWith("es") ? es : en);

export type CapturePreviewOptions = {
  pngBytes: Uint8Array;
  signal?: AbortSignal;
  title?: string;
  suggestedName: string;
  onCopy: (pngBytes: Uint8Array) => Promise<void>;
  onSave: (pngBytes: Uint8Array, suggestedName: string) => Promise<boolean>;
};

/** User-initiated dismissal can fade. Session protection must still close immediately. */
export function dismissCaptureDialog(dialog: HTMLDialogElement, after?: () => void): void {
  if (dialog.inert || !dialog.open) return;
  dialog.inert = true;
  swap([], [dialog], () => {
    if (!dialog.open) return;
    dialog.close();
    after?.();
  });
}

let previewRequest = 0;
let activeDialog: HTMLDialogElement | null = null;

export async function openCapturePreview(options: CapturePreviewOptions): Promise<void> {
  if (options.signal?.aborted) return;
  const request = ++previewRequest;
  if (activeDialog) {
    activeDialog.close();
    activeDialog.remove();
    activeDialog = null;
  }

  const dialog = document.createElement("dialog");
  dialog.className = "wb-capture-dialog";

  const header = document.createElement("div");
  header.className = "wb-capture-header";
  const heading = document.createElement("h2");
  heading.append(createElement(Camera), document.createTextNode(options.title ?? t("Area capture", "Captura del área")));

  const closeBtn = document.createElement("button");
  closeBtn.type = "button";
  closeBtn.className = "wb-capture-icon-btn";
  closeBtn.setAttribute("aria-label", t("Close", "Cerrar"));
  closeBtn.append(createElement(X));
  closeBtn.onclick = () => dismissCaptureDialog(dialog);
  header.append(heading, closeBtn);

  const frame = document.createElement("div");
  frame.className = "wb-capture-frame";
  const canvas = document.createElement("canvas");
  canvas.className = "wb-capture-canvas";
  const blob = new Blob([options.pngBytes.slice()], { type: "image/png" });
  const bitmap = await createImageBitmap(blob);
  // A slower decode must never cover a newer selection with a stale preview.
  if (request !== previewRequest || options.signal?.aborted) {
    bitmap.close();
    return;
  }
  canvas.width = bitmap.width;
  canvas.height = bitmap.height;
  canvas.getContext("2d")?.drawImage(bitmap, 0, 0);
  bitmap.close();
  activeDialog = dialog;
  frame.append(canvas);

  const notice = document.createElement("p");
  notice.className = "wb-capture-notice";
  notice.textContent = t(
    "Saved PNG files are unencrypted copies stored outside Lazy Worker.",
    "Los archivos PNG guardados son copias sin cifrar fuera de Lazy Worker.",
  );

  const status = document.createElement("p");
  status.className = "wb-capture-status";
  status.setAttribute("role", "status");

  const footer = document.createElement("div");
  footer.className = "wb-capture-footer wb-capture-footer-split";

  let busy = false;

  const cancelBtn = document.createElement("button");
  cancelBtn.type = "button";
  cancelBtn.className = "wb-capture-btn wb-capture-ghost";
  cancelBtn.append(createElement(X), document.createTextNode(t("Cancel", "Cancelar")));
  cancelBtn.onclick = () => dismissCaptureDialog(dialog);

  const shareBtn = document.createElement("button");
  shareBtn.type = "button";
  shareBtn.className = "wb-capture-btn";
  shareBtn.append(createElement(Share2), document.createTextNode(t("Share", "Compartir")));
  const share = async () => {
    if (busy) return;
    busy = true;
    shareBtn.disabled = true;
    status.textContent = "";
    try {
      await desktop.shareWhiteboardImage(uint8ToBase64(options.pngBytes));
    } catch (err) {
      if (err === "sharePending") {
        status.textContent = t("Close the open share menu first.", "Cierra primero el menú de compartir.");
      } else if (!(err instanceof DOMException && err.name === "AbortError")) {
        status.textContent = t("Could not open sharing. Try copying the image.", "No se pudo abrir Compartir. Prueba a copiar la imagen.");
      }
    } finally {
      busy = false;
      shareBtn.disabled = false;
    }
  };
  // AppKit presents its picker on mouse-down. Keyboard activation only dispatches click.
  const nativePicker = desktop.currentWindowLabel() !== "preview";
  shareBtn.onmousedown = event => {
    if (nativePicker && event.button === 0 && !event.ctrlKey) void share();
  };
  shareBtn.onclick = event => {
    if (!nativePicker || event.detail === 0) void share();
  };

  const copyBtn = document.createElement("button");
  copyBtn.type = "button";
  copyBtn.className = "wb-capture-btn";
  copyBtn.append(createElement(Copy), document.createTextNode(t("Copy", "Copiar")));
  copyBtn.onclick = async () => {
    if (busy) return;
    busy = true;
    copyBtn.disabled = true;
    try {
      await options.onCopy(options.pngBytes);
      status.textContent = t("Copied to clipboard.", "Copiado al portapapeles.");
    } catch {
      status.textContent = t("Could not copy image.", "No se pudo copiar la imagen.");
    } finally {
      busy = false;
      copyBtn.disabled = false;
    }
  };

  const saveBtn = document.createElement("button");
  saveBtn.type = "button";
  saveBtn.className = "wb-capture-btn wb-capture-primary";
  saveBtn.append(createElement(Download), document.createTextNode(t("Save as…", "Guardar como…")));
  saveBtn.onclick = async () => {
    if (busy) return;
    busy = true;
    saveBtn.disabled = true;
    try {
      const saved = await options.onSave(options.pngBytes, options.suggestedName);
      status.textContent = saved
        ? t("PNG saved.", "PNG guardado.")
        : t("Save canceled.", "Guardado cancelado.");
    } catch {
      status.textContent = t("Could not save PNG.", "No se pudo guardar el PNG.");
    } finally {
      busy = false;
      saveBtn.disabled = false;
    }
  };

  footer.append(cancelBtn, shareBtn, copyBtn, saveBtn);
  dialog.append(header, frame, notice, status, footer);
  const cancel = () => dialog.close();
  options.signal?.addEventListener("abort", cancel);
  dialog.addEventListener("close", () => {
    options.signal?.removeEventListener("abort", cancel);
    dialog.remove();
    if (activeDialog === dialog) activeDialog = null;
  });
  dialog.addEventListener("cancel", event => {
    event.preventDefault();
    dismissCaptureDialog(dialog);
  });
  dialog.addEventListener("keydown", ev => ev.stopPropagation());
  dialog.tabIndex = -1;
  document.body.append(dialog);
  dialog.showModal();
  dialog.focus({ preventScroll: true });
  if (options.signal) await new Promise<void>(resolve => dialog.addEventListener("close", () => resolve(), { once: true }));
}

export function uint8ToBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

export function base64ToUint8(base64: string): Uint8Array {
  const binary = atob(base64);
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) out[i] = binary.charCodeAt(i);
  return out;
}

/**
 * Composites a captured desktop PNG underneath a transparent overlay PNG
 * at exact pixel alignment (zero duplicated ink, zero UI chrome).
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
    const width = Math.round(target.w * desktopBitmap.width / source.w);
    const height = Math.round(target.h * desktopBitmap.height / source.h);
    if (!(width > 0 && height > 0) || width * height > 16_000_000 || Math.max(width, height) > 8192) {
      throw new Error("exportRegionTooLarge");
    }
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
    if (marksPng) {
      marksBitmap = await createImageBitmap(new Blob([marksPng.slice()], { type: "image/png" }));
      if (clip) {
        ctx.beginPath();
        ctx.rect(clip.x, clip.y, clip.width, clip.height);
        ctx.clip();
      }
      ctx.drawImage(marksBitmap, source.x, source.y, source.w, source.h);
    }
  } finally {
    desktopBitmap.close();
    marksBitmap?.close();
  }
  const blob = await new Promise<Blob>((resolve, reject) =>
    canvas.toBlob(res => (res ? resolve(res) : reject(new Error("pngEncodeFailed"))), "image/png"),
  );
  return new Uint8Array(await blob.arrayBuffer());
}
