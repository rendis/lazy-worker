/**
 * Built-in vector stickers rendered cleanly as SVG elements (no `data:` URLs).
 * Identified by `sticker:<id>` in `ImageObject.src` so they obey strict CSP,
 * stay crisp at any zoom on the infinite Board, and export cleanly to Canvas2D PNG.
 */

export type BuiltinSticker = {
  id: string;
  en: string;
  es: string;
  fill: string;
  outline: string;
  detail?: string;
};

export const STICKER_PREFIX = "sticker:";

export const BUILTIN_STICKERS: readonly BuiltinSticker[] = [
  { id: "sparkle", en: "Sparkle", es: "Destello", fill: "#ffd358", outline: "M49 7 Q54 39 83 46 Q53 52 47 86 Q42 55 13 48 Q43 41 49 7Z" },
  { id: "leaf", en: "Leaf", es: "Hoja", fill: "#94c4a1", outline: "M16 72 Q8 26 76 13 Q91 69 34 76Z", detail: "M16 83 Q36 61 64 32 M34 62 L33 43 M46 50 L63 49" },
  { id: "idea", en: "Idea", es: "Idea", fill: "#ffd358", outline: "M32 62 C32 52 22 50 23 35 Q24 14 47 14 Q74 14 74 36 C74 50 62 54 61 64 L32 64Z", detail: "M35 70 L58 70 M39 77 L54 77 M42 83 L50 83 M42 62 L37 40 L47 46 L57 40 L52 62" },
  { id: "heart", en: "Heart", es: "Corazón", fill: "#f39e92", outline: "M47 80 C37 72 8 54 10 34 C12 14 35 10 47 29 C65 6 89 17 86 38 Q84 57 47 80Z" },
  { id: "message", en: "Message", es: "Mensaje", fill: "#a9c4e0", outline: "M18 20 Q45 13 74 18 Q84 20 83 33 L80 62 Q80 68 70 69 L43 70 L26 83 L28 69 Q12 71 12 57 L13 32 Q13 23 18 20Z", detail: "M27 38 L69 34 M27 49 L58 47" },
  { id: "done", en: "Done", es: "Hecho", fill: "#9bd4c1", outline: "M48 9 L59 16 L72 16 L76 29 L86 39 L81 52 L82 65 L68 71 L60 82 L46 79 L33 84 L24 72 L13 67 L15 52 L10 40 L21 30 L24 17 L37 17Z", detail: "M29 47 L42 59 L66 31" },
  { id: "star", en: "Star", es: "Estrella", fill: "#ffcf5c", outline: "M48 6 60 34 90 37 67 57 74 87 48 71 21 87 29 57 6 37 36 34Z" },
  { id: "bolt", en: "Lightning", es: "Rayo", fill: "#ffb955", outline: "M46 7H75L53 40H78L25 90 39 56H17Z" },
  { id: "flag", en: "Flag", es: "Bandera", fill: "#fa9386", outline: "M22 14Q40 3 53 15T83 15V52Q67 64 51 52T22 52Z", detail: "M22 11V86M11 86H33" },
  { id: "warning", en: "Warning", es: "Atención", fill: "#ffd569", outline: "M42 16Q48 5 54 16L88 76Q91 83 82 83H14Q5 83 8 76Z", detail: "M48 36V55M48 65V68" },
  { id: "question", en: "Question", es: "Pregunta", fill: "#bcadf4", outline: "M48 8a40 40 0 1 1-.1 0Z", detail: "M34 37C35 14 71 24 60 41Q57 45 48 50V57M48 68V70" },
  { id: "bookmark", en: "Favorite", es: "Favorito", fill: "#f4a4be", outline: "M22 11H74V86L48 65 22 86Z", detail: "M35 32H61M35 43H52" },
  { id: "smile", en: "Smile", es: "Sonrisa", fill: "#ffdc77", outline: "M48 8a40 40 0 1 1-.1 0Z", detail: "M33 33V40M63 33V40M27 55Q48 80 69 55" },
  { id: "cloud", en: "Cloud", es: "Nube", fill: "#abdafa", outline: "M22 73C-2 70 6 39 22 39C22 7 69 7 70 38C96 36 96 75 71 73Z" },
  { id: "sun", en: "Sun", es: "Sol", fill: "#ffca5e", outline: "M48 22a26 26 0 1 1-.1 0Z", detail: "M48 5V15M48 81V91M5 48H15M81 48H91M17 17L24 24M72 72L79 79M17 79L24 72M72 24L79 17" },
  { id: "moon", en: "Moon", es: "Luna", fill: "#c6b5fa", outline: "M63 10C22 42 57 81 84 60C60 112 -4 73 17 31Q32 5 63 10Z" },
  { id: "coffee", en: "Coffee", es: "Café", fill: "#e6b28e", outline: "M13 33H68V57Q68 79 43 79H38Q13 79 13 57Z", detail: "M68 39C96 35 94 65 68 64M29 24Q23 17 29 9M47 24Q41 17 47 9M12 85H75" },
  { id: "pin", en: "Location", es: "Ubicación", fill: "#f69083", outline: "M48 88Q15 52 15 37A33 33 0 0 1 81 37Q81 52 48 88Z", detail: "M48 23a14 14 0 1 1-.1 0Z" },
  { id: "target", en: "Goal", es: "Objetivo", fill: "#f5a6a0", outline: "M47 12a37 37 0 1 1-.1 0Z", detail: "M47 25a24 24 0 1 1-.1 0ZM47 39a10 10 0 1 1-.1 0ZM47 49L85 10M73 22V7M73 22H89" },
  { id: "plane", en: "Paper plane", es: "Avión", fill: "#a5d5ed", outline: "M7 42 88 9 60 85 43 59 25 74 28 51Z", detail: "M28 51L88 9 43 59M28 51L25 74" },
  { id: "calendar", en: "Calendar", es: "Calendario", fill: "#b5dbc1", outline: "M12 20H84V83H12Z", detail: "M12 35H84M29 10V26M67 10V26M31 57L43 68 65 46" },
  { id: "progress", en: "Progress", es: "Progreso", fill: "#92dbcb", outline: "M12 59H30V83H12ZM39 42H57V83H39ZM66 28H84V83H66Z", detail: "M10 43L34 23 45 29 70 8M56 8H70V19" },
  { id: "right-arrow", en: "Right arrow", es: "Flecha derecha", fill: "#93c9ee", outline: "M9 32H51V12L89 48 51 84V64H9Z" },
  { id: "pause", en: "Pause", es: "Pausa", fill: "#d5baf2", outline: "M48 8a40 40 0 1 1-.1 0Z", detail: "M33 29H41V67H33ZM55 29H63V67H55Z" },
];

