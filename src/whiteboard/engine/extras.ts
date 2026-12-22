/**
 * Elements gallery (Stickers, Emojis, Recent, GIF/Image import), Create Element modal,
 * clipboard/drag-drop image helpers, and interactive canvas Ruler with edge snapping.
 *
 * Faithful TypeScript port of `docs/design/whiteboard/demo/extras.js` adapted to:
 * - Lazy Worker's strict CSP (zero `data:image` URIs: built-in stickers render as crisp SVG
 *   and imported image bytes are stored via `storeImageBytes` -> `board-asset://`).
 * - Bilingual EN + ES labels following the host document language.
 * - `hideNow` from `src/ui/motion.ts` and `iconField` from `src/ui/ui.ts`.
 */
import {
  ArrowRight,
  Clipboard,
  History,
  Image as ImageIcon,
  Layers,
  Link2,
  Move,
  MoveHorizontal,
  Plus,
  RotateCw,
  Smile,
  Sticker,
  Upload,
  X,
  createElement,
} from "lucide";
import { hideNow } from "../../ui/motion";
import { iconField } from "../../ui/ui";
import { segment } from "./bar-motion";
import { world } from "./drawing";
import type { Editor } from "./editor";
import { CURATED_EMOJIS, emojis } from "./emoji";
import { boardImportMessage, imageInsertSize, isAllowedMediaSrc, readBoardFile, showMedia } from "./media";
import { readPreferences, savePreferences } from "./preferences";
import { showDegrees, signedDegrees } from "./rotation";
import { BUILTIN_STICKERS, STICKER_PREFIX, lookupSticker, renderStickerSvg } from "./stickers";
import type { BoardObject, Point2 } from "./types";

export type RulerGuide = (point: Point2) => Point2;

type LucideNode = Parameters<typeof createElement>[0];

const SAVED_ELEMENTS_KEY = "lw-whiteboard.elements.v1";
const MAX_MEDIA_BYTES = 8 * 1024 * 1024;
const ALLOWED_MIMES = /^image\/(png|jpeg|webp|gif)$/;

const t = (en: string, es: string): string => (document.documentElement.lang?.startsWith("es") ? es : en);

export type SavedElementEntry = {
  name: string;
  glyph?: string;
  src?: string;
  w?: number;
  h?: number;
  animated?: boolean;
  objects?: BoardObject[];
};

export type GalleryStore = {
  read(): Promise<string | null>;
  write(json: string): Promise<void>;
  migrateLegacy: boolean;
};

export type ExtrasApi = {
  gallery: ReturnType<typeof createGallery>;
  toast: (message: string) => void;
  zoom: () => number;
  selection: () => BoardObject[];
  insertGroup: (objects: BoardObject[]) => void;
  insertEmoji: (glyphs: string[], location?: Point2) => void;
  insertImage: (src: string, w: number, h: number, location?: Point2, animated?: boolean) => void;
  fetchImage?: (url: string) => Promise<Blob>;
  storeImageBytes?: (bytes: Uint8Array, mime: string) => Promise<{ uri: string; id: string; mime: string } | null>;
  importLwboardBytes?: (bytes: Uint8Array) => Promise<void>;
  onRulerChanged?: () => void;
};

type RulerState = {
  node: HTMLDivElement;
  reset: HTMLButtonElement;
  x: number;
  y: number;
  width: number;
  angle: number;
  frame: number;
  cleanup: () => void;
};


let activeModal: HTMLDialogElement | null = null;
let activeRuler: RulerState | null = null;

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className?: string,
  content?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (content !== undefined) node.textContent = content;
  return node;
}

function makeButton(
  label: string,
  action: (() => void) | null,
  iconDef?: LucideNode,
  onlyIcon = false,
): HTMLButtonElement {
  const node = el("button", "wx-button");
  node.type = "button";
  if (iconDef) {
    const glyph = createElement(iconDef);
    glyph.setAttribute("aria-hidden", "true");
    node.append(glyph);
  }
  if (onlyIcon) {
    node.setAttribute("aria-label", label);
    node.title = label;
  } else {
    node.append(document.createTextNode(label));
  }
  if (action) node.onclick = action;
  return node;
}

function inside(rect: DOMRect, event: MouseEvent): boolean {
  return (
    event.clientX >= rect.left &&
    event.clientX <= rect.right &&
    event.clientY >= rect.top &&
    event.clientY <= rect.bottom
  );
}

function openDialog(title: string, iconDef: LucideNode): HTMLDialogElement {
  if (activeModal) {
    activeModal.close();
    activeModal.remove();
  }
  const panel = el("dialog", "wx-dialog");
  activeModal = panel;
  const top = el("div", "wx-heading");
  const heading = el("h2", "", title);
  const iconEl = createElement(iconDef);
  iconEl.setAttribute("aria-hidden", "true");
  heading.prepend(iconEl);
  heading.id = "wx-dialog-title";
  panel.setAttribute("aria-labelledby", heading.id);
  top.append(
    heading,
    makeButton(t("Close", "Cerrar"), () => panel.close(), X, true),
  );
  panel.append(top);
  panel.addEventListener("close", () => {
    panel.remove();
    if (activeModal === panel) activeModal = null;
  });
  panel.addEventListener("keydown", event => event.stopPropagation());
  panel.addEventListener("click", event => {
    if (event.target === panel && !inside(panel.getBoundingClientRect(), event)) panel.close();
  });
  document.body.append(panel);
  panel.showModal();
  return panel;
}

