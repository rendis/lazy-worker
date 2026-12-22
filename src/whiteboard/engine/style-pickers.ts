/** The rows and pickers that change the style of a tool or of the selection: colors, widths, lines, fills, text and borders. */
import {
  AlignLeft,
  Blend,
  CaseSensitive,
  CornerDownRight,
  Slash as DiagonalLine,
  History,
  Minus,
  PaintBucket,
  Palette,
  PenTool,
  Pin,
  Plus,
  Shapes,
  Spline,
  Square,
  Type,
} from "lucide";
import { hideNow } from "../../ui/motion";
import { tr } from "../words";
import { revealOptions, segment } from "./bar-motion";
import {
  cmdLabel,
  colorLabel,
  LASER_PALETTE,
  type LucideNode,
  PALETTE,
  PAPER_COLORS,
  PIN_LIMIT,
  presetsFor,
  RADIUS_ICON,
  SHAPE_SPECS,
  SIZE_PRESETS,
  strokeIcon,
  strokeLabel,
  THICKNESS_ICON,
  tipIcon,
  tipLabel,
  widthSample,
} from "./commands";
import { opposite } from "./contrast";
import { clamp, svg } from "./geometry";
import { button, divider, el } from "./panel-parts";
import { sizeRange } from "./tool-size";
import type { ArrowPathKind, ArrowTipKind, NoteObject, ShapeKind, ShapeObject, StrokeDash, TextObject } from "./types";
import { formatBar } from "./writing";

/** What the pickers need of the workspace: its panel and its selection strip, the colors it keeps, and what follows a choice. */
export type StylePickerHost = {
  menu: HTMLElement;
  context: HTMLElement;
  /** The pinned colors of each tool. The pickers edit them in place. */
  pins: Record<string, string[]>;
  recent: () => string[];
  /** The panel that is open now, if any. */
  popup: () => string;
  show: (panel: string, anchor: HTMLElement, render: () => void) => void;
  close: () => void;
  hint: (control: HTMLElement) => void;
  dismissHint: () => void;
  toast: (text: string) => void;
  persist: () => void;
  trackColor: (color: string) => void;
  /** The change with the paper that its colors were chosen on. */
  chosenColors: (style: Record<string, unknown>, patch: Record<string, unknown>) => Record<string, unknown>;
  toolbar: () => void;
};

