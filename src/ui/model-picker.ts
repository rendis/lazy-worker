import type { ProviderTemplate } from "../bridge/desktop";
import { messages, type Message } from "../i18n/messages";
import { h, icon } from "./dom";
import { focusShown, only, setHidden } from "./motion";
import { iconButton, textField } from "./ui";

/** The error code of a failed call when the interface has words for it. */
export function errorKey(error: unknown, fallback: Message): Message {
  return typeof error === "string" && Object.prototype.hasOwnProperty.call(messages.en, error) ? error as Message : fallback;
}

/** Model ids use letters, digits, and a few signs, as `check_model` in `src-tauri/src/providers/settings.rs` accepts. */
const modelSigns = /[^A-Za-z0-9._\-:/@[\]~+]/g;
const typeOwnValue = "\u0000type";

/** What a `ModelPicker` offers. */
export type ModelChoices = {
  label: string;
  /** The template's models, first in a small Recommended group. */
  recommended: string[];
  /** The provider's list, in its order. */
  options: string[];
  value: string;
  /** Names the choice that keeps no model of its own. */
  empty?: string;
  disabled: boolean;
  /** Shows a loading row while the full list is on its way. */
  loading?: string;
  /** A line over the list, such as why only the saved and recommended models show. */
  note?: string;
};

let pickers = 0;
/** A provider may list thousands of models. The list shows this many matches, and typing narrows it. */
const shownMatches = 300;
const unique = (list: string[]) => [...new Set(list.filter(Boolean))];

/**
 * A model id in words a person reads: "~anthropic/claude-opus-4-1[1m]" is "Claude Opus 4.1 · 1M". It only reshapes the id
 * (no vendor, dashes to spaces, version digits joined, capitals), so it never needs a list of models. The id stays in the
 * tip of the field and in each option, and the free field of "Type a model name…" shows it as it is.
 */
export function modelName(id: string): string {
  let rest = id.replace(/^~/, "");
  rest = rest.slice(rest.lastIndexOf("/") + 1);
  const context = /\[(\d+)([km])\]$/i.exec(rest);
  rest = rest.replace(/\[[^\]]*\]$/, "");
  const words: string[] = [];
  for (const part of rest.split(/[-_:\s]+/).filter(Boolean)) {
    const last = words[words.length - 1];
    if (/^\d{1,2}$/.test(part) && last && /^\d{1,2}(\.\d+)*$/.test(last)) words[words.length - 1] = `${last}.${part}`;
    else words.push(part);
  }
  if (!words.length) return id;
  const named = words.map((word, index) => index === 0 && /^[a-z]{1,3}$/.test(word) ? word.toUpperCase() : word.charAt(0).toUpperCase() + word.slice(1));
  return named.join(" ") + (context ? ` · ${context[1]}${context[2].toUpperCase()}` : "");
}

/** The models a template's guide names, for each side. */
export function recommendedModels(template: ProviderTemplate | undefined): { anthropic: string[]; responses: string[] } {
  if (!template) return { anthropic: [], responses: [] };
  const { opus, sonnet, haiku, codex } = template.models;
  return {
    anthropic: unique([opus, sonnet, haiku, ...(template.anthropicUrl ? template.modelList : [])]),
    responses: unique([codex, ...(template.responsesUrl ? template.modelList : [])]),
  };
}

/**
 * A model choice: a combobox that filters the list as the user types, plus "Type a model name…", which
 * swaps it for a free field. The current value stays at the top, then the template's models, then the rest.
 * The list opens below the field, or above it when the scroll area has more room there, and never past it.
 */
export class ModelPicker {
  readonly root: HTMLElement;
  private readonly combo: HTMLInputElement;
  private readonly control: HTMLElement;
  private readonly popup: HTMLElement;
  private readonly count: HTMLElement;
  private readonly list: HTMLElement;
  private readonly field: HTMLInputElement;
  private readonly back: HTMLButtonElement;
  private readonly backTip: HTMLElement;
  private readonly id = `model-picker-${++pickers}`;
  private choices: ModelChoices = { label: "", recommended: [], options: [], value: "", disabled: false };
  private typing = false;
  private open = false;
  private query = "";
  private active: HTMLElement | null = null;
  private listed = "";
  private area: HTMLElement | null = null;
  private options = 0;
  private readonly place = () => this.position();