function stickerEntries(): SavedElementEntry[] {
  return BUILTIN_STICKERS.map(st => ({
    name: t(st.en, st.es),
    src: `${STICKER_PREFIX}${st.id}`,
    w: 112,
    h: 112,
  }));
}

function recentStorage(write?: SavedElementEntry[]): Promise<unknown> {
  if (typeof indexedDB === "undefined") return Promise.resolve([]);
  return new Promise((resolve, reject) => {
    const req = indexedDB.open("lw-board-recent-elements", 1);
    req.onupgradeneeded = () => {
      if (!req.result.objectStoreNames.contains("entries")) {
        req.result.createObjectStore("entries");
      }
    };
    req.onerror = () => reject(req.error);
    req.onsuccess = () => {
      const db = req.result;
      const tx = db.transaction("entries", write ? "readwrite" : "readonly");
      const store = tx.objectStore("entries");
      const operation = write ? store.put(write, "recent") : store.get("recent");
      tx.oncomplete = () => resolve(operation.result);
      tx.onabort = () => reject(tx.error);
      db.close();
    };
  });
}

function isSafeEntry(entry: unknown): entry is SavedElementEntry {
  if (!entry || typeof entry !== "object") return false;
  const candidate = entry as SavedElementEntry;
  if (typeof candidate.name !== "string" || candidate.name.length > 512) return false;
  if (candidate.glyph) return typeof candidate.glyph === "string" && emojis(candidate.glyph)[0] === candidate.glyph;
  if (!candidate.src) return Array.isArray(candidate.objects) && candidate.objects.length > 0;
  return (
    isAllowedMediaSrc(candidate.src) &&
    typeof candidate.w === "number" &&
    typeof candidate.h === "number" &&
    Number.isFinite(candidate.w) &&
    Number.isFinite(candidate.h) &&
    candidate.w > 0 &&
    candidate.w <= 8192 &&
    candidate.h > 0 &&
    candidate.h <= 8192
  );
}

// Each surface owns its shelf. Screen intentionally has no storage adapter.
export function createGallery(store?: GalleryStore) {
  const recent: SavedElementEntry[] = [];
  const saved: SavedElementEntry[] = [];
  let ready: Promise<void> | undefined;
  let writes = Promise.resolve();

  async function load() {
    if (!store) return;
    const raw = await store.read();
    if (raw !== null) {
      const data = JSON.parse(raw);
      if (data.version !== 1 || !Array.isArray(data.saved) || !Array.isArray(data.recent)) throw new Error("invalidGallery");
      saved.push(...data.saved.filter(isSafeEntry));
      recent.push(...data.recent.filter(isSafeEntry));
      return;
    }
    if (!store.migrateLegacy) return;
    const legacy = localStorage.getItem(SAVED_ELEMENTS_KEY);
    const oldSaved = JSON.parse(legacy ?? "[]");
    const oldRecent = (await recentStorage()) ?? [];
    if (!Array.isArray(oldSaved) || !Array.isArray(oldRecent)) throw new Error("invalidGallery");
    if (!oldSaved.length && !oldRecent.length) return;
    const json = JSON.stringify({ version: 1, saved: oldSaved, recent: oldRecent });
    await store.write(json);
    if (await store.read() !== json) throw new Error("galleryMigrationFailed");
    saved.push(...oldSaved.filter(isSafeEntry));
    recent.push(...oldRecent.filter(isSafeEntry));
    if (legacy !== null && legacy === localStorage.getItem(SAVED_ELEMENTS_KEY)) localStorage.removeItem(SAVED_ELEMENTS_KEY);
    if (oldRecent.length) await recentStorage([]).catch(() => {});
  }

  function open() {
    return ready ??= load().catch(error => {
      ready = undefined;
      throw error;
    });
  }

  function remember(entry: SavedElementEntry, save = false) {
    const task = writes.then(async () => {
      await open();
      const next = [entry, ...recent.filter(item => !(item === entry ||
        (entry.glyph && entry.glyph === item.glyph) ||
        (entry.src && entry.src === item.src) ||
        (entry.objects && item.objects && entry.name === item.name)))].slice(0, 12);
      const library = save ? [entry, ...saved].slice(0, 40) : saved;
      if (store) await store.write(JSON.stringify({ version: 1, saved: library, recent: next }));
      if (save) saved.splice(0, saved.length, ...library);
      recent.splice(0, recent.length, ...next);
    });
    writes = task.catch(() => {});
    return task;
  }
  return { open, remember, recent, saved };
}

