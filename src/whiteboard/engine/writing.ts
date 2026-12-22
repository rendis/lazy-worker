/**
 * Text, sticky note, shape label, and code-block SVG rendering + in-place transparent editing.
 */
import {
  createElement,
  AlignLeft,
  AlignCenter,
  AlignRight,
  List,
  ListOrdered,
  WandSparkles,
  Braces,
  Highlighter,
} from "lucide";
import { hideNow } from "../../ui/motion";
import { barMotion, glideFit, segment } from "./bar-motion";
import {
  codeBackground,
  codeLanguage,
  codeLines,
  formatJSON,
  lineHighlight,
  shiftMarks,
  toggleLines,
} from "./code";
import { contrast, opposite, textPaper } from "./contrast";
import { foldSize, strokePattern } from "./geometry";
import { addPanelGrip, placeBar } from "./placement";
import type { Box, NoteObject, ShapeObject, StrokeDash, TextAlign, TextObject, Viewport } from "./types";

type TextBearing = ShapeObject | TextObject | NoteObject;

const ns = "http://www.w3.org/2000/svg";
const t = (en: string, es: string): string => (document.documentElement.lang?.startsWith("es") ? es : en);
const fonts = ["system-ui", "Georgia", "monospace", "Helvetica", "Verdana"];
const hexColor = (value: string | undefined): string | null => (value && /^#[\da-f]{6}$/i.test(value) ? value : null);
const bounded = (value: number | undefined, low: number, high: number, fallback: number): number =>
  Number.isFinite(value) ? Math.min(high, Math.max(low, value!)) : fallback;

type Typography = {
  font: string;
  size: number;
  textColor: string;
  align: TextAlign;
  lineHeight: number;
  padding: number;
  bottom: number;
  decoration: string;
};

export function typography(o: TextBearing): Typography {
  const align: TextAlign =
    o.align === "left" || o.align === "right" || o.align === "center"
      ? o.align
      : o.type === "shape"
        ? "center"
        : "left";
  return {
    font: o.font && fonts.includes(o.font) ? o.font : "system-ui",
    size: bounded(o.size, 6, 240, 20),
    textColor: hexColor(o.textColor) || "#292923",
    align,
    lineHeight: bounded(o.lineHeight || 1.25, 0.8, 3, 1.25),
    padding: o.type === "note" || o.language ? 12 : 5,
    bottom: o.type === "note" ? Math.max(12, foldSize(o)) : 5,
    decoration: [o.underline && "underline", o.strike && "line-through"].filter(Boolean).join(" ") || "none",
  };
}

function svg(name: string, attrs: Record<string, string | number>): SVGElement {
  const el = document.createElementNS(ns, name);
  for (const [key, value] of Object.entries(attrs)) el.setAttribute(key, String(value));
  return el;
}

let measure: CanvasRenderingContext2D | null = null;

function getMeasure(): CanvasRenderingContext2D {
  if (!measure) {
    measure = document.createElement("canvas").getContext("2d");
  }
  return measure!;
}

export function layoutTextLines(o: TextBearing, style: Typography): string[] {
  const ctx = getMeasure();
  ctx.font = `${o.italic ? "italic " : ""}${o.bold ? "bold " : ""}${style.size}px ${style.font}`;
  const width = Math.max(1, o.w - 2 * style.padding);
  const lines: string[] = [];
  for (const [index, paragraph] of (o.text || "").split("\n").entries()) {
    const prefix = o.list === "number" ? `${index + 1}. ` : o.list === "bullet" ? "• " : "";
    let row = prefix;
    for (const word of paragraph.match(/\s+|\S+/gu) || []) {
      if (row.trim() && ctx.measureText(row + word).width > width && word.trim()) {
        lines.push(row.trimEnd());
        row = "";
      }
      if (ctx.measureText(word).width <= width) row += word;
      else {
        for (const char of word) {
          if (row && ctx.measureText(row + char).width > width) {
            lines.push(row);
            row = "";
          }
          row += char;
        }
      }
    }
    lines.push(row);
  }
  return lines;
}

function codeMeasure(style: Typography): number {
  const ctx = getMeasure();
  ctx.font = `${style.size}px monospace`;
  return ctx.measureText("0").width || style.size * 0.6;
}

function expandTabs(line: string, offset = 0): string {
  return line.replace(/\t/g, (_, index: number) => {
    const spaces = 4 - ((index + offset) % 4);
    offset += spaces - 1;
    return " ".repeat(spaces);
  });
}

export function fitText(o: TextBearing): Partial<Box> {
  const style = typography(o);
  if (o.language) return fitCode(o, style);
  const lines = layoutTextLines({ ...o, w: Infinity }, style);
  const ctx = getMeasure();
  let width = style.size;
  for (const line of lines) {
    const metric = ctx.measureText(line);
    width = Math.max(width, metric.width, (metric.actualBoundingBoxLeft || 0) + (metric.actualBoundingBoxRight || 0));
  }
  const content = Math.ceil(lines.length * style.size * style.lineHeight);
  const w = Math.ceil(width + 2 * style.padding + 3);
  if (o.type === "note") {
    const base = content + style.padding;
    const reserve = Math.max(12, foldSize({ w, h: base / (1 - 0.16) }));
    return { w, h: Math.ceil(base + reserve) };
  }
  const h = content + 2 * style.padding;
  if (o.type !== "shape" || !o.w || !o.h) return { w, h };
  const a = w / o.w;
  const b = h / o.h;
  const scales: Partial<Record<ShapeObject["shape"], number>> = {
    ellipse: Math.hypot(a, b),
    diamond: a + b,
    triangle: 2 * a + b,
    star: 3 * Math.max(a, b),
  };
  const scale = scales[o.shape] ?? Math.max(a, b);
  return { w: o.w * scale, h: o.h * scale, x: o.x + (o.w * (1 - scale)) / 2, y: o.y + (o.h * (1 - scale)) / 2 };
}

function fitCode(o: TextBearing, style: Typography): { w: number; h: number } {
  const unit = codeMeasure(style);
  const ctx = getMeasure();
  const lines = (o.text || "").split("\n");
  let width = unit;
  for (const line of lines) {
    const expanded = expandTabs(line);
    width = Math.max(width, ctx.measureText(expanded).width, unit * expanded.length);
  }
  return {
    w: Math.ceil(width + 2 * style.padding + 2),
    h: Math.ceil(lines.length * style.size * style.lineHeight + 2 * style.padding),
  };
}

export type CodeRow = { marked: boolean; runs: { text: string; color: string }[] };

export function codeRows(o: TextBearing, style: Typography): CodeRow[] {
  const columns = Math.max(1, Math.floor((o.w - 2 * style.padding) / codeMeasure(style)));
  const rows: CodeRow[] = [];
  const marked = new Set(o.marks ?? []);
  codeLines(o.text || "", codeLanguage(o)).forEach((tokens, index) => {
    let row: CodeRow = { marked: marked.has(index), runs: [] };
    let offset = 0;
    const start = () => {
      row = { marked: marked.has(index), runs: [] };
      rows.push(row);
      offset = 0;
    };
    start();
    for (const { value, color } of tokens) {
      let text = expandTabs(value, offset);
      while (text) {
        if (offset === columns) start();
        const part = text.slice(0, columns - offset);
        row.runs.push({ text: part, color });
        text = text.slice(part.length);
        offset += part.length;
      }
    }
  });
  return rows;
}

function codeLettering(o: TextBearing, style: Typography): SVGElement {
  const { x, y, w: width, h: height } = o;
  const group = svg("svg", { x, y, width, height, overflow: "hidden", "data-lettering": o.id || "" });
  const step = style.size * style.lineHeight;
  group.append(svg("rect", { width, height, rx: 8, fill: codeBackground }));
  codeRows(o, style).forEach((row, i) => {
    const top = style.padding + i * step;
    if (row.marked) {
      group.append(
        svg("rect", { x: 4, y: top, width: Math.max(0, width - 8), height: step, rx: 3, fill: lineHighlight }),
      );
    }
    const line = svg("text", {
      x: style.padding,
      y: top + step / 2 + style.size * 0.33,
      "font-size": style.size,
      "font-family": "monospace",
      "xml:space": "preserve",
    });
    line.style.whiteSpace = "pre";
    for (const run of row.runs) {
      const span = svg("tspan", { fill: run.color });
      span.textContent = run.text;
      line.append(span);
    }
    group.append(line);
  });
  return group;
}

function textBorder(o: TextBearing): { width: number; stroke: string; dash?: StrokeDash } {
  if (o.type !== "text") return { width: 0, stroke: "#222523" };
  const width = Math.min(o.borderWidth || 0, o.w / 2, o.h / 2);
  return { width, stroke: hexColor(o.borderColor) || "#222523", dash: o.borderDash };
}

export function lettering(o: TextBearing): SVGElement {
  const group = textLettering(o);
  const { width, stroke, dash } = textBorder(o);
  if (width > 0) {
    const inset = width / 2;
    group.append(
      svg("rect", {
        x: (o.language ? 0 : o.x) + inset,
        y: (o.language ? 0 : o.y) + inset,
        width: o.w - width,
        height: o.h - width,
        rx: o.language ? Math.max(0, 8 - inset) : 0,
        fill: "none",
        stroke,
        "stroke-width": width,
        "stroke-linecap": "round",
        "stroke-dasharray": strokePattern(dash, width),
        "data-text-border": "",
      }),
    );
  }
  return group;
}

function textLettering(o: TextBearing): SVGElement {
  const style = typography(o);
  if (o.language) return codeLettering(o, style);
  const group = svg("g", { "data-lettering": o.id || "" });
  if (o.type === "text" && hexColor(o.fill)) {
    group.append(svg("rect", { x: o.x, y: o.y, width: o.w, height: o.h, fill: o.fill }));
  }
  const frame = svg("svg", { x: o.x, y: o.y, width: o.w, height: o.h, overflow: "hidden" });
  const lines = layoutTextLines(o, style);
  const x = style.align === "center" ? o.w / 2 : style.align === "right" ? o.w - style.padding : style.padding;
  const step = style.size * style.lineHeight;
  const top = o.type === "shape" ? Math.max(0, (o.h - lines.length * step) / 2) : style.padding;
  const anchorMap: Record<TextAlign, string> = { left: "start", center: "middle", right: "end" };
  const text = svg("text", {
    "font-family": style.font,
    "font-size": style.size,
    "font-weight": o.bold ? "bold" : "normal",
    "font-style": o.italic ? "italic" : "normal",
    "text-decoration": style.decoration,
    fill: style.textColor,
    "text-anchor": anchorMap[style.align],
    "xml:space": "preserve",
  });
  lines.forEach((line, i) => {
    const span = svg("tspan", { x, y: top + (i + 0.5) * step + style.size * 0.33 });
    span.textContent = line;
    text.append(span);
  });
  frame.append(text);
  group.append(frame);
  return group;
}

function element<K extends keyof HTMLElementTagNameMap>(tag: K, className?: string): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) node.className = className;
  return node;
}