export function stylePickers({ menu, context, pins, recent, popup, show, close, hint, dismissHint, toast, persist, trackColor, chosenColors, toolbar }: StylePickerHost) {
  function picker(
    bar: HTMLElement,
    label: string,
    iconDef: LucideNode,
    panel: string,
    render: () => void,
  ): HTMLButtonElement {
    const b = button(label, iconDef, () => {
      dismissHint();
      if (popup() === panel) close();
      else show(panel, b, render);
    });
    b.className = "sample-picker";
    b.dataset.picker = panel;
    if (popup() === panel) b.classList.add("active");
    b.title = `${label} · ${tr("wbSeeOptions")}`;
    bar.append(b);
    return b;
  }

  function heading(text: string): void {
    menu.append(el("h3", text));
  }

  function row(label: string, control: HTMLElement): HTMLLabelElement {
    const r = el("label", label);
    r.append(control);
    menu.append(r);
    return r;
  }

  function choose(label: string, value: string, choices: Record<string, string>, fn: (v: string) => void): void {
    const sel = el("select");
    for (const [k, v] of Object.entries(choices)) sel.add(new Option(v, k));
    sel.value = value;
    sel.onchange = () => fn(sel.value);
    row(label, sel);
  }

  function number(
    label: string,
    value: number,
    min: number,
    max: number,
    step: number,
    fn: (v: number) => void,
    range = false,
    unit = "",
    live?: (v: number) => void,
  ): void {
    const input = el("input");
    input.type = range ? "range" : "number";
    input.min = String(min);
    input.max = String(max);
    input.step = String(step);
    input.value = String(value);
    const r = row(label, input);
    if (range) {
      const out = el("small");
      out.style.inlineSize = unit ? "6ch" : "4ch";
      r.append(out);
      input.setAttribute("aria-label", label);
      if (unit) r.className = "duration-row";
      const updateOut = (isLive: boolean) => {
        if (isLive) live?.(input.valueAsNumber);
        out.textContent = unit
          ? `${input.valueAsNumber.toFixed(2).replace(".", ",")} ${unit}`
          : input.value;
        input.setAttribute("aria-valuetext", out.textContent);
      };
      input.oninput = () => updateOut(true);
      updateOut(false);
    }
    input.onchange = () => {
      const next = clamp(Number(input.value), min, max);
      input.value = String(next);
      fn(next);
    };
  }

  function toggle(label: string, value: boolean, fn: (v: boolean) => void): HTMLLabelElement {
    const input = el("input");
    input.type = "checkbox";
    input.checked = value;
    input.onchange = () => fn(input.checked);
    return row(label, input);
  }

  function colors(
    label: string,
    value: string | null,
    fn: (hex: string) => void,
    presets: readonly string[] = PALETTE,
    baseRow?: HTMLElement,
  ): HTMLDivElement {
    const input = el("input");
    input.type = "color";
    input.value = value || "#222523";
    const r = row(label, input);
    const hex = el("input");
    hex.value = value || "";
    if (!value) hex.placeholder = tr("wbMixed");
    hex.setAttribute("aria-label", `${label} HEX`);
    r.className = "color-row";
    input.setAttribute("aria-label", label);
    r.append(hex);

    const chips = el("div", null, "chips swatches");
    const apply = (raw: string) => {
      if (!/^#[a-f0-9]{6}$/i.test(raw)) {
        toast(tr("wbHexInvalid"));
        return;
      }
      const c = raw.toLowerCase();
      trackColor(c);
      input.value = hex.value = c;
      fn(c);
      persist();
      for (const b of Array.from(chips.children)) {
        b.classList.toggle("chosen", (b as HTMLElement).dataset.color === c);
      }
    };
    input.onchange = () => apply(input.value);
    hex.onchange = () => apply(hex.value.startsWith("#") ? hex.value : `#${hex.value}`);

    const base: readonly string[] = presets.length ? presets : PAPER_COLORS;
    const historyColors = [...new Set(recent().map(c => c.toLowerCase()))].filter(c => !base.includes(c));
    const swatch = (c: string) => {
      const b = button(colorLabel(c), null, () => apply(c));
      b.replaceChildren();
      b.dataset.color = c;
      b.className = `swatch${value === c ? " chosen" : ""}`;
      b.style.background = c;
      return segment(b, "swatch");
    };
    chips.append(...presets.map(swatch));

    if (presets === LASER_PALETTE) {
      const strip = el("div", null, "laser-colors");
      r.firstChild?.remove();
      strip.append(chips, r);
      menu.append(strip);
    } else {
      if (presets.length) {
        chips.classList.add("drawing-colors");
        menu.append(chips);
      }
      const header = menu.querySelector("h3");
      if ((popup() === "paper" || popup() === "color") && historyColors.length && header) {
        const deck = el("div", null, "color-deck");
        const basic = baseRow || chips;
        const recentChips = el("div", null, "chips swatches");
        recentChips.append(...historyColors.map(swatch));
        basic.replaceWith(deck);
        deck.append(basic, recentChips);
        recentChips.inert = true;
        const toggleRecent = button(
          tr("wbElementsRecent"),
          History,
          b => {
            const showRecent = recentChips.inert;
            recentChips.inert = !showRecent;
            basic.inert = showRecent;
            b.setAttribute("aria-pressed", String(showRecent));
            revealOptions(showRecent ? recentChips : basic);
          },
          true,
        );
        toggleRecent.setAttribute("aria-pressed", "false");
        header.append(toggleRecent);
      }
    }
    return chips;
  }

  function fillColors(s: Record<string, unknown>, update: (patch: Record<string, unknown>) => void): void {
    const isText = s.type === "text";
    const fillVal = typeof s.fill === "string" ? s.fill : "none";
    const chips = colors(
      isText ? tr("wbBackgroundColor") : tr("wbFillColor"),
      fillVal === "none" ? "#ffffff" : fillVal,
      fill => update(isText ? { fill } : { fill, filled: true }),
    );
    const clear = button(tr("wbNoFill"), null, () => {
      for (const b of Array.from(chips.children)) b.classList.toggle("chosen", b === clear);
      update(isText ? { fill: "none" } : { filled: false });
    });
    clear.replaceChildren();
    clear.className = "swatch transparent";
    chips.prepend(segment(clear, "swatch"));
    if (isText ? !fillVal || fillVal === "none" : !s.filled) {
      chips.querySelector(".chosen")?.classList.remove("chosen");
      clear.classList.add("chosen");
    }
  }

  function showColorPicker(
    b: HTMLElement,
    type: string,
    s: Record<string, unknown>,
    key: string,
    apply: (patch: Record<string, unknown>) => void,
  ): void {
    if (popup() === "color") {
      close();
      return;
    }
    show("color", b, () => {
      const title = cmdLabel(type);
      heading(`${tr("wbColor")} · ${title}`);
      const fixed = pins[type] ?? (pins[type] = [...PALETTE.slice(0, PIN_LIMIT)]);
      const currentColor = () => String(s[key] || "#222523").toLowerCase();
      const pinBtn = button(
        `${tr("wbPinTo")} ${title}`,
        Pin,
        () => {
          if (fixed.length >= PIN_LIMIT || fixed.includes(currentColor())) return;
          fixed.unshift(currentColor());
          persist();
          close();
          toolbar();
        },
        true,
      );
      const group = el("div", null, "pin-row");
      const limitHint = el("small", tr("wbPinLimit"));

      const refreshPins = () => {
        pinBtn.disabled = fixed.length >= PIN_LIMIT || fixed.includes(currentColor());
        group.replaceChildren(el("span", `${tr("wbPinned")} ${fixed.length}/${PIN_LIMIT}`));
        for (const c of fixed) {
          const remove = button(`${tr("wbRemove")} ${colorLabel(c)}`, Minus, () => {
            fixed.splice(fixed.indexOf(c), 1);
            persist();
            toolbar();
            refreshPins();
          });
          remove.style.setProperty("--pigment", c);
          group.append(remove);
        }
        hideNow(limitHint, fixed.length < PIN_LIMIT);
      };

      colors(
        tr("wbColor"),
        currentColor(),
        color => {
          const patch = chosenColors(s, { [key]: color });
          Object.assign(s, patch);
          apply(patch);
          refreshPins();
        },
        presetsFor(type),
      );
      refreshPins();
      pinBtn.className = "item";
      menu.append(el("hr"), group, limitHint, pinBtn);
    });
  }

  function lineControls(
    bar: HTMLElement,
    s: Record<string, unknown>,
    apply: (patch: Record<string, unknown>) => void,
  ): void {
    const pathOptions: [ArrowPathKind, string, LucideNode][] = [
      ["straight", tr("wbPathStraight"), DiagonalLine],
      ["curve", tr("wbPathCurved"), Spline],
      ["elbow", tr("wbPathElbow"), CornerDownRight],
      ["free", tr("wbPathFreehand"), PenTool],
    ];
    function option(label: string, iconDef: LucideNode, key: string, value: string, keepOpen = false): HTMLButtonElement {
      const b = button(label, iconDef, () => {
        if (!keepOpen) close();
        if (s[key] === value) return;
        s[key] = value;
        apply({ [key]: value });
        if (keepOpen) {
          for (const item of Array.from(b.parentElement?.querySelectorAll("button") ?? [])) {
            item.setAttribute("aria-pressed", String(item === b));
          }
        }
      });
      b.setAttribute("aria-pressed", String(s[key] === value));
      return segment(b, key);
    }
    for (const [pathKind, label, iconDef] of pathOptions) {
      const b = option(label, iconDef, "path", pathKind);
      if (pathKind === "free") b.title = tr("wbPathFreehandHint");
      bar.append(b);
    }
    bar.append(divider());
    const headStart = (s.headStart as ArrowTipKind) ?? "none";
    const headEnd = (s.headEnd as ArrowTipKind) ?? "open";
    const ends = picker(bar, tr("wbTips"), tipIcon(headStart, headEnd), "tips", () => {
      const rows: ["headStart" | "headEnd", string][] = [
        ["headStart", tr("wbTipStart")],
        ["headEnd", tr("wbTipEnd")],
      ];
      const tipKinds: ArrowTipKind[] = ["none", "open", "filled", "dot"];
      for (const [key, label] of rows) {
        const tipRow = el("div", null, "tip-row");
        tipRow.append(el("span", label));
        for (const kind of tipKinds) {
          const iconDef = key === "headStart" ? tipIcon(kind, "none") : tipIcon("none", kind);
          tipRow.append(option(`${label} · ${tipLabel(kind)}`, iconDef, key, kind, true));
        }
        menu.append(tipRow);
      }
    });
    ends.title += ` · ${tr("wbTipStart")}: ${tipLabel(headStart)} · ${tr("wbTipEnd")}: ${tipLabel(headEnd)}`;
  }

  function sizeControl(
    bar: HTMLElement,
    type: string,
    s: Record<string, unknown>,
    apply: (patch: Record<string, unknown>) => void,
  ): void {
    const mm = type === "arrow" || type === "shape";
    const key = type === "focus" ? "radius" : "width";
    const label = mm ? tr("wbWidth") : type === "focus" ? tr("wbRadius") : tr("wbThickness");
    const value = Number(s[key] ?? 20);
    const display = mm ? Number(((value * 25.4) / 96).toFixed(2)) : value;
    const [min, max, step] = sizeRange(type);
    const sample = (n: number) =>
      widthSample(Math.min(12, type === "focus" ? n / 20 : type === "highlight" || type === "tape" ? n / 4 : n));
    const b = picker(bar, label, THICKNESS_ICON, "measure", () => {
      const widths = el("div", null, "chips widths");
      const extra = key !== "width" ? [] : type === "highlight" || type === "tape" ? [5, 48] : [0.5, 9];
      const values = [...new Set([...(SIZE_PRESETS[type] ?? [1, 2, 4]), ...extra])].sort((a, c) => a - c);
      for (const n of values) {
        const item = button(`${label} ${n} px`, null, () => {
          close();
          if (value !== n) apply({ [key]: n });
        });
        item.replaceChildren(sample(n));
        item.setAttribute("aria-pressed", String(n === value));
        widths.append(item);
      }
      menu.append(widths);
      number(label + (mm ? " (mm)" : " (px)"), display, min, max, step, v => {
        apply({ [key]: mm ? (v * 96) / 25.4 : v });
        for (const item of Array.from(widths.children)) item.setAttribute("aria-pressed", "false");
      });
    });
    b.title = `${label} · ${display}${mm ? " mm" : " px"}`;
  }

  function colorControl(
    bar: HTMLElement,
    type: string,
    s: Record<string, unknown>,
    apply: (patch: Record<string, unknown>) => void,
  ): void {
    const key = "color";
    const label =
      type === "arrow"
        ? tr("wbArrowColor")
        : type === "shape"
          ? tr("wbOutline")
          : tr("wbColor");
    const current = String(s[key] || "#272923");
    const swatch = picker(bar, label, Palette, "swatches", () => {
      const presets = type === "pencil" ? PALETTE : presetsFor(type);
      for (const c of new Set([...(pins[type] ?? []), ...presets])) {
        const b = button(colorLabel(c), null, () => {
          close();
          trackColor(c);
          if (s[key] !== c) apply(chosenColors(s, { [key]: c }));
          persist();
        });
        b.replaceChildren();
        b.className = `swatch${s[key] === c ? " chosen" : ""}`;
        b.style.background = c;
        menu.append(b);
      }
      menu.append(button(tr("wbPickColor"), Plus, anchor => showColorPicker(anchor, type, s, key, apply)));
    });
    swatch.replaceChildren(el("i"));
    swatch.style.setProperty("--pigment", current);
    swatch.title = `${label} · ${current}`;
  }

  function textColorControl(
    bar: HTMLElement,
    type: string,
    s: Record<string, unknown>,
    key: "textColor" | "fill",
    apply: (patch: Record<string, unknown>) => void,
  ): void {
    const ink = key === "textColor";
    const label = ink ? tr("wbTextColor") : tr("wbBackgroundColor");
    const value = String(s[key] || (ink ? "#272923" : "none"));
    const pinned = (ink && type === "text") || (!ink && type === "note");
    const b = picker(bar, label, Type, ink ? "ink" : "text-fill", () => {
      if (!ink && type === "text") {
        fillColors({ ...s, type }, apply);
        return;
      }
      const presets = pinned ? [...new Set([...(pins[type] ?? []), ...presetsFor(type)])].slice(0, 6) : PALETTE;
      const chips = colors(
        label,
        value,
        c => {
          const patch = chosenColors(s, { [key]: c });
          Object.assign(s, patch);
          apply(patch);
        },
        presets,
      );
      if (pinned) {
        chips.append(
          button(tr("wbManagePins"), Pin, () => {
            const anchor = bar.querySelector<HTMLElement>(`[data-picker="${b.dataset.picker}"]`);
            showColorPicker(anchor || b, type, s, key, apply);
          }),
        );
      }
    });
    b.classList.add(ink ? "text-ink" : "text-paper");
    b.style.setProperty("--pigment", value === "none" ? "var(--clear-paper)" : value);
    b.style.setProperty("--letter", ink ? "currentColor" : value === "none" ? "#182128" : opposite(value));
    b.title = `${label} · ${value === "none" ? tr("wbNoFill") : value}`;
    b.oncontextmenu = event => {
      event.preventDefault();
      if (pinned) showColorPicker(b, type, s, key, apply);
      else b.click();
    };
  }

  function fontSizeControl(bar: HTMLElement, size: number, apply: (patch: Record<string, unknown>) => void): void {
    const display = (n: number) => String(n).replace(".", ",");
    const b = picker(bar, tr("wbFontSize"), Type, "font-size", () => {
      const list = el("div", null, "font-sizes");
      const sizes = [
        ...new Set([
          6, 8, 9, 10, 11, 12, 14, 16, 18, 20, 22, 24, 28, 32, 36, 40, 48, 56, 64, 72, 96, 120, 144, 192, 240, size,
        ]),
      ].sort((a, c) => a - c);
      const chooseSize = (n: number) => {
        close();
        if (size !== n) apply({ size: n });
      };
      for (const n of sizes) {
        const item = button(display(n), null, () => chooseSize(n));
        item.setAttribute("aria-pressed", String(n === size));
        list.append(item);
      }
      const custom = el("input");
      custom.type = "text";
      custom.inputMode = "decimal";
      custom.placeholder = tr("wbOtherSize");
      custom.title = tr("wbOtherSizeHint");
      custom.setAttribute("aria-label", tr("wbCustomSize"));
      custom.onkeydown = event => {
        if (event.key !== "Enter") return;
        event.preventDefault();
        const n = Number(custom.value.trim().replace(",", "."));
        if (n >= 6 && n <= 240 && Number.isInteger(n * 2)) chooseSize(n);
        else toast(tr("wbFontSizeInvalid"));
      };
      menu.append(list, custom);
      const selected = list.querySelector<HTMLElement>("[aria-pressed=true]");
      if (selected) list.scrollTop = selected.offsetTop - (list.clientHeight - selected.offsetHeight) / 2;
    });
    b.replaceChildren(display(size));
    b.title = `${tr("wbFontSize")} · ${display(size)}`;
  }

  function textBorderControl(
    bar: HTMLElement,
    s: Record<string, unknown>,
    apply: (patch: Record<string, unknown>) => void,
  ): void {
    const width = Number(s.borderWidth ?? 0);
    const color = String(s.borderColor ?? "#222523");
    const dash = ((s.borderDash as StrokeDash) ?? "solid") as StrokeDash;
    const b = picker(bar, tr("wbTextBorder"), Square, "text-border", () => {
      const choices = el("div", null, "chips widths");
      for (const key of ["solid", "dash", "dot"] as const) {
        const choice = button(strokeLabel(key), strokeIcon(key), () => {
          if (choice.getAttribute("aria-pressed") === "true") return;
          for (const item of Array.from(choices.children)) item.setAttribute("aria-pressed", String(item === choice));
          apply({ borderDash: key });
        });
        choice.setAttribute("aria-pressed", String(dash === key));
        choices.append(segment(choice, "border-dash"));
      }
      menu.append(choices);
      number(tr("wbThicknessPx"), width, 0, 4, 0.5, borderWidth => apply({ borderWidth }), true);
      colors(tr("wbBorderColor"), color, borderColor => apply({ borderColor }));
    });
    const iconEl = b.querySelector("svg");
    if (iconEl) {
      iconEl.style.strokeWidth = width && dash === "dot" ? "3.5" : "2.5";
      if (!width) iconEl.append(svg("path", { d: "M3 21L21 3" }));
      else iconEl.setAttribute("stroke-dasharray", { solid: "none", dash: "5 4", dot: "0.1 5.6" }[dash]);
    }
    b.title = `${tr("wbTextBorder")} · ${width ? `${strokeLabel(dash)} · ${width} px · ${color}` : tr("wbNoBorder")}`;
  }

  function textControls(
    bar: HTMLElement,
    type: string,
    s: Record<string, unknown>,
    apply: (patch: Record<string, unknown>) => void,
  ): void {
    const start = bar.childElementCount;
    if (!s.language) {
      textColorControl(bar, type, s, "textColor", apply);
      textColorControl(bar, type, s, "fill", apply);
    }
    fontSizeControl(bar, Number(s.size ?? 20), apply);
    if (type === "text") textBorderControl(bar, s, apply);
    const textPicker = (section: "font" | "paragraph", label: string, iconDef: LucideNode) => {
      picker(bar, label, iconDef, section, () => {
        const update = (patch: Partial<ShapeObject | TextObject | NoteObject>) => {
          apply(patch as Record<string, unknown>);
          if ("font" in patch) close();
        };
        menu.append(formatBar({ ...s, type } as unknown as ShapeObject | TextObject | NoteObject, update, undefined, section));
      });
    };
    textPicker("font", tr("wbTypography"), CaseSensitive);
    if (!s.language) textPicker("paragraph", tr("wbParagraph"), AlignLeft);
    for (const child of Array.from(bar.children).slice(start)) hint(child as HTMLElement);
  }

  function styleControls(
    bar: HTMLElement,
    type: string,
    style: Record<string, unknown>,
    apply: (patch: Record<string, unknown>) => void,
  ): void {
    const s = { ...style };
    if (type === "note" || type === "text") {
      textControls(bar, type, s, apply);
      return;
    }
    if (type === "arrow") lineControls(bar, s, apply);
    if (pins[type]) colorControl(bar, type, s, apply);
    if (SIZE_PRESETS[type]) sizeControl(bar, type, s, apply);
    if (type === "shape" || type === "arrow") {
      const currentDash = ((s.dash as StrokeDash) ?? "solid") as StrokeDash;
      const dashBtn = picker(bar, tr("wbStroke"), strokeIcon(currentDash), "stroke", () => {
        for (const key of ["solid", "dash", "dot"] as const) {
          const b = button(strokeLabel(key), strokeIcon(key), () => {
            close();
            if (s.dash !== key) apply({ dash: key });
          });
          b.setAttribute("aria-pressed", String(currentDash === key));
          menu.append(b);
        }
      });
      dashBtn.title = `${tr("wbStroke")} · ${strokeLabel(currentDash)}`;
      if (type === "arrow" ? s.path === "elbow" : s.shape === "round") {
        const label = type === "arrow" ? tr("wbElbowRadius") : tr("wbRadius");
        picker(bar, label, RADIUS_ICON, "radius", () =>
          number(label, Number(s.radius ?? 9), 0, 90, 1, radius => apply({ radius }), true),
        );
      }
    }
    if (type === "highlight") {
      picker(bar, tr("wbOpacity"), Blend, "opacity", () =>
        number(
          tr("wbOpacityPercent"),
          Math.round(Number(s.opacity ?? 0.38) * 100),
          5,
          95,
          1,
          n => apply({ opacity: n / 100 }),
          true,
        ),
      );
    }
    if (bar === context && (type === "highlight" || type === "tape")) {
      const straight = button(tr("wbStraightStroke"), DiagonalLine, () => {
        close();
        apply({ straight: !s.straight });
      });
      straight.setAttribute("aria-pressed", String(Boolean(s.straight)));
      bar.append(straight);
    }
    if (type === "shape") {
      if (bar === context) {
        const currentShape = (s.shape as ShapeKind) ?? "rect";
        const currentIcon = SHAPE_SPECS.find(sp => sp.id === currentShape)?.icon ?? Shapes;
        picker(bar, tr("wbShapeForm"), currentIcon, "shape", () => {
          for (const spec of SHAPE_SPECS) {
            const b = button(tr(spec.label), spec.icon, () => {
              close();
              apply({ shape: spec.id });
            });
            b.setAttribute("aria-pressed", String(spec.id === currentShape));
            menu.append(b);
          }
        });
      }
      picker(bar, tr("wbShapeFill"), PaintBucket, "fill", () => {
        fillColors(s, apply);
        number(
          tr("wbOpacityPercent"),
          Math.round(Number(s.fillOpacity ?? 0.1) * 100),
          0,
          100,
          1,
          v => apply({ fillOpacity: v / 100 }),
          true,
        );
      });
    }
  }

  return { choose, colors, fillColors, heading, number, picker, styleControls, toggle };
}