function galleryError(api: ExtrasApi) {
  api.toast(t("Could not update elements", "No se pudieron actualizar los elementos"));
}

function placeElement(api: ExtrasApi, entry: SavedElementEntry): void {
  if (entry.glyph) {
    api.insertEmoji([entry.glyph]);
  } else if (entry.objects?.length) {
    api.insertGroup(structuredClone(entry.objects));
  } else if (entry.src) {
    api.insertImage(entry.src, entry.w ?? 112, entry.h ?? 112, undefined, entry.animated);
  }
  void api.gallery.remember(entry).catch(() => galleryError(api));
}

// DataTransfer files are only readable while the paste event is dispatching.
export function pastedFiles(data: DataTransfer): File[] {
  if (data.files.length) return Array.from(data.files);
  return Array.from(data.items)
    .filter(item => item.kind === "file")
    .map(item => item.getAsFile())
    .filter((file): file is File => Boolean(file));
}

const directURL = (text: string): string | undefined =>
  /^https?:\/\/\S+$/i.test(text.trim()) ? text.trim() : undefined;

export function pastedImage(data: DataTransfer, files: File[]): File | string | undefined {
  return (
    files.find(file => file.type.startsWith("image/")) ??
    directURL(data.getData("text/plain")) ??
    directURL(data.getData("text/uri-list"))
  );
}

export async function readClipboard(): Promise<{ image?: Blob | string; text?: string }> {
  const items = await navigator.clipboard.read();
  for (const item of items) {
    const type = item.types.find(mime => ALLOWED_MIMES.test(mime));
    if (type) return { image: await item.getType(type) };
  }
  if (items.some(item => item.types.some(type => type.startsWith("image/")))) {
    throw new Error(t("Unsupported image format.", "Formato de imagen no compatible."));
  }
  for (const item of items) {
    if (item.types.includes("text/plain")) {
      const text = await (await item.getType("text/plain")).text();
      return { text, image: directURL(text) };
    }
  }
  return {};
}

async function fetchImageBlob(text: string): Promise<Blob> {
  let url: URL | null = null;
  try {
    url = new URL(text);
  } catch {
    url = null;
  }
  if (!url || !directURL(text) || url.username || url.password) {
    throw new Error(
      t("Use a direct http or https URL without credentials.", "Usa una URL directa http o https sin credenciales."),
    );
  }
  const controller = new AbortController();
  const timer = window.setTimeout(() => controller.abort(), 15_000);
  try {
    const response = await fetch(url, {
      credentials: "omit",
      referrerPolicy: "no-referrer",
      signal: controller.signal,
    });
    if (!response.ok) {
      throw new Error(
        t(
          `Server returned HTTP ${response.status}. Try a local file.`,
          `El servidor respondió con HTTP ${response.status}. Prueba con un archivo local.`,
        ),
      );
    }
    const type = response.headers.get("content-type")?.split(";")[0]?.trim().toLowerCase() ?? "";
    if (!ALLOWED_MIMES.test(type)) {
      throw new Error(
        t(
          "The URL must return a PNG, JPEG, WebP, or GIF image.",
          "La URL debe devolver una imagen PNG, JPEG, WebP o GIF, no una página web.",
        ),
      );
    }
    const reader = response.body?.getReader();
    if (!reader) {
      throw new Error(t("The server did not return an image.", "El servidor no devolvió una imagen."));
    }
    const parts: BlobPart[] = [];
    let bytes = 0;
    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      bytes += value.byteLength;
      if (bytes > MAX_MEDIA_BYTES) {
        throw new Error(t("The image exceeds the 8 MB limit.", "La imagen supera el límite de 8 MB."));
      }
      parts.push(value);
    }
    return new Blob(parts, { type });
  } catch (error) {
    if (controller.signal.aborted) {
      throw new Error(t("Download took longer than 15 seconds.", "La descarga tardó más de 15 segundos."));
    }
    if (error instanceof TypeError) {
      throw new Error(
        t(
          "Could not download the image. Check network or site CORS permissions, or pick a local file.",
          "No se pudo descargar la imagen. Revisa la conexión o los permisos del sitio (CORS). Prueba con un archivo local.",
        ),
      );
    }
    throw error;
  } finally {
    window.clearTimeout(timer);
    controller.abort();
  }
}

async function measureImageBlob(blob: Blob): Promise<{ width: number; height: number }> {
  if (typeof createImageBitmap === "function") {
    const bitmap = await createImageBitmap(blob);
    try {
      return { width: bitmap.width, height: bitmap.height };
    } finally {
      bitmap.close();
    }
  }
  return { width: 320, height: 220 };
}

/**
 * Decodes an image Blob/File or direct URL and stores its bytes through Lazy Worker's
 * encrypted `board-asset://` store (strictly CSP-safe, zero `data:image` URIs).
 */
