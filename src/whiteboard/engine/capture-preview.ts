/**
 * CSP-safe PNG capture preview dialog matching `docs/design/whiteboard/design/capture.png`.
 * Renders raw PNG bytes directly into a `<canvas>` via `createImageBitmap`
 * (zero `data:` or `blob:` image URLs), informs the user that explicit PNG
 * exports are unencrypted copies, and offers Cancel, Share, Copy, and Save as….
 */
import { Camera, Copy, Download, Monitor, Share2, ShieldCheck, X, createElement } from "lucide";
import { desktop } from "../../bridge/desktop";
import { swap } from "../../ui/motion";
import { tr } from "../words";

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
  heading.append(createElement(Camera), document.createTextNode(options.title ?? tr("wbAreaCapture")));

  const closeBtn = document.createElement("button");
  closeBtn.type = "button";
  closeBtn.className = "wb-capture-icon-btn";
  closeBtn.setAttribute("aria-label", tr("close"));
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
  notice.textContent = tr("wbPngUnencrypted");

  const status = document.createElement("p");
  status.className = "wb-capture-status";
  status.setAttribute("role", "status");

  const footer = document.createElement("div");
  footer.className = "wb-capture-footer wb-capture-footer-split";

  let busy = false;

  const cancelBtn = document.createElement("button");
  cancelBtn.type = "button";
  cancelBtn.className = "wb-capture-btn wb-capture-ghost";
  cancelBtn.append(createElement(X), document.createTextNode(tr("cancel")));
  cancelBtn.onclick = () => dismissCaptureDialog(dialog);

  const shareBtn = document.createElement("button");
  shareBtn.type = "button";
  shareBtn.className = "wb-capture-btn";
  shareBtn.append(createElement(Share2), document.createTextNode(tr("wbShare")));
  const share = async () => {
    if (busy) return;
    busy = true;
    shareBtn.disabled = true;
    status.textContent = "";
    try {
      await desktop.shareWhiteboardImage(uint8ToBase64(options.pngBytes));
    } catch (err) {
      if (err === "sharePending") {
        status.textContent = tr("wbSharePending");
      } else if (!(err instanceof DOMException && err.name === "AbortError")) {
        status.textContent = tr("wbShareFailed");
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
  copyBtn.append(createElement(Copy), document.createTextNode(tr("copy")));
  copyBtn.onclick = async () => {
    if (busy) return;
    busy = true;
    copyBtn.disabled = true;
    try {
      await options.onCopy(options.pngBytes);
      status.textContent = tr("wbImageCopied");
    } catch {
      status.textContent = tr("wbImageCopyFailed");
    } finally {
      busy = false;
      copyBtn.disabled = false;
    }
  };

  const saveBtn = document.createElement("button");
  saveBtn.type = "button";
  saveBtn.className = "wb-capture-btn wb-capture-primary";
  saveBtn.append(createElement(Download), document.createTextNode(tr("wbSaveAs")));
  saveBtn.onclick = async () => {
    if (busy) return;
    busy = true;
    saveBtn.disabled = true;
    try {
      const saved = await options.onSave(options.pngBytes, options.suggestedName);
      status.textContent = saved
        ? tr("wbPngSaved")
        : tr("wbPngSaveCanceled");
    } catch {
      status.textContent = tr("wbPngSaveFailed");
    } finally {
      busy = false;
      saveBtn.disabled = false;
    }
  };

  footer.append(cancelBtn, ...(desktop.sharesPictures ? [shareBtn] : []), copyBtn, saveBtn);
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

/**
 * Says why the camera reads the screen and what macOS shows next. Resolves true when the person asks for the access.
 * The system question comes only from this button.
 */
export function askScreenRecording(signal: AbortSignal): Promise<boolean> {
  if (signal.aborted) return Promise.resolve(false);
  const dialog = document.createElement("dialog");
  dialog.className = "wb-capture-dialog";
  let go = false;

  const header = document.createElement("div");
  header.className = "wb-capture-header";
  const heading = document.createElement("h2");
  heading.id = "wb-access-title";
  heading.append(createElement(Monitor), document.createTextNode(tr("permMirrorScreenTitle")));
  const closeBtn = document.createElement("button");
  closeBtn.type = "button";
  closeBtn.className = "wb-capture-icon-btn";
  closeBtn.setAttribute("aria-label", tr("close"));
  closeBtn.append(createElement(X));
  closeBtn.onclick = () => dismissCaptureDialog(dialog);
  header.append(heading, closeBtn);

  const texts = (["wbCaptureAccessWhy", "permScreenNext"] as const).map(key => {
    const text = document.createElement("p");
    text.className = "wb-capture-notice";
    text.textContent = tr(key);
    return text;
  });

  const footer = document.createElement("div");
  footer.className = "wb-capture-footer";
  const requestBtn = document.createElement("button");
  requestBtn.type = "button";
  requestBtn.className = "wb-capture-btn wb-capture-primary";
  requestBtn.append(createElement(ShieldCheck), document.createTextNode(tr("permissionRequest")));
  requestBtn.onclick = () => {
    go = true;
    dismissCaptureDialog(dialog);
  };
  footer.append(requestBtn);

  dialog.setAttribute("aria-labelledby", heading.id);
  dialog.append(header, ...texts, footer);
  const cancel = () => dialog.close();
  signal.addEventListener("abort", cancel);
  dialog.addEventListener("cancel", event => {
    event.preventDefault();
    dismissCaptureDialog(dialog);
  });
  dialog.addEventListener("keydown", event => event.stopPropagation());
  document.body.append(dialog);
  dialog.showModal();
  requestBtn.focus();
  return new Promise(resolve => dialog.addEventListener("close", () => {
    signal.removeEventListener("abort", cancel);
    dialog.remove();
    resolve(go && !signal.aborted);
  }, { once: true }));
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