const BY_ID = new Map(BUILTIN_STICKERS.map(s => [s.id, s]));

export function lookupSticker(src: string): BuiltinSticker | undefined {
  if (!src.startsWith(STICKER_PREFIX)) return undefined;
  return BY_ID.get(src.slice(STICKER_PREFIX.length));
}

export function renderStickerSvg(sticker: BuiltinSticker, box?: { x: number; y: number; w: number; h: number }): SVGSVGElement {
  const ns = "http://www.w3.org/2000/svg";
  const root = document.createElementNS(ns, "svg");
  root.setAttribute("viewBox", "0 0 96 96");
  if (box) {
    root.setAttribute("x", String(box.x));
    root.setAttribute("y", String(box.y));
    root.setAttribute("width", String(box.w));
    root.setAttribute("height", String(box.h));
  }
  const outline = document.createElementNS(ns, "path");
  outline.setAttribute("d", sticker.outline);
  outline.setAttribute("fill", sticker.fill);
  outline.setAttribute("stroke", "#303e38");
  outline.setAttribute("stroke-width", "3");
  outline.setAttribute("stroke-linecap", "round");
  outline.setAttribute("stroke-linejoin", "round");
  root.append(outline);
  if (sticker.detail) {
    const detail = document.createElementNS(ns, "path");
    detail.setAttribute("d", sticker.detail);
    detail.setAttribute("fill", "none");
    detail.setAttribute("stroke", "#303e38");
    detail.setAttribute("stroke-width", "3");
    detail.setAttribute("stroke-linecap", "round");
    detail.setAttribute("stroke-linejoin", "round");
    root.append(detail);
  }
  return root;
}