export async function decodeImage(
  source: Blob | File | string | undefined,
  api: ExtrasApi,
): Promise<{ name: string; src: string; w: number; h: number; animated: boolean } | undefined> {
  if (!source) return undefined;
  if (!api.storeImageBytes) throw new Error(t("Image import unavailable.", "No se pueden insertar imágenes."));
  let blob: Blob;
  try {
    blob = typeof source === "string" ? await (api.fetchImage ?? fetchImageBlob)(source.trim()) : source;
  } catch (error) {
    if (error instanceof Error) throw error;
    if (error === "whiteboardAssetTooLarge") throw new Error(t("The image exceeds 8 MB.", "La imagen supera los 8 MB."));
    throw new Error(t(
      "Use a direct public PNG, JPEG, WebP or GIF link without redirects, or choose a file.",
      "Usa un enlace público directo a PNG, JPEG, WebP o GIF sin redirecciones, o elige un archivo.",
    ));
  }
  if (blob.size > MAX_MEDIA_BYTES) {
    throw new Error(t("The image exceeds the 8 MB limit.", "La imagen supera el límite de 8 MB."));
  }
  if (!ALLOWED_MIMES.test(blob.type)) {
    throw new Error(t("Choose a PNG, JPEG, WebP or GIF.", "Elige un PNG, JPEG, WebP o GIF."));
  }
  const { width, height } = await measureImageBlob(blob).catch(() => {
    throw new Error(t("Could not decode the image. Check the original file.", "No se pudo decodificar la imagen. Comprueba el archivo original."));
  });
  if (!width || !height || width * height > 32_000_000) {
    throw new Error(t("Choose an image up to 32 megapixels.", "Elige una imagen de hasta 32 megapíxeles."));
  }
  const bytes = new Uint8Array(await blob.arrayBuffer());
  const stored = await api.storeImageBytes(bytes, blob.type).catch(error => {
    if (error === "whiteboardScreenFull") {
      throw new Error(t("Screen media is full. Finish this session first.", "No queda espacio para imágenes. Finaliza esta sesión de Pantalla."));
    }
    throw error;
  });
  if (!stored) {
    throw new Error(t("Could not store the image.", "No se pudo guardar la imagen."));
  }
  const fileName = "name" in blob && typeof blob.name === "string" && blob.name ? blob.name : t("Pasted image", "Imagen pegada");
  return {
    name: fileName,
    src: stored.uri,
    ...imageInsertSize(width, height),
    animated: stored.mime === "image/gif",
  };
}

export function bindDrop(editor: Editor, api: ExtrasApi): () => void {
  const busy = () => Boolean(editor.editing || editor.drag || document.querySelector("dialog[open]"));
  const onCanvas = (event: DragEvent) =>
    event.target instanceof Node && editor.root.contains(event.target) && !busy();

  const onDragOver = (event: DragEvent) => {
    if (!event.dataTransfer) return;
    event.preventDefault();
    event.dataTransfer.dropEffect =
      onCanvas(event) && Array.from(event.dataTransfer.types).includes("Files") ? "copy" : "none";
  };

  const onDrop = async (event: DragEvent) => {
    event.preventDefault();
    if (!onCanvas(event)) return;
    const files = event.dataTransfer?.files;
    if (!files?.length) return;
    if (files.length !== 1) {
      api.toast(t("Drop one file at a time", "Arrastra un archivo a la vez"));
      return;
    }
    const file = files[0];
    if (file.name.toLowerCase().endsWith(".lwboard") && api.importLwboardBytes) {
      try {
        await api.importLwboardBytes(await readBoardFile(file));
      } catch {
        api.toast(boardImportMessage(t));
      }
      return;
    }
    const sRect = editor.root.getBoundingClientRect();
    const location = world([event.clientX - sRect.left, event.clientY - sRect.top], editor.v);
    const doc = editor.log;
    try {
      const entry = await decodeImage(file, api);
      if (!entry || doc !== editor.log || busy()) return;
      api.insertImage(entry.src, entry.w, entry.h, location, entry.animated);
      editor.root.focus({ preventScroll: true });
    } catch (error) {
      api.toast(
        error instanceof Error && error.message
          ? error.message
          : t("Could not insert the image.", "No se pudo insertar la imagen."),
      );
    }
  };

  document.addEventListener("dragover", onDragOver);
  document.addEventListener("drop", onDrop);
  return () => {
    document.removeEventListener("dragover", onDragOver);
    document.removeEventListener("drop", onDrop);
  };
}

async function importBlob(blob: Blob | File | string | undefined, api: ExtrasApi, panel: HTMLDialogElement): Promise<void> {
  const entry = await decodeImage(blob, api);
  if (!entry || !panel.open) return;
  if (entry.animated) {
    placeElement(api, entry);
  } else {
    api.insertImage(entry.src, entry.w, entry.h, undefined, false);
  }
  panel.close();
}