function labelNode<T extends HTMLElement>(node: T, name: string): T {
  node.setAttribute("aria-label", name);
  node.title = name;
  return node;
}

function formatButton(title: string, caption: string, act: () => void): HTMLButtonElement {
  const node = labelNode(element("button"), title);
  node.type = "button";
  node.textContent = caption;
  node.onclick = act;
  return node;
}

function formatSelect(
  title: string,
  choices: [string | number, string][],
  value: string | number,
  change: (v: string) => void,
): HTMLSelectElement {
  const node = labelNode(element("select"), title);
  for (const [key, caption] of choices) node.add(new Option(caption, String(key)));
  node.value = String(value);
  node.onchange = () => change(node.value);
  return node;
}

function formatPicker(title: string, type: string, value: string | number, change: (v: string) => void): HTMLInputElement {
  const input = labelNode(element("input"), title);
  input.type = type;
  input.value = String(value);
  input.onchange = () => change(input.value);
  return input;
}

function formatIconButton(title: string, iconDef: Parameters<typeof createElement>[0], action: () => void): HTMLButtonElement {
  const b = formatButton(title, "", action);
  const graphic = createElement(iconDef);
  graphic.setAttribute("aria-hidden", "true");
  b.append(graphic);
  return b;
}

export type FormatEditorActions = {
  fit: () => void;
  mark: () => void;
  format: () => void;
  text: boolean;
};