  constructor(private readonly translate: (key: Message) => string, private readonly onChange: (value: string) => void) {
    this.combo = h("input", {
      class: "model-combo-input", type: "text", role: "combobox", "aria-autocomplete": "list", "aria-expanded": "false",
      "aria-haspopup": "listbox", "aria-controls": `${this.id}-list`, autocomplete: "off", spellcheck: "false", maxlength: "128",
    });
    this.control = h("span", { class: "select-control model-combo-control" }, this.combo, icon("chevron-down"));
    this.count = h("p", { class: "model-count", role: "status", id: `${this.id}-count` });
    this.list = h("div", { class: "model-list", role: "listbox", id: `${this.id}-list`, "aria-describedby": `${this.id}-count` });
    this.popup = h("div", { class: "popover model-popup", "aria-hidden": "true" }, this.count, this.list);
    this.field = (textField({ class: "model-field", attributes: { type: "text", autocomplete: "off", spellcheck: "false", maxlength: "128", hidden: true } }) as HTMLInputElement);
    const back = iconButton({ icon: "list", label: "" });
    this.back = back.button;
    this.backTip = back.root;
    setHidden(this.backTip, true);
    this.root = h("span", { class: "model-picker" }, h("span", { class: "model-combo" }, this.control, this.popup),
      this.field, this.backTip);

    this.combo.addEventListener("focus", () => this.combo.select());
    this.combo.addEventListener("click", () => {
      if (this.open) return;
      this.openList("");
      this.combo.select();
    });
    this.combo.addEventListener("input", () => {
      if (!this.open) this.openList(this.combo.value);
      else {
        this.query = this.combo.value;
        this.renderList(true);
      }
    });
    this.combo.addEventListener("keydown", event => {
      if (event.isComposing) return;
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        if (!this.open) {
          this.openList("");
          return;
        }
        this.move(event.key === "ArrowDown" ? 1 : -1);
      } else if (event.key === "Enter" && this.open) {
        event.preventDefault();
        if (this.active) this.choose(this.active);
      } else if (event.key === "Escape" && this.open) {
        // Escape closes the list only. The modal stays open.
        event.preventDefault();
        event.stopPropagation();
        this.closeList();
      } else if (event.key === "Tab") this.closeList();
    });
    this.combo.addEventListener("blur", () => this.closeList());
    // A click on an option keeps the focus in the field, so the field's blur does not close the list first.
    this.list.addEventListener("pointerdown", event => event.preventDefault());
    this.list.addEventListener("click", event => {
      const option = (event.target as Element).closest<HTMLElement>("[role=option]");
      if (option) this.choose(option);
    });
    this.list.addEventListener("pointermove", event => {
      const option = (event.target as Element).closest<HTMLElement>("[role=option]");
      if (option && option !== this.active) this.highlight(option, false);
    });