function buildImportControls(panel: HTMLDialogElement, api: ExtrasApi, galleryMode: boolean): void {
  const row = el("div", "wx-import");
  if (!galleryMode) panel.classList.add("wx-image-dialog");
  const input = el("input");
  input.type = "file";
  input.accept = galleryMode ? "image/gif" : "image/png,image/jpeg,image/webp,image/gif";
  hideNow(input, true);
  const error = el("p", "wx-error");
  error.setAttribute("role", "alert");

  const report = (cause: unknown) => {
    error.textContent =
      cause instanceof Error && cause.message
        ? cause.message
        : t("Could not insert the image.", "No se pudo insertar la imagen.");
  };

  async function insert(source: Blob | File | string | undefined): Promise<void> {
    if (panel.getAttribute("aria-busy") === "true") return;
    panel.setAttribute("aria-busy", "true");
    error.textContent = "";
    try {
      await importBlob(source, api, panel);
    } catch (cause) {
      report(cause);
    } finally {
      panel.setAttribute("aria-busy", "false");
    }
  }

  input.onchange = () => {
    const file = input.files?.[0];
    input.value = "";
    void insert(file);
  };

  if (api.storeImageBytes || !galleryMode) {
    row.append(
      input,
      makeButton(
        galleryMode ? t("Choose GIF", "Elegir GIF") : t("Choose file", "Elegir archivo"),
        () => input.click(),
        Upload,
      ),
    );
  }

  if (!galleryMode) {
    row.append(
      makeButton(
        t("Paste image", "Pegar imagen"),
        () => {
          void (async () => {
            try {
              const { image } = await readClipboard();
              if (image) {
                await insert(image);
                return;
              }
              report(new Error(t("Copy an image or its direct URL.", "Copia una imagen o su URL directa.")));
            } catch {
              report(new Error(t("Press ⌘V or pick a file.", "Prueba con ⌘V o elige un archivo.")));
            }
          })();
        },
        Clipboard,
      ),
    );
    const submit = makeButton(t("Insert from URL", "Insertar desde URL"), null, ArrowRight, true);
    const linkIcon = createElement(Link2);
    const { field: urlRow, input: url } = iconField({
      type: "url",
      label: t("Direct image or GIF URL", "URL directa de imagen o GIF"),
      icon: linkIcon,
      submit,
      onSubmit(value) {
        void insert(value.trim());
      },
    });
    url.required = true;
    url.title = t(
      "Copy the original GIF address to preserve animation. Max 8 MB.",
      "Para conservar la animación, copia la dirección del GIF original. Máximo 8 MB.",
    );
    row.append(urlRow);
    panel.addEventListener("paste", event => {
      if (event.target === url || !event.clipboardData) return;
      const item = pastedImage(event.clipboardData, pastedFiles(event.clipboardData));
      if (!item) return;
      event.preventDefault();
      event.stopPropagation();
      void insert(item);
    });
  }

  if (row.childElementCount > 0) panel.append(row, error);
}

const EMOJI_CHOICES: SavedElementEntry[] = CURATED_EMOJIS.map(glyph => ({
  name: `Emoji ${glyph}`,
  glyph,
}));