export function formatBar(
  o: TextBearing,
  update: (patch: Record<string, unknown>) => void,
  editorActions?: FormatEditorActions,
  section: "all" | "font" | "paragraph" = "all",
): HTMLElement {
  const bar = element("div", "wb-format");
  bar.setAttribute("role", "group");
  labelNode(bar, t("Text formatting", "Formato del texto"));
  const style = typography(o);
  const patch = (key: string, value: unknown) => update({ [key]: value });
  if (section !== "paragraph") {
    const presetChoices: [string, string][] = [
      ["", t("Style", "Estilo")],
      ["plain", t("Plain", "Normal")],
      ["heading", t("Heading", "Título")],
      ["label", t("Label", "Etiqueta")],
      ...(o.type === "text" || editorActions?.text ? ([["code", t("Code", "Código")]] as [string, string][]) : []),
    ];
    const preset = formatSelect(t("Text preset", "Estilo de texto"), presetChoices, o.language ? "code" : "", value => {
      if (!value) return;
      if (value === "code") {
        update({
          language: "auto",
          font: "monospace",
          size: 16,
          lineHeight: 1.5,
          list: "none",
          align: "left",
          bold: false,
          italic: false,
          underline: false,
          strike: false,
        });
        return;
      }
      const sizes: Record<string, number> = { plain: 20, heading: 32, label: 14 };
      update({
        ...(o.language ? { language: "", marks: [] } : {}),
        font: "system-ui",
        size: sizes[value] ?? 20,
        bold: value !== "plain",
        italic: false,
        underline: false,
        strike: false,
        lineHeight: 0,
        list: "none",
      });
      preset.value = "";
    });
    const size = formatPicker(t("Font size", "Tamaño de letra"), "number", style.size, value => {
      if (value && size.validity.valid) patch("size", +value);
      else size.value = String(style.size);
    });
    size.min = "6";
    size.max = "240";
    size.step = "0.5";
    if (o.language) {
      const lang = codeLanguage(o);
      bar.append(preset);
      if (section === "all") bar.append(size);
      if (editorActions) {
        if (lang === "JSON") bar.append(formatIconButton(t("Format JSON", "Formatear JSON"), Braces, editorActions.format));
        bar.append(
          formatIconButton(t("Toggle line highlight", "Marcar o desmarcar líneas"), Highlighter, editorActions.mark),
          formatIconButton(t("Fit code to content", "Ajustar código al contenido"), WandSparkles, editorActions.fit),
        );
      }
      return bar;
    }
    bar.append(
      preset,
      formatSelect(
        t("Font", "Fuente"),
        fonts.map(f => [f, f === "system-ui" ? t("System", "Sistema") : f]),
        style.font,
        v => patch("font", v),
      ),
    );
    if (section === "all") {
      bar.append(size, formatPicker(t("Text color", "Color de texto"), "color", style.textColor, v => patch("textColor", v)));
    }
    const toggleFormats: [keyof Pick<TextBearing, "bold" | "italic" | "underline" | "strike">, string, string][] = [
      ["bold", t("Bold", "Negrita"), "B"],
      ["italic", t("Italic", "Cursiva"), "I"],
      ["underline", t("Underline", "Subrayado"), "U"],
      ["strike", t("Strikethrough", "Tachado"), "S"],
    ];
    for (const [key, title, caption] of toggleFormats) {
      const b = formatButton(title, caption, () => {
        const on = b.getAttribute("aria-pressed") !== "true";
        b.setAttribute("aria-pressed", String(on));
        patch(key, on);
      });
      b.dataset.format = key;
      b.setAttribute("aria-pressed", String(Boolean(o[key])));
      bar.append(b);
    }
  }
  if (section === "font") return bar;

  const groups: [string, string, [string, string, Parameters<typeof createElement>[0]][]][] = [
    [
      "align",
      t("Alignment", "Alineación"),
      [
        ["left", t("Left", "Izquierda"), AlignLeft],
        ["center", t("Center", "Centro"), AlignCenter],
        ["right", t("Right", "Derecha"), AlignRight],
      ],
    ],
    [
      "list",
      t("List", "Lista"),
      [
        ["bullet", t("Bullets", "Viñetas"), List],
        ["number", t("Numbered", "Numerada"), ListOrdered],
      ],
    ],
  ];
  for (const [key, title, choices] of groups) {
    const group = labelNode(element("div", "wb-text-group"), title);
    group.setAttribute("role", "group");
    for (const [value, name, iconDef] of choices) {
      const b = formatIconButton(name, iconDef, () => {
        const selected = key === "list" && b.getAttribute("aria-pressed") === "true" ? "none" : value;
        for (const sibling of group.children) {
          sibling.setAttribute("aria-pressed", String(sibling === b && selected === value));
        }
        patch(key, selected);
      });
      b.dataset.value = value;
      b.setAttribute("aria-pressed", String((key === "align" ? style.align : o.list) === value));
      group.append(segment(b, key));
    }
    bar.append(group);
  }
  if (editorActions) bar.append(formatIconButton(t("Fit to content", "Ajustar al contenido"), WandSparkles, editorActions.fit));
  const heights = [...new Set([0, 1, 1.25, 1.5, 2, o.lineHeight || 0])].sort((a, b) => a - b);
  bar.append(
    formatSelect(
      t("Line height", "Interlineado"),
      heights.map(n => [n, n ? `${n}×` : t("Auto height", "Interl. auto")]),
      o.lineHeight || 0,
      v => patch("lineHeight", +v),
    ),
  );
  if (section === "all" && (o.type === "text" || o.type === "note")) {
    const bg = t("Background color", "Color de fondo");
    const swatch = formatPicker(bg, "color", hexColor(o.fill) || "#faf9f5", v => patch("fill", v));
    const field = element("label", "wb-format-fill");
    field.textContent = t("Fill", "Fondo");
    field.append(swatch);
    if (o.type === "text") {
      const transparent = formatButton(t("Remove background", "Quitar fondo"), "", () => patch("fill", "none"));
      transparent.className = "transparent";
      transparent.setAttribute("aria-pressed", String(!hexColor(o.fill)));
      bar.append(transparent);
    }
    bar.append(field);
  }
  return bar;
}