    // Only the signs of a model id can reach the field.
    this.field.addEventListener("input", () => {
      const clean = this.field.value.replace(modelSigns, "");
      if (clean !== this.field.value) this.field.value = clean;
    });
    this.field.addEventListener("change", () => {
      this.choices.value = this.field.value.trim();
      this.onChange(this.choices.value);
    });
    this.back.addEventListener("click", () => {
      this.typing = false;
      this.show();
      focusShown(this.combo);
    });
  }

  set(choices: ModelChoices): void {
    this.choices = { ...choices, recommended: unique(choices.recommended) };
    if (!this.open) this.combo.value = this.shown();
    else if (this.signature() !== this.listed) this.renderList(false);
    if (!this.typing) this.field.value = choices.value;
    this.combo.title = this.choices.value || this.shown();
    this.combo.setAttribute("aria-label", choices.label);
    this.list.setAttribute("aria-label", choices.label);
    this.field.setAttribute("aria-label", choices.label);
    this.combo.placeholder = this.translate("modelSearch");
    const back = this.translate("modelChoose");
    this.backTip.dataset.tip = back;
    this.back.setAttribute("aria-label", back);
    for (const control of [this.combo, this.field, this.back]) control.disabled = choices.disabled;
    if (choices.disabled) this.closeList();
    this.show();
  }

  reset(): void {
    this.typing = false;
    this.closeList();
    this.show();
  }

  /** What the open list shows. A long list compares by its length and its ends, not id by id. */
  private signature(): string {
    const { recommended, options, value, empty, loading, note } = this.choices;
    return JSON.stringify([recommended, options.length, options[0], options[options.length - 1], value, empty, loading, note,
      this.translate("modelType")]);
  }

  /** The text of the closed field: the model, or the name of the choice that keeps none. */
  private shown(): string {
    return this.choices.value ? modelName(this.choices.value) : this.choices.empty || "";
  }

  private show(): void {
    const choice = this.control.parentElement!;
    only([choice, this.field, this.backTip], this.typing ? [this.field, this.backTip] : [choice]);
  }

  private openList(query: string): void {
    if (this.choices.disabled) return;
    this.open = true;
    this.query = query;
    this.area = this.root.closest<HTMLElement>(".proxy-modal-body") ?? this.root.closest("main");
    this.area?.addEventListener("scroll", this.place, { passive: true });
    window.addEventListener("resize", this.place);
    // The list opens first, so the highlight can scroll within its real height.
    this.position();
    this.popup.toggleAttribute("data-open", true);
    this.popup.setAttribute("aria-hidden", "false");
    this.combo.setAttribute("aria-expanded", "true");
    this.renderList(query !== "");
  }

  private closeList(): void {
    if (!this.open) return;
    this.open = false;
    this.area?.removeEventListener("scroll", this.place);
    window.removeEventListener("resize", this.place);
    this.popup.removeAttribute("data-open");
    this.popup.setAttribute("aria-hidden", "true");
    this.combo.setAttribute("aria-expanded", "false");
    this.highlight(null, false);
    this.combo.value = this.shown();
    this.combo.title = this.choices.value || this.combo.value;
  }

  /** Opens below the field, or above it when the scroll area has more room there. */
  private position(): void {
    if (!this.open) return;
    const bounds = this.area?.getBoundingClientRect() ?? { top: 0, bottom: window.innerHeight };
    const anchor = this.control.getBoundingClientRect();
    const below = bounds.bottom - anchor.bottom;
    const above = anchor.top - bounds.top;
    const up = below < 180 && above > below;
    this.popup.toggleAttribute("data-above", up);
    this.popup.style.setProperty("--model-popup-height", `${Math.max(96, Math.min(320, (up ? above : below) - 10))}px`);
  }

  private option(value: string, text: string, current: boolean): HTMLElement {
    // A model shows by its name, and its id is the tip.
    const named = value && value === text ? modelName(value) : text;
    const node = h("div", {
      class: "model-option", role: "option", id: `${this.id}-option-${++this.options}`,
      "aria-selected": "false", "data-value": value, title: value && value !== typeOwnValue ? value : text,
    }, named);
    if (current) node.setAttribute("data-current", "");
    return node;
  }

  private group(label: Message, options: HTMLElement[]): HTMLElement {
    const head = `${this.id}-${label}`;
    return h("div", { role: "group", class: "model-group", "aria-labelledby": head },
      h("span", { class: "model-group-label", id: head }, this.translate(label)), ...options);
  }

  /** Builds the matches. `first` marks the first match, so Enter takes it. */
  private renderList(first: boolean): void {
    const { recommended, options, value, empty, loading, note } = this.choices;
    this.listed = this.signature();
    // Each word the user types must appear in the id, in any order: "qwen coder" finds "qwen/qwen-3-coder".
    const filter = this.query.trim().toLowerCase();
    const words = filter.split(/\s+/).filter(Boolean);
    const matches = (id: string) => words.every(word => id.toLowerCase().includes(word) || modelName(id).toLowerCase().includes(word));
    const rest = unique(options).filter(id => id !== value && !recommended.includes(id));
    const total = unique([value, ...recommended, ...rest]).length;
    const top: HTMLElement[] = [];
    if (empty !== undefined && matches(empty)) top.push(this.option("", empty, value === ""));
    if (value && matches(value)) top.push(this.option(value, value, true));
    const picked = recommended.filter(id => id !== value && matches(id)).map(id => this.option(id, id, false));
    const found = rest.filter(matches);
    const others = found.slice(0, shownMatches).map(id => this.option(id, id, false));
    const typeOwn = this.option(typeOwnValue, this.translate("modelType"), false);
    typeOwn.classList.add("model-type-own");
    const groups = picked.length && others.length
      ? [this.group("modelRecommended", picked), this.group("modelAll", others)]
      : picked.length ? [this.group("modelRecommended", picked)] : others;
    // The full list may still be on its way. Its row is no option, so the keys pass over it.
    const waiting = loading ? [h("div", { class: "model-loading", "aria-hidden": "true" }, loading)] : [];
    this.list.replaceChildren(...top, ...groups, ...waiting, typeOwn);
    const shown = (value && matches(value) ? 1 : 0) + picked.length + found.length;
    let text = "";
    if (filter) text = shown ? this.translate("modelMatches").replace("{count}", String(shown)).replace("{total}", String(total))
      : this.translate("modelNone");
    else if (total) text = this.translate(total === 1 ? "modelCountOne" : "modelCount").replace("{count}", String(total));
    if (found.length > shownMatches) text += ` · ${this.translate("modelNarrow")}`;
    text = [loading, note, text].filter(Boolean).join(" · ");
    this.count.textContent = text;
    setHidden(this.count, !text);
    this.list.scrollTop = 0;
    const candidates = [...this.list.querySelectorAll<HTMLElement>("[role=option]")];
    this.highlight(first ? candidates[0] ?? null : candidates.find(node => node.hasAttribute("data-current")) ?? null, true);
  }

  private move(step: number): void {
    const candidates = [...this.list.querySelectorAll<HTMLElement>("[role=option]")];
    if (!candidates.length) return;
    const index = this.active ? candidates.indexOf(this.active) : -1;
    const next = index < 0 ? (step > 0 ? 0 : candidates.length - 1) : Math.min(candidates.length - 1, Math.max(0, index + step));
    this.highlight(candidates[next], true);
  }

  private highlight(option: HTMLElement | null, scroll: boolean): void {
    this.active?.setAttribute("aria-selected", "false");
    this.active = option;
    if (!option) {
      this.combo.removeAttribute("aria-activedescendant");
      return;
    }
    option.setAttribute("aria-selected", "true");
    this.combo.setAttribute("aria-activedescendant", option.id);
    if (!scroll) return;
    const top = option.offsetTop;
    const bottom = top + option.offsetHeight;
    if (top < this.list.scrollTop) this.list.scrollTop = top;
    else if (bottom > this.list.scrollTop + this.list.clientHeight) this.list.scrollTop = bottom - this.list.clientHeight;
  }

  private choose(option: HTMLElement): void {
    const value = option.dataset.value ?? "";
    if (value === typeOwnValue) {
      const typed = this.query.replace(modelSigns, "");
      this.closeList();
      this.typing = true;
      this.field.value = typed || this.choices.value;
      this.show();
      focusShown(this.field);
      return;
    }
    this.closeList();
    if (value !== this.choices.value) {
      this.choices.value = value;
      this.combo.value = this.shown();
      this.combo.title = value || this.combo.value;
      this.onChange(value);
    }
  }
}