function openGallery(api: ExtrasApi): void {
  const panel = openDialog(t("Elements", "Elementos"), Sticker);
  const tabs = el("div", "wx-tabs");
  const pages = el("div", "wx-pages");
  let activeIndex: number | undefined;

  function showTab(index: number, refresh = false): void {
    if (index === activeIndex && !refresh) return;
    const direction = Math.sign(index - (activeIndex ?? index));
    activeIndex = index;
    Array.from(tabs.children).forEach((tab, i) => tab.setAttribute("aria-pressed", String(i === index)));
    const entries = index === 0 ? [...stickerEntries(), ...api.gallery.saved] : index === 1 ? EMOJI_CHOICES : api.gallery.recent;
    const previous = pages.firstElementChild as HTMLElement | null;
    const grid = el("div", "wx-grid");
    pages.prepend(grid);

    if (previous && direction && !window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      previous.inert = true;
      for (const tile of Array.from(previous.children)) tile.classList.remove("wx-tile");
      const offset = `${direction * 10}px`;
      const out = previous.animate(
        [
          { opacity: getComputedStyle(previous).opacity, translate: getComputedStyle(previous).translate },
          { opacity: 0, translate: `${direction * -10}px` },
        ],
        { duration: 125, easing: "ease-out", fill: "forwards" },
      );
      out.onfinish = out.oncancel = () => previous.remove();
      grid.animate(
        [
          { opacity: 0, translate: offset },
          { opacity: 1, translate: "0px" },
        ],
        { duration: 185, easing: "ease-out" },
      );
    } else {
      previous?.remove();
    }

    grid.classList.toggle("icons", index !== 2);
    for (const entry of entries) {
      const tile = makeButton(entry.name, () => {
        try {
          placeElement(api, entry);
          panel.close();
        } catch {
          api.toast(t("Could not insert element.", "No se pudo insertar el elemento."));
        }
      });
      tile.classList.add("wx-tile");

      const stickerDef = entry.src ? lookupSticker(entry.src) : undefined;
      if (entry.glyph) {
        tile.title = entry.name;
        tile.setAttribute("aria-label", entry.name);
        tile.classList.add("wx-emoji");
        tile.textContent = entry.glyph;
      } else if (stickerDef) {
        tile.title = entry.name;
        tile.setAttribute("aria-label", entry.name);
        const svgNode = renderStickerSvg(stickerDef);
        svgNode.classList.add("wx-sticker-svg");
        if (index === 0) {
          tile.replaceChildren(svgNode);
        } else {
          tile.prepend(svgNode);
        }
      } else if (entry.src) {
        if (index === 0) {
          tile.title = entry.name;
          tile.setAttribute("aria-label", entry.name);
          tile.replaceChildren();
        }
        const img = el("img");
        img.alt = "";
        showMedia(img, entry.src, entry.animated);
        tile.prepend(img);
      } else {
        const layersIcon = createElement(Layers);
        layersIcon.setAttribute("aria-hidden", "true");
        tile.prepend(layersIcon);
      }
      grid.append(tile);
    }

    if (!entries.length) {
      grid.append(
        el(
          "p",
          "wx-empty",
          t("Elements you insert or save will appear here.", "Aquí aparecerán los elementos que insertes."),
        ),
      );
    }
  }

  const tabSpecs: [string, LucideNode][] = [
    [t("Stickers", "Pegatinas"), Sticker],
    [t("Emojis", "Emojis"), Smile],
    [t("Recent", "Recientes"), History],
  ];
  tabSpecs.forEach(([name, iconDef], i) => {
    tabs.append(segment(makeButton(name, () => showTab(i), iconDef), "gallery"));
  });

  panel.append(tabs, pages);
  buildImportControls(panel, api, true);
  showTab(0);
  void api.gallery.open().then(() => {
    if (panel.open && activeIndex !== undefined && activeIndex !== 1) showTab(activeIndex, true);
  }).catch(() => galleryError(api));
}

function openCreateElement(api: ExtrasApi): void {
  const objects = api.selection();
  if (!objects?.length) {
    api.toast(t("Select one or more objects to save as an element.", "Selecciona uno o más objetos para crear un elemento."));
    return;
  }
  const panel = openDialog(t("Save as element", "Crear elemento"), Layers);
  const form = el("form", "wx-form");
  const label = el("label", "", t("Element name", "Nombre del elemento"));
  const input = el("input");
  input.maxLength = 64;
  input.required = true;
  input.value = `${t("Element", "Elemento")} ${api.gallery.recent.length + 1}`;
  label.append(input);
  const save = makeButton(t("Add to Recent", "Añadir a Recientes"), null, Plus);
  save.type = "submit";
  form.append(label, save);
  form.onsubmit = async event => {
    event.preventDefault();
    const name = input.value.trim();
    if (!name) {
      input.focus();
      return;
    }
    const cloned = structuredClone(objects);
    save.disabled = true;
    try {
      await api.gallery.remember({ name, objects: cloned }, true);
    } catch {
      save.disabled = false;
      galleryError(api);
      return;
    }
    panel.close();
    api.toast(t("Element added to Recent", "Elemento añadido a Recientes"));
  };
  panel.append(form);
  input.focus();
  input.select();
}

function positionRuler(r: RulerState): void {
  Object.assign(r.node.style, {
    width: `${r.width}px`,
    left: `${r.x - r.width / 2}px`,
    top: `${r.y}px`,
    transform: `rotate(${r.angle}deg)`,
  });
  r.reset.textContent = `${Math.round(r.angle)}°`;
  r.reset.style.transform = Math.abs(r.angle) > 90 ? "rotate(180deg)" : "";
}

function rulerPoint(r: { x: number; y: number; angle: number }, along: number, across = 0): Point2 {
  const a = (r.angle * Math.PI) / 180;
  return [r.x + along * Math.cos(a) - across * Math.sin(a), r.y + along * Math.sin(a) + across * Math.cos(a)];
}

function turnRuler(
  r: RulerState,
  start: { x: number; y: number; width: number; angle: number },
  side: number,
  angle: number,
): void {
  const localAlong = (-side * start.width) / 2;
  const localAcross = side ? 0 : r.node.offsetHeight / 2;
  const fixed = rulerPoint(start, localAlong, localAcross);
  r.angle = signedDegrees(angle);
  const moved = rulerPoint(r, localAlong, localAcross);
  r.x += fixed[0] - moved[0];
  r.y += fixed[1] - moved[1];
  positionRuler(r);
}

function lengthenRuler(
  r: RulerState,
  start: { x: number; y: number; width: number; angle: number },
  side: number,
  step: number,
): void {
  r.width = Math.max(240, Math.min(Math.hypot(window.innerWidth, window.innerHeight), start.width + step));
  [r.x, r.y] = rulerPoint(start, (side * (r.width - start.width)) / 2);
  positionRuler(r);
}