export function editTextObject<T extends TextBearing>(
  o: T,
  viewport: Viewport,
  commit: (draft: T) => void,
  cancel: () => void,
  previewObject?: (draft: T) => void,
  paper = "#ffffff",
  checkpoint?: (snapshot: T) => void,
): () => void {
  const draft: T = { ...o };
  const field = element("textarea", "wb-write-field");
  labelNode(field, t("Edit text", "Editar texto"));
  if (o.type === "shape") field.classList.add("wb-edit-shape");
  else field.placeholder = t("Type here", "Escribe aquí");
  field.maxLength = 100_000;
  field.value = o.text || "";
  const dock = element("div", "wb-write-dock");
  if (o.type === "shape") dock.classList.add("wb-shape-dock");
  const preview = element("pre", "wb-code-preview");
  preview.setAttribute("aria-hidden", "true");
  const message = element("span", "wb-code-error");
  message.setAttribute("role", "alert");

  function syncScroll(): void {
    preview.scrollTop = field.scrollTop;
    preview.scrollLeft = field.scrollLeft;
  }
  field.onscroll = syncScroll;

  function paintCode(): void {
    field.classList.toggle("wb-code-input", Boolean(draft.language));
    field.wrap = draft.language ? "off" : "soft";
    hideNow(preview, !draft.language);
    if (!draft.language) return;
    preview.dataset.language = codeLanguage(draft);
    preview.style.cssText = field.style.cssText;
    preview.style.backgroundColor = codeBackground;
    preview.style.color = "#edf4fa";
    const marks = new Set(draft.marks ?? []);
    const lines = codeLines(field.value, preview.dataset.language).map((tokens, index) => {
      const line = element("span");
      if (marks.has(index)) line.style.backgroundColor = lineHighlight;
      for (const token of tokens) {
        const part = element("span");
        part.style.color = token.color;
        part.textContent = token.value;
        line.append(part);
      }
      if (!line.childNodes.length) line.textContent = " ";
      return line;
    });
    preview.replaceChildren(...lines);
    syncScroll();
  }

  let previousSize: Box | null = null;
  let cancelFit: (() => void) | undefined;
  let visibleBox: T | null = null;
  const editorActions: FormatEditorActions = {
    fit() {
      const from = visibleBox || { ...draft };
      cancelFit?.();
      if (previousSize) {
        Object.assign(draft, previousSize);
        previousSize = null;
      } else {
        previousSize = { x: draft.x, y: draft.y, w: draft.w, h: draft.h };
        Object.assign(draft, fitText(draft));
      }
        checkpoint?.(snapshot());
      const frame = (box: T) => {
        visibleBox = box;
        if (draft.type === "note" || draft.type === "shape") previewObject?.(box);
        position(box);
      };
      cancelFit = glideFit(
        dock,
        from,
        { ...draft },
        () => {
          frame(draft);
          placeBar(dock, field.getBoundingClientRect());
        },
        frame,
      );
      field.focus();
    },
    text: o.type === "text",
    mark() {
      draft.marks = toggleLines(field.value, draft.marks, field.selectionStart, field.selectionEnd);
      checkpoint?.(snapshot());
      field.focus();
      paintCode();
    },
    format() {
      try {
        const result = formatJSON(field.value, draft.marks);
        previousSize = null;
        Object.assign(draft, result);
        field.value = result.text;
        checkpoint?.(snapshot());
        message.textContent = "";
        position();
      } catch {
        message.textContent = t(
          "Could not format. Check the JSON or its size. Original text kept.",
          "No se pudo formatear. Revisa el JSON o su tamaño. Se conservó el original.",
        );
      }
      field.focus();
    },
  };
  if (o.type === "note") field.classList.add("wb-edit-note");

  let bar: HTMLElement | null = null;
  let done = false;
  let composing = false;
  field.spellcheck = false;
  field.setAttribute("autocorrect", "off");

  function clean(): void {
    done = true;
    cancelFit?.();
    document.removeEventListener("pointerdown", outside, true);
    window.removeEventListener("resize", onResize);
    preview.remove();
    field.remove();
    dock.remove();
  }

  function snapshot(): T {
    const copy = { ...draft, text: field.value };
    if (copy.type === "text" || copy.type === "note") {
      const style = typography(copy);
      const rows = copy.language ? codeRows(copy, style).length : layoutTextLines(copy, style).length;
      const content = rows * style.size * style.lineHeight;
      copy.h = Math.max(copy.h, Math.ceil(content + style.padding + style.bottom));
    }
    return copy;
  }

  function finish(save: boolean): void {
    if (done) return;
    clean();
    if (save) commit(snapshot());
    else cancel();
  }

  function outside(e: PointerEvent): void {
    const target = e.target as HTMLElement | null;
    if (!target || dock.contains(target) || target === field) return;
    const canvas = target.closest<SVGSVGElement>("#surface");
    if (canvas) {
      e.preventDefault();
      e.stopPropagation();
    }
    finish(true);
    canvas?.focus({ preventScroll: true });
  }

  function position(frame?: T): void {
    const animating = Boolean(frame && frame.type === draft.type);
    const box = animating && frame ? frame : draft;
    if (!animating) {
      const hadFit = Boolean(cancelFit);
      cancelFit?.();
      visibleBox = null;
      if (hadFit && (draft.type === "note" || draft.type === "shape")) previewObject?.(draft);
      cancelFit = undefined;
    }
    const s = typography(box);
    const z = viewport.zoom;
    const surfaceRect = document.getElementById("surface")?.getBoundingClientRect();
    const offsetX = surfaceRect ? surfaceRect.left : 0;
    const offsetY = surfaceRect ? surfaceRect.top : 0;
    const left = offsetX + viewport.x + box.x * z;
    const top = offsetY + viewport.y + box.y * z;
    const padding = s.padding * z;
    const vertical =
      box.type === "shape"
        ? Math.max(0, ((box.h - layoutTextLines(box, s).length * s.size * s.lineHeight) * z) / 2)
        : padding;
    const note = box.type === "note";
    const bottom = note ? s.bottom * z : 0;
    const shape = box.type === "shape";
    const background = shape ? textPaper(box, paper) : note ? hexColor(box.fill) || "#faf9f5" : "#faf9f5";
    const border = textBorder(box);
    const pattern = border.dash === "dash" ? "dashed" : border.dash === "dot" ? "dotted" : undefined;
    const thickness = border.width * z;
    const foreground = shape && contrast(s.textColor, background) < 4.5 ? opposite(background) : s.textColor;
    Object.assign(field.style, {
      left: `${left}px`,
      top: `${top}px`,
      width: `${Math.max(1, box.w * z)}px`,
      height: `${Math.max(1, box.h * z - bottom)}px`,
      transformOrigin: `center ${(box.h * z) / 2}px`,
      fontFamily: s.font,
      fontSize: `${s.size * z}px`,
      fontWeight: box.bold ? "bold" : "normal",
      fontStyle: box.italic ? "italic" : "normal",
      textAlign: s.align,
      lineHeight: String(s.lineHeight),
      textDecoration: s.decoration,
      color: foreground,
      padding: `${vertical}px ${padding}px ${note ? 0 : padding}px`,
      backgroundColor: shape
        ? "transparent"
        : contrast(s.textColor, background) >= 4.5
          ? note
            ? "transparent"
            : background
          : opposite(s.textColor),
      boxShadow: border.width && !pattern ? `inset 0 0 0 ${thickness}px ${border.stroke}` : "",
      outline: border.width ? (pattern ? `${thickness}px ${pattern} ${border.stroke}` : "none") : "",
      outlineOffset: border.width && pattern ? `${-thickness}px` : "",
      caretColor: foreground,
      transform: `rotate(${box.angle || 0}deg)`,
    });
    if (animating) {
      if (box.language) {
        for (const prop of ["left", "top", "width", "height", "transformOrigin"] as const) {
          preview.style[prop] = field.style[prop];
        }
        syncScroll();
      }
    } else {
      paintCode();
      placeBar(dock, field.getBoundingClientRect());
    }
  }

  const onResize = () => position();

  function controls(): void {
    dock.classList.toggle("wb-code-dock", Boolean(draft.language));
    if (draft.type === "note") previewObject?.(draft);
    const next = formatBar(
      draft,
      patch => {
        message.textContent = "";
        previousSize = null;
        if (patch.language && !draft.language) {
          draft.w = Math.max(draft.w, Math.min(360, window.innerWidth - 32) / viewport.zoom);
          draft.h = Math.max(draft.h, Math.min(156, window.innerHeight / 2) / viewport.zoom);
        }
        const transition = barMotion(dock);
        Object.assign(draft, patch);
        checkpoint?.(snapshot());
        controls();
        position();
        transition?.();
        field.focus();
      },
      editorActions,
    );
    if (bar) bar.replaceWith(next);
    else dock.prepend(next);
    bar = next;
  }

  dock.append(message);
  addPanelGrip(dock, t("Move panel · Drag or use arrow keys", "Mover panel · Arrastra o usa las teclas de dirección"));
  controls();
  document.body.append(preview, field, dock);

  field.oninput = () => {
    message.textContent = "";
    previousSize = null;
    const previousLanguage = codeLanguage(draft);
    if (draft.language) draft.marks = shiftMarks(draft.text || "", field.value, draft.marks);
    draft.text = field.value;
    checkpoint?.(snapshot());
    if (previousLanguage !== codeLanguage(draft)) controls();
    position();
  };
  field.addEventListener("compositionstart", () => {
    composing = true;
  });
  field.addEventListener("compositionend", () => {
    composing = false;
  });

  function keys(e: KeyboardEvent): void {
    e.stopPropagation();
    if (e.isComposing || composing) return;
    if ((e.metaKey || e.ctrlKey) && !e.shiftKey && e.key.toLowerCase() === "z") {
      e.preventDefault();
      finish(false);
      return;
    }
    if (e.key === "Escape" || ((e.metaKey || e.ctrlKey) && e.key === "Enter")) {
      e.preventDefault();
      finish(true);
      return;
    }
    if (e.target !== field || !(e.ctrlKey || e.metaKey)) return;
    const map: Record<string, "bold" | "italic" | "underline"> = { b: "bold", i: "italic", u: "underline" };
    const prop = map[e.key.toLowerCase()];
    if (prop) {
      e.preventDefault();
      draft[prop] = !draft[prop];
      checkpoint?.(snapshot());
      controls();
      position();
    }
  }

  field.onkeydown = dock.onkeydown = keys;
  field.onkeyup = dock.onkeyup = e => e.stopPropagation();
  field.onwheel = dock.onwheel = e => e.stopPropagation();
  position();
  document.addEventListener("pointerdown", outside, true);
  window.addEventListener("resize", onResize);
  field.focus({ preventScroll: true });
  field.setSelectionRange(field.value.length, field.value.length);
  return () => finish(true);
}