export function snapRuler(point: Point2): RulerGuide | null {
  if (!activeRuler) return null;
  const angle = (activeRuler.angle * Math.PI) / 180;
  const dx = point[0] - activeRuler.x;
  const dy = point[1] - activeRuler.y;
  const along = dx * Math.cos(angle) + dy * Math.sin(angle);
  const across = -dx * Math.sin(angle) + dy * Math.cos(angle);
  const height = activeRuler.node.offsetHeight;
  const edge = across > height / 2 ? height : 0;
  if (Math.abs(across - edge) > 14 || Math.abs(along) > activeRuler.width / 2) return null;
  const { x, y } = activeRuler;
  const c = Math.cos(angle);
  const s = Math.sin(angle);
  return ([px, py]: Point2): Point2 => {
    const offset = (px - x) * c + (py - y) * s;
    return [x + offset * c - edge * s, y + offset * s + edge * c];
  };
}

export function isRulerOpen(): boolean {
  return activeRuler !== null;
}

export function hideRuler(): void {
  if (!activeRuler) return;
  activeRuler.cleanup();
  activeRuler = null;
}

function toggleRuler(api: ExtrasApi): void {
  if (activeRuler) {
    hideRuler();
    api.onRulerChanged?.();
    return;
  }

  const node = el("div", "wx-ruler");
  node.setAttribute("role", "group");
  node.setAttribute("aria-label", t("Ruler", "Regla"));
  const canvas = el("canvas");
  const grip = makeButton(t("Move ruler (arrows)", "Mover regla (flechas)"), () => {}, Move, true);
  const controls = el("div", "wx-ruler-controls");
  const reset = makeButton(t("Reset to 0°", "Restablecer a 0°"), () => {
    turnRuler(r, r, 0, 0);
    saveRuler();
  });
  reset.title = t("Reset to 0°", "Restablecer a 0°");
  reset.setAttribute("aria-label", reset.title);
  controls.append(
    grip,
    reset,
    makeButton(t("Hide ruler", "Ocultar regla"), () => toggleRuler(api), X, true),
  );
  node.append(canvas, controls);
  document.body.append(node);

  type Drag = {
    kind: string | undefined;
    side: number;
    start: { x: number; y: number; width: number; angle: number };
    x: number;
    y: number;
    bearing: (px: number, py: number) => number;
    badge?: HTMLOutputElement;
  };

  let drag: Drag | null = null;
  const releaseDrag = () => {
    if (drag?.kind) saveRuler();
    drag?.badge?.remove();
    drag = null;
    delete node.dataset.drag;
  };

  const r: RulerState = (activeRuler = {
    node,
    reset,
    x: window.innerWidth / 2,
    y: window.innerHeight * 0.6,
    width: Math.min(410, window.innerWidth - 32),
    angle: 0,
    frame: 0,
    cleanup: () => {
      cancelAnimationFrame(r.frame);
      releaseDrag();
      node.remove();
    },
  });

  const saved = readPreferences().ruler;
  if (saved && Number.isFinite(saved.width)) {
    r.width = Math.max(240, Math.min(window.innerWidth - 24, saved.width));
  }
  if (saved && Number.isFinite(saved.angle)) {
    r.angle = signedDegrees(saved.angle);
  }

  function saveRuler(): void {
    try {
      savePreferences({ ruler: { width: r.width, angle: r.angle } });
    } catch {
      api.toast(t("Could not save ruler settings", "No se pudo guardar el ajuste de regla"));
    }
  }

  const move = (x: number, y: number) => {
    r.x = Math.min(window.innerWidth - 40, Math.max(40, x));
    r.y = Math.min(window.innerHeight - 60, Math.max(60, y));
    positionRuler(r);
  };

  function addHandle(kind: "length" | "turn", side: -1 | 0 | 1, title: string, iconDef: LucideNode): void {
    const b = makeButton(title, () => {}, iconDef, true);
    b.classList.add(`wx-${kind}`);
    b.dataset.side = String(side);
    b.dataset.kind = kind;
    b.onkeydown = ev => {
      const delta = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 }[ev.key];
      if (!delta) return;
      ev.preventDefault();
      if (kind === "turn") turnRuler(r, r, side, r.angle + delta * (ev.shiftKey ? 15 : 1));
      else lengthenRuler(r, { ...r }, side, side * delta * (ev.shiftKey ? 10 : 1));
      saveRuler();
    };
    node.append(b);
  }

  for (const side of [-1, 1] as const) {
    addHandle(
      "length",
      side,
      side < 0 ? t("Resize left edge", "Ajustar longitud izquierda") : t("Resize right edge", "Ajustar longitud derecha"),
      MoveHorizontal,
    );
    addHandle(
      "turn",
      side,
      side < 0
        ? t("Rotate holding right corner", "Girar con esquina derecha fija")
        : t("Rotate holding left corner", "Girar con esquina izquierda fija"),
      RotateCw,
    );
  }
  addHandle("turn", 0, t("Rotate around center", "Girar desde el centro"), RotateCw);

  node.onpointerdown = ev => {
    if (ev.button !== 0 || drag) return;
    const target = (ev.target as HTMLElement | null)?.closest<HTMLButtonElement>("button");
    if (target && target !== grip && !target.dataset.kind) return;
    const side = Number(target?.dataset.side || 0);
    const fixed = rulerPoint(r, (-side * r.width) / 2, side ? 0 : node.offsetHeight / 2);
    drag = {
      kind: target?.dataset.kind,
      side,
      start: { x: r.x, y: r.y, width: r.width, angle: r.angle },
      x: ev.clientX,
      y: ev.clientY,
      bearing: (px, py) => Math.atan2(py - fixed[1], px - fixed[0]),
    };
    node.setPointerCapture(ev.pointerId);
    node.dataset.drag = drag.kind || "move";
  };

  node.onpointermove = ev => {
    if (!drag) return;
    const { start, side, x, y, bearing, kind } = drag;
    const dx = ev.clientX - x;
    const dy = ev.clientY - y;
    if (kind === "turn") {
      const angle = start.angle + ((bearing(ev.clientX, ev.clientY) - bearing(x, y)) * 180) / Math.PI;
      turnRuler(r, start, side, ev.shiftKey ? Math.round(angle / 15) * 15 : angle);
      showDegrees(drag, r.angle, [ev.clientX, ev.clientY]);
    } else if (kind === "length") {
      const a = (start.angle * Math.PI) / 180;
      lengthenRuler(r, start, side, side * (dx * Math.cos(a) + dy * Math.sin(a)));
    } else {
      move(start.x + dx, start.y + dy);
    }
  };

  node.onlostpointercapture = releaseDrag;

  grip.onkeydown = ev => {
    const offset: Record<string, [number, number]> = {
      ArrowLeft: [-1, 0],
      ArrowRight: [1, 0],
      ArrowUp: [0, -1],
      ArrowDown: [0, 1],
    };
    const dir = offset[ev.key];
    if (!dir) return;
    ev.preventDefault();
    const step = ev.shiftKey ? 10 : 1;
    move(r.x + dir[0] * step, r.y + dir[1] * step);
  };
  // Arrow keys operate the handles. Leave tool shortcuts (including R to close) to the canvas.
  node.onkeydown = ev => {
    if (ev.key.startsWith("Arrow")) ev.stopPropagation();
  };

  let lastKey = "";
  const draw = () => {
    const zoom = api.zoom();
    const ratio = window.devicePixelRatio || 1;
    const key = [zoom, r.width, window.innerWidth, window.innerHeight, ratio].join("/");
    if (key !== lastKey) {
      lastKey = key;
      positionRuler(r);
      canvas.width = Math.ceil(r.width * ratio);
      canvas.height = Math.ceil(30 * ratio);
      const ctx = canvas.getContext("2d");
      if (ctx) {
        ctx.scale(ratio, ratio);
        ctx.strokeStyle = ctx.fillStyle = "#53736d";
        ctx.font = "9px system-ui";
        const unit = 10 ** Math.floor(Math.log10(11 / Math.max(0.05, zoom)));
        const step = (unit * zoom < 5 ? 5 : unit * zoom < 9 ? 2 : 1) * unit;
        for (let i = 0; 8 + i * step * zoom < r.width - 4; i++) {
          const x = 8 + i * step * zoom;
          ctx.fillRect(x, 0, 1, i % 5 === 0 ? 11 : 5);
          if (i % 5 === 0) ctx.fillText(String(Number((i * step).toPrecision(5))), x, 22);
        }
      }
    }
    r.frame = requestAnimationFrame(draw);
  };
  draw();
  api.toast(
    t(
      "Drag to move · ↔ Length · ↻ Rotate · Shift snaps every 15°",
      "Arrastra para mover · ↔ Longitud · ↻ Giro · Mayús ajusta cada 15°",
    ),
  );
  // On compact windows the initial hint can otherwise cover the angle and drag handles.
  const hint = document.getElementById("feedback");
  if (hint && !hint.hidden) {
    const overlap = controls.getBoundingClientRect().bottom + 12 - hint.getBoundingClientRect().top;
    if (overlap > 0) move(r.x, Math.max(60, r.y - overlap));
  }
  api.onRulerChanged?.();
  grip.focus();
}

export function runExtra(action: "elements" | "image" | "create" | "ruler", api: ExtrasApi): void {
  switch (action) {
    case "elements":
      openGallery(api);
      return;
    case "image":
      buildImportControls(openDialog(t("Insert image", "Insertar imagen"), ImageIcon), api, false);
      return;
    case "create":
      openCreateElement(api);
      return;
    case "ruler":
      toggleRuler(api);
      return;
  }
}

export function cleanupExtras(): void {
  hideRuler();
  activeModal?.close();
  activeModal?.remove();
  activeModal = null;
}
