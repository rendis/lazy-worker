import {
  desktop, type ProviderKeyHeader, type ProviderLogEntry, type ProviderServer, type ProviderServerState, type ProviderTemplate,
  type ProviderTest,
} from "./desktop";
import { messages, type Message } from "./messages";
import { anyIcon, card, enter, glide, leave, places } from "./cards";
import { disclosure, h, icon, setCollapse } from "./dom";
import { flowText, inTiming, reducedMotion } from "./motion";
import { sessionTimer, setSessionTimer } from "./session-timer";
import { mountWindow } from "./windows";

/** Provider servers on this Mac: their cards, the chips that add one, and the form in the shared modal. */
export type ProvidersHost = {
  translate(key: Message): string;
  quickStartHint(): string;
  refreshIcons(): void;
  fail(message: Message): void;
  /** The reason that this window may not change provider servers, or nothing when it may. */
  lockTip(): string | undefined;
  /** Shows the shared modal with the provider form. */
  openModal(trigger: HTMLElement): void;
  closeModal(): void;
  proxyPort(): number;
  /** The list or the state of the servers changed, so the client tools render again. */
  changed(): void;
  /** "Shared with your 3 Macs" for a server, or nothing while this Mac controls no device. */
  sharedNote(id: string): string;
};

/** The error code of a failed call when the interface has words for it. */
export function errorKey(error: unknown, fallback: Message): Message {
  return typeof error === "string" && Object.prototype.hasOwnProperty.call(messages.en, error) ? error as Message : fallback;
}

/** Model ids use letters, digits, and a few signs, as `check_model` in `src-tauri/src/providers/settings.rs` accepts. */
const modelSigns = /[^A-Za-z0-9._\-:/@[\]~+]/g;
const typeOwnValue = "\u0000type";

export function infoTip(text: string): HTMLElement {
  return h("span", { class: "tip option-info", tabindex: "0", role: "img", "data-tip": text, "aria-label": text }, icon("info"));
}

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
    this.field = h("input", {
      class: "field model-field", type: "text", autocomplete: "off", spellcheck: "false", maxlength: "128", hidden: true,
    });
    this.back = h("button", { type: "button", class: "icon-button" }, icon("list"));
    this.backTip = h("span", { class: "tip", hidden: true }, this.back);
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
      this.combo.focus();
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
    this.control.parentElement!.hidden = this.typing;
    this.field.hidden = !this.typing;
    this.backTip.hidden = !this.typing;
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
    else if (total) text = this.translate("modelCount").replace("{count}", String(total));
    if (found.length > shownMatches) text += ` · ${this.translate("modelNarrow")}`;
    text = [loading, note, text].filter(Boolean).join(" · ");
    this.count.textContent = text;
    this.count.hidden = !text;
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
      this.field.focus();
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

type Draft = {
  server: ProviderServer;
  template: ProviderTemplate;
  workspace: string;
  /** The saved server this form changes, or nothing for a new one. */
  saved: ProviderServerState | undefined;
  /** The saved key shows as Saved. Replace opens the field, and Remove asks first. */
  keyMode: "saved" | "enter" | "confirm";
  test: ProviderTest | "testing" | undefined;
  more: boolean;
  advanced: boolean;
  deleting: boolean;
  busy: boolean;
  error: Message | undefined;
  suggestion: number | null | undefined;
};

const otherIcons = ["server", "sparkles", "bot", "brain", "cpu", "cloud"];
/** One plain line about the provider of each chip, by chip: the family name in lower case, or the template id. */
const chipAbout: Record<string, Message> = {
  kimi: "providerAboutKimi", glm: "providerAboutGlm", deepseek: "providerAboutDeepseek", qwen: "providerAboutQwen",
  minimax: "providerAboutMinimax", openrouter: "providerAboutOpenrouter", ollama: "providerAboutOllama",
  lmstudio: "providerAboutLmstudio", vercel: "providerAboutVercel", other: "providerAboutOther",
};
/** What each plan of a family is, and its icon. */
const planAbout: Record<string, { note: Message; icon: string }> = {
  "qwen-token-plan": { note: "providerPlanQwenToken", icon: "box" },
  "qwen-pay-as-you-go": { note: "providerPlanQwenPayg", icon: "receipt" },
  "qwen-coding-plan": { note: "providerPlanQwenCoding", icon: "code" },
};
const firstPort = 8900;

function toServer(state: ProviderServerState): ProviderServer {
  const { on: _on, hasKey: _hasKey, sessions: _sessions, error: _error, ...server } = state;
  return server;
}

export function mountProviders(host: ProvidersHost) {
  const t = host.translate;
  const element = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
  const cards = element("proxy-server-cards");
  const passthrough = element("proxy-passthrough-card");
  const chips = element("provider-templates");
  const search = element<HTMLInputElement>("provider-add-search");
  const picker = mountWindow(element("provider-add-window"), element("provider-add-close"));
  /** What opened the window that adds a provider, so the form gives the focus back there. */
  let pickerFrom: HTMLElement | undefined;
  const empty = element("provider-empty");
  const panel = element("provider-panel");

  let templates: ProviderTemplate[] = [];
  let servers: ProviderServerState[] = [];
  let loaded = false;
  let shown = false;
  let lastHeading: { title: string; note: string; icon: string } | undefined;
  let requested = 0;
  /** When `servers` was read, so a card counts its time on between two reads. */
  let readAt = 0;
  let locked: string | undefined;
  let draft: Draft | undefined;
  const pending = new Set<string>();
  let log: ProviderLogEntry[] = [];
  /**
   * The lists the last Test of each saved server found, for this session, so the client tools offer them too.
   * `where` holds the addresses they came from: a server that moves lists again.
   */
  const lists = new Map<string, { where: string; anthropic: string[]; responses: string[] }>();
  const asked = new Set<string>();
  const where = (server: Pick<ProviderServer, "anthropicUrl" | "responsesUrl">) => JSON.stringify([server.anthropicUrl, server.responsesUrl]);
  function remember(id: string, server: ProviderServer, result: ProviderTest): void {
    if (id && result.ok) lists.set(id, { where: where(server), anthropic: result.anthropicModels, responses: result.responsesModels });
  }
  /** Words that change with the language, and the nodes that show them. */
  const words: [HTMLElement, Message, string?][] = [];
  function word<K extends keyof HTMLElementTagNameMap>(tag: K, key: Message, attributes: Record<string, string> = {}) {
    const node = h(tag, attributes);
    words.push([node, key]);
    return node;
  }
  function tipWord(key: Message): HTMLElement {
    const node = infoTip(t(key));
    words.push([node, key, "tip"]);
    return node;
  }

  const template = (id: string) => templates.find(entry => entry.id === id);
  /** The templates of a family, in their order, or the template alone. */
  const plans = (entry: ProviderTemplate) => entry.family ? templates.filter(other => other.family === entry.family) : [entry];
  /** A plan shows as "Qwen · Token Plan", so a card names it in full. */
  const templateName = (id: string) => {
    const entry = template(id);
    return entry?.family && entry.plan ? `${entry.family} · ${entry.plan}` : entry?.name ?? id;
  };

  // ---- The form --------------------------------------------------------------------------------

  const iconChoices = h("div", { class: "provider-icons", role: "group" }, ...otherIcons.map(name =>
    h("button", { type: "button", class: "icon-button", "data-icon": name, "aria-pressed": "false" }, anyIcon(name))));
  const iconRow = h("div", { class: "setting-row" }, icon("image"), word("span", "proxyIcon", { class: "setting-label" }), iconChoices);
  const name = h("input", { class: "field provider-field", type: "text", autocomplete: "off", spellcheck: "false", maxlength: "60", id: "provider-name" });
  const planInputs = h("div", { class: "segments radio-segments segment-icons provider-plans", role: "radiogroup", "aria-labelledby": "provider-plan-label" });
  const planTip = h("span", { class: "provider-plans-wrap" }, planInputs);
  const planNote = h("span", { class: "setting-note", id: "provider-plan-note" });
  planInputs.setAttribute("aria-describedby", "provider-plan-note");
  const planRow = h("div", { class: "setting-row provider-plan-row" }, icon("layers"),
    word("span", "providerPlan", { class: "setting-label", id: "provider-plan-label" }), planTip, planNote);
  const nameRow = h("div", { class: "setting-row" }, icon("tag"),
    word("label", "proxyName", { class: "setting-label", for: "provider-name" }), name);
  const workspace = h("input", {
    class: "field provider-field", type: "text", autocomplete: "off", spellcheck: "false", maxlength: "63", id: "provider-workspace",
  });
  const workspaceRow = h("div", { class: "setting-row" }, icon("building-2"),
    h("span", { class: "provider-label" }, word("label", "providerWorkspace", { class: "setting-label", for: "provider-workspace" }),
      tipWord("providerWorkspaceTip")),
    workspace);

  const anthropicUrl = h("input", {
    class: "field provider-field provider-url", type: "url", autocomplete: "off", spellcheck: "false", maxlength: "512",
    id: "provider-anthropic-url", placeholder: "https://…/anthropic",
  });
  const responsesUrl = h("input", {
    class: "field provider-field provider-url", type: "url", autocomplete: "off", spellcheck: "false", maxlength: "512",
    id: "provider-responses-url", placeholder: "https://…/v1",
  });
  const addresses = h("div", { class: "provider-block" },
    h("div", { class: "provider-block-head" }, word("h3", "providerAddresses"), word("span", "providerAddressesNote", { class: "setting-note" })),
    h("div", { class: "provider-line" },
      h("span", { class: "provider-label" },
        h("span", {}, word("label", "providerForClaudeCode", { class: "setting-label", for: "provider-anthropic-url" }),
          word("span", "providerAnthropicApi", { class: "setting-note" })),
        tipWord("providerAnthropicTip")),
      anthropicUrl),
    h("div", { class: "provider-line" },
      h("span", { class: "provider-label" },
        h("span", {}, word("label", "providerForCodex", { class: "setting-label", for: "provider-responses-url" }),
          word("span", "providerResponsesApi", { class: "setting-note" })),
        tipWord("providerResponsesTip")),
      responsesUrl));

  const key = h("input", {
    class: "field provider-field", type: "password", autocomplete: "off", spellcheck: "false", id: "provider-key",
  });
  const keyNote = h("span", { class: "setting-note" });
  const savedKey = h("span", { class: "provider-key-saved" }, icon("check"), word("span", "providerKeySaved"));
  const replace = word("button", "providerKeyReplace", { type: "button", class: "text-link" });
  const removeKey = word("button", "providerKeyRemove", { type: "button", class: "text-link danger-link" });
  const keepKey = word("button", "cancel", { type: "button", class: "text-link" });
  const savedLinks = h("span", { class: "provider-key-links" }, savedKey, replace, removeKey);
  const confirmKey = h("span", { class: "provider-key-links" },
    word("span", "providerKeyRemoveConfirm", { class: "setting-note provider-warning" }),
    word("button", "providerKeyRemove", { type: "button", class: "text-link danger-link", "data-confirm-key": "" }),
    word("button", "cancel", { type: "button", class: "text-link", "data-keep-key": "" }));
  const test = h("button", { type: "button", class: "provider-test" }, icon("plug-zap"), word("span", "providerTest"));
  const testState = h("p", { class: "setting-note provider-test-state", role: "status" });
  const keyRow = h("div", { class: "setting-row provider-key-row" }, icon("key-round"),
    h("div", {}, word("label", "providerKey", { class: "setting-label", for: "provider-key" }), keyNote),
    h("div", { class: "provider-key-entry" },
      h("div", { class: "provider-key-control" }, key, keepKey, savedLinks, confirmKey, test),
      testState));

  const pickers = {
    opus: new ModelPicker(t, value => setModel("opus", value)),
    sonnet: new ModelPicker(t, value => setModel("sonnet", value)),
    haiku: new ModelPicker(t, value => setModel("haiku", value)),
    codex: new ModelPicker(t, value => setModel("codex", value)),
    codexReview: new ModelPicker(t, value => setModel("codexReview", value)),
    codexSubagent: new ModelPicker(t, value => setModel("codexSubagent", value)),
  };
  const modelLine = (label: Message, picker: ModelPicker) =>
    h("div", { class: "provider-line" }, word("span", label, { class: "provider-model-label" }), picker.root);
  const claudeBlock = h("div", { class: "provider-block" },
    h("div", { class: "provider-block-head" }, word("h3", "providerClaudeCode")),
    modelLine("modelOpus", pickers.opus), modelLine("modelSonnet", pickers.sonnet), modelLine("modelHaiku", pickers.haiku));
  const more = disclosure({
    label: [word("span", "providerMore")], class: "text-link disclosure-link provider-more",
    onChange: open => { if (draft) draft.more = open; },
  }, modelLine("modelReview", pickers.codexReview), modelLine("modelSubagent", pickers.codexSubagent));
  const codexBlock = h("div", { class: "provider-block" },
    h("div", { class: "provider-block-head" }, word("h3", "providerCodex"), more.trigger),
    modelLine("modelCodex", pickers.codex), more.root);
  const claudeWrap = h("div", { class: "collapse" }, h("div", {}, claudeBlock));
  const codexWrap = h("div", { class: "collapse" }, h("div", {}, codexBlock));

  const port = h("input", { class: "field provider-port", type: "number", min: "1024", max: "65535", step: "1", inputmode: "numeric", id: "provider-port" });
  const portNote = h("span", { class: "setting-note provider-port-note", role: "status" });
  const usePort = h("button", { type: "button", class: "provider-use-port" });
  const portRow = h("div", { class: "setting-row" }, icon("hash"),
    word("label", "proxyPort", { class: "setting-label", for: "provider-port" }),
    h("div", { class: "provider-port-entry" }, portNote, usePort, port));
  // Who can use it: this Mac, and the devices that the person here shared it with in Devices.
  const whoMark = h("span", { class: "provider-who-mark" });
  const whoText = h("span");
  const whoLink = h("button", { type: "button", class: "text-link provider-who-link" });
  const whoLinkTip = h("span", { class: "tip" }, whoLink);
  const whoRow = h("div", { class: "setting-row" }, icon("shield"),
    h("span", { class: "provider-label" }, word("span", "providerWho", { class: "setting-label" }), tipWord("providerWhoTip")),
    h("span", { class: "provider-who" }, whoMark, whoText, whoLinkTip));
  whoLink.addEventListener("click", () => {
    host.closeModal();
    document.querySelector<HTMLButtonElement>('[data-view="devices"]')?.click();
  });
  const quick = h("input", { type: "checkbox", role: "switch", "data-quick-start": true, "aria-labelledby": "provider-quick-label" });
  const quickSwitch = h("label", { class: "switch", "data-quick-start-hint": "" }, quick, h("span", { "aria-hidden": "true" }));
  const quickRow = h("div", { class: "setting-row" }, icon("zap"),
    word("span", "quickStart", { class: "setting-label", id: "provider-quick-label" }), quickSwitch);

  const headerInputs = h("div", { class: "segments radio-segments mini-segments provider-key-header", role: "radiogroup" },
    ...(["bearer", "xApiKey"] as const).map(value => h("label", {},
      h("input", { type: "radio", name: "provider-key-header", value }),
      h("span", {}, value === "bearer" ? "Bearer" : "x-api-key"))),
    h("span", { class: "segment-indicator", "aria-hidden": "true" }));
  const headerRow = h("div", { class: "setting-row" }, icon("key-square"),
    h("span", { class: "provider-label" }, word("span", "providerKeyHeader", { class: "setting-label" }), tipWord("providerKeyHeaderTip")),
    headerInputs);
  const headerList = h("div", { class: "provider-pairs" });
  const envList = h("div", { class: "provider-pairs" });
  const addHeader = h("button", { type: "button", class: "text-link", "data-add": "extraHeaders" }, word("span", "providerAdd"));
  const addEnv = h("button", { type: "button", class: "text-link", "data-add": "extraEnv" }, word("span", "providerAdd"));
  const pairsRow = (iconName: string, label: Message, tip: Message, list: HTMLElement, add: HTMLElement) =>
    h("div", { class: "setting-row provider-pairs-row" }, icon(iconName),
      h("span", { class: "provider-label" }, word("span", label, { class: "setting-label" }), tipWord(tip)),
      h("div", { class: "provider-pairs-entry" }, list, add));
  const advanced = disclosure({
    label: [word("span", "providerAdvanced", { class: "setting-label" }), word("span", "providerAdvancedNote", { class: "setting-note" })],
    onChange: open => { if (draft) draft.advanced = open; },
  }, portRow, headerRow,
  pairsRow("list-plus", "providerHeaders", "providerHeadersTip", headerList, addHeader),
  pairsRow("sliders-horizontal", "providerEnv", "providerEnvTip", envList, addEnv));
  const advancedBody = advanced.root.firstElementChild as HTMLElement;

  const gated = h("fieldset", { class: "provider-gated" }, claudeWrap, codexWrap, whoRow, quickRow, advanced.trigger, advanced.root);
  // Everything under the key stays folded away until a Test passes, so the form starts as a name, a key, and one line.
  const gatedWrap = h("div", { class: "collapse provider-gated-wrap", inert: true }, h("div", {}, gated));
  const saveError = h("p", { class: "setting-note provider-save-error", role: "alert" });
  // Delete is an icon with a tip. It still asks in place before it deletes.
  const deleteButton = h("button", { type: "button", class: "icon-button danger provider-delete" }, icon("trash-2"));
  const deleteTip = h("span", { class: "tip" }, deleteButton);
  const deleteConfirm = h("span", { class: "provider-key-links" },
    word("span", "providerDeleteConfirm", { class: "setting-note provider-warning" }),
    word("button", "remove", { type: "button", class: "text-link danger-link", "data-confirm-delete": "" }),
    word("button", "cancel", { type: "button", class: "text-link", "data-keep-server": "" }));
  // A new server saves and starts in one step. A saved one keeps its state, because the person may have it off on purpose.
  const saveWord = word("span", "save");
  const startWord = word("span", "providerSaveAndStart");
  const save = h("button", { type: "button", class: "open-button" }, icon("check"), saveWord, startWord);
  const footer = h("footer", { class: "proxy-modal-footer provider-footer" }, deleteTip, deleteConfirm, saveError, save);
  panel.append(iconRow, planRow, nameRow, workspaceRow, addresses, keyRow, gatedWrap, footer);

  function setModel(field: keyof ProviderServer["models"], value: string): void {
    if (!draft) return;
    const nullable = field === "codexReview" || field === "codexSubagent";
    draft.server.models = { ...draft.server.models, [field]: nullable ? value || null : value };
    render();
  }

  const fill = (url: string | null) => {
    const text = url?.trim() ?? "";
    return text ? text.split("{workspace}").join(draft!.workspace.trim()) : null;
  };

  /** The server as it would be saved: the workspace in its addresses, and no empty extra lines. */
  function effective(): ProviderServer {
    const server = draft!.server;
    return {
      ...server,
      name: server.name.trim(),
      anthropicUrl: fill(server.anthropicUrl),
      responsesUrl: fill(server.responsesUrl),
      extraHeaders: server.extraHeaders.filter(pair => pair.name.trim()).map(pair => ({ name: pair.name.trim(), value: pair.value })),
      extraEnv: server.extraEnv.filter(pair => pair.name.trim()).map(pair => ({ name: pair.name.trim(), value: pair.value })),
    };
  }

  /** Everything under the key waits for a Test. A saved server was tested when it was made. */
  function unlocked(): boolean {
    if (!draft) return false;
    if (draft.saved) return true;
    return typeof draft.test === "object" && draft.test.error !== "providerKeyRejected";
  }

  function hasKey(): boolean {
    return Boolean(draft?.saved?.hasKey) && draft?.keyMode !== "enter";
  }

  function canTest(): boolean {
    if (!draft || draft.busy || draft.test === "testing" || locked) return false;
    const server = effective();
    if (!server.anthropicUrl && !server.responsesUrl) return false;
    if (draft.template.workspace && !draft.saved && !draft.workspace.trim()) return false;
    return Boolean(key.value.trim()) || hasKey() || !draft.template.needsKey;
  }

  /** A port problem in plain words, and the port to use instead. */
  function portProblem(): Message | undefined {
    if (!draft) return;
    const value = draft.server.port;
    if (!Number.isInteger(value) || value < 1024 || value > 65535) return "providerPortInvalid";
    if (value === host.proxyPort()) return "providerPortPassThrough";
    if (servers.some(other => other.id !== draft!.server.id && other.port === value)) return "providerPortTaken";
    if (draft.saved && draft.saved.port === value && draft.saved.error === "providerPortInUse") return "providerPortBusy";
    if (draft.error === "providerPortTaken" || draft.error === "providerPortInUse") return draft.error;
  }

  function suggest(): void {
    if (!draft || draft.suggestion !== undefined) return;
    draft.suggestion = null;
    const current = draft;
    void desktop.suggestProviderPort().catch(() => null).then(port => {
      if (draft !== current) return;
      current.suggestion = port;
      render();
    });
  }

  function testLine(): { text: string; tone: string } {
    const result = draft!.test;
    if (result === "testing") return { text: t("providerTesting"), tone: "idle" };
    if (result?.ok) {
      const both = result.anthropicModels.length && result.responsesModels.length;
      return {
        text: both ? t("providerTestOkBoth").replace("{claude}", String(result.anthropicModels.length))
          .replace("{codex}", String(result.responsesModels.length))
          : t("providerTestOk").replace("{count}", String(result.anthropicModels.length || result.responsesModels.length)),
        tone: "ok",
      };
    }
    if (result?.error) {
      // A missing list already says to write the names. Other failures offer the template's list.
      const fallback = result.error !== "providerKeyRejected" && result.error !== "providerNoList"
        && result.anthropicModels.length + result.responsesModels.length
        ? ` ${t("providerTestFallback").replace("{name}", draft!.template.name)}` : "";
      return { text: `${t(result.error)}${fallback}`, tone: "error" };
    }
    if (draft!.saved) return { text: "", tone: "idle" };
    return { text: t(draft!.template.needsKey ? "providerTestFirst" : "providerTestFirstNoKey"), tone: "idle" };
  }

  function renderPairs(list: HTMLElement, field: "extraHeaders" | "extraEnv"): void {
    const pairs = draft!.server[field];
    const placeholder = field === "extraHeaders" ? ["X-Workspace", "value"] : ["CLAUDE_CODE_MAX_OUTPUT_TOKENS", "32000"];
    if (list.children.length !== pairs.length) {
      list.replaceChildren(...pairs.map((_, index) => h("div", { class: "provider-pair" },
        h("input", { class: "field", type: "text", autocomplete: "off", spellcheck: "false", "data-pair": field, "data-index": String(index), "data-part": "name", placeholder: placeholder[0] }),
        h("input", { class: "field", type: "text", autocomplete: "off", spellcheck: "false", "data-pair": field, "data-index": String(index), "data-part": "value", placeholder: placeholder[1] }),
        h("button", { type: "button", class: "icon-button", "data-pair-remove": field, "data-index": String(index) }, icon("x")))));
      host.refreshIcons();
    }
    pairs.forEach((pair, index) => {
      const [nameField, valueField, remove] = list.children[index].children as unknown as [HTMLInputElement, HTMLInputElement, HTMLButtonElement];
      if (document.activeElement !== nameField) nameField.value = pair.name;
      if (document.activeElement !== valueField) valueField.value = pair.value;
      nameField.setAttribute("aria-label", t("providerPairName"));
      valueField.setAttribute("aria-label", t("providerPairValue"));
      remove.setAttribute("aria-label", t("remove"));
    });
  }

  function renderForm(): void {
    if (!draft) return;
    for (const [node, key, attribute] of words) {
      const text = t(key);
      if (attribute === "tip") {
        node.dataset.tip = text;
        node.setAttribute("aria-label", text);
      } else if (node.textContent !== text) node.textContent = text;
    }
    const other = draft.template.id === "other";
    const server = draft.server;
    iconRow.hidden = !other;
    for (const button of iconChoices.querySelectorAll<HTMLButtonElement>("button")) {
      button.setAttribute("aria-pressed", String(button.dataset.icon === server.icon));
      button.setAttribute("aria-label", button.dataset.icon!);
    }
    iconChoices.setAttribute("aria-label", t("proxyIcon"));
    renderPlans();
    if (document.activeElement !== name) name.value = server.name;
    workspaceRow.hidden = !draft.template.workspace || draft.saved !== undefined;
    if (document.activeElement !== workspace) workspace.value = draft.workspace;
    // The addresses lead the form of a provider of the user's own. A template keeps them under Advanced.
    const addressParent = other ? panel : advancedBody;
    if (addresses.parentElement !== addressParent) {
      if (other) panel.insertBefore(addresses, keyRow);
      else advancedBody.prepend(addresses);
    }
    if (document.activeElement !== anthropicUrl) anthropicUrl.value = server.anthropicUrl ?? "";
    if (document.activeElement !== responsesUrl) responsesUrl.value = server.responsesUrl ?? "";

    keyNote.textContent = t(draft.template.needsKey ? "providerKeyNote" : "providerKeyOptional");
    const mode = draft.saved?.hasKey ? draft.keyMode : "enter";
    key.hidden = mode !== "enter";
    keepKey.hidden = !(mode === "enter" && draft.saved?.hasKey);
    savedLinks.hidden = mode !== "saved";
    confirmKey.hidden = mode !== "confirm";
    key.placeholder = draft.template.needsKey ? t("providerKeyPlaceholder") : t("providerKeyOptionalPlaceholder");
    test.disabled = !canTest();
    test.dataset.state = draft.test === "testing" ? "testing" : "";
    const line = testLine();
    flowText(testState, line.text, () => { testState.dataset.tone = line.tone; });
    for (const control of [replace, removeKey, key]) control.toggleAttribute("disabled", Boolean(locked));

    const open = unlocked();
    setCollapse(gatedWrap, open);
    gated.disabled = Boolean(locked);
    const current = effective();
    setCollapse(claudeWrap, Boolean(current.anthropicUrl));
    setCollapse(codexWrap, Boolean(current.responsesUrl));
    // Claude Code takes the ids of the Anthropic side, and Codex the ids of the Responses side.
    const found = typeof draft.test === "object" ? draft.test
      : draft.saved && lists.get(draft.saved.id)?.where === where(current) ? lists.get(draft.saved.id) : undefined;
    const claudeList = found ? "anthropicModels" in found ? found.anthropicModels : found.anthropic : [];
    const codexList = found ? "responsesModels" in found ? found.responsesModels : found.responses : [];
    const models = server.models;
    const off = !open || Boolean(locked);
    const recommended = recommendedModels(draft.template);
    const claude = (label: Message, value: string) =>
      ({ label: t(label), recommended: recommended.anthropic, options: claudeList, value, disabled: off });
    const codex = (label: Message, value: string | null, empty?: string) =>
      ({ label: t(label), recommended: recommended.responses, options: codexList, value: value ?? "", empty, disabled: off });
    pickers.opus.set(claude("modelOpus", models.opus));
    pickers.sonnet.set(claude("modelSonnet", models.sonnet));
    pickers.haiku.set(claude("modelHaiku", models.haiku));
    pickers.codex.set(codex("modelCodex", models.codex));
    pickers.codexReview.set(codex("modelReview", models.codexReview, t("modelSame")));
    pickers.codexSubagent.set(codex("modelSubagent", models.codexSubagent, t("modelSame")));
    more.set(draft.more);

    renderWho();

    if (document.activeElement !== port) port.value = server.port ? String(server.port) : "";
    const problem = portProblem();
    if (problem) suggest();
    // The port lives under Advanced, so a problem with it opens that part.
    if (problem && !draft.advanced) draft.advanced = true;
    const replacement = draft.suggestion && draft.suggestion !== server.port ? draft.suggestion : undefined;
    portNote.textContent = problem ? t(problem).replace("{port}", String(problem === "providerPortPassThrough" ? host.proxyPort() : server.port)) : "";
    portNote.dataset.tone = problem ? "error" : "idle";
    port.toggleAttribute("aria-invalid", Boolean(problem));
    usePort.hidden = !problem || replacement === undefined;
    usePort.textContent = t("providerUsePort").replace("{port}", String(replacement ?? ""));
    usePort.dataset.port = String(replacement ?? "");
    quick.checked = server.quickStart;
    quickSwitch.dataset.quickStartHint = host.quickStartHint();
    headerInputs.dataset.selection = server.keyHeader;
    headerInputs.setAttribute("aria-label", t("providerKeyHeader"));
    for (const input of headerInputs.querySelectorAll("input")) input.checked = input.value === server.keyHeader;
    renderPairs(headerList, "extraHeaders");
    renderPairs(envList, "extraEnv");
    advanced.set(draft.advanced);

    deleteTip.hidden = !draft.saved || draft.deleting;
    deleteTip.dataset.tip = t("providerDelete");
    deleteButton.setAttribute("aria-label", t("providerDelete"));
    deleteButton.disabled = Boolean(locked) || draft.busy;
    deleteConfirm.hidden = !draft.saved || !draft.deleting;
    saveError.textContent = draft.error && !portProblem() ? t(draft.error) : "";
    saveWord.hidden = !draft.saved;
    startWord.hidden = Boolean(draft.saved);
    save.disabled = !open || draft.busy || Boolean(locked) || Boolean(problem) || !current.name;
  }

  /** The plans of the template's family as one choice. A saved server shows its plan and keeps it. */
  function renderPlans(): void {
    const current = draft!.template;
    const options = plans(current);
    planRow.hidden = options.length < 2;
    if (planRow.hidden) return;
    const signature = JSON.stringify(options.map(entry => [entry.id, entry.plan]));
    if (planInputs.dataset.signature !== signature) {
      planInputs.dataset.signature = signature;
      planInputs.replaceChildren(...options.map(entry => h("label", {},
        h("input", { type: "radio", name: "provider-plan", value: entry.id }),
        h("span", {}, icon(planAbout[entry.id]?.icon ?? "layers"), h("span", {}, entry.plan ?? entry.name)))),
      h("span", { class: "segment-indicator", "aria-hidden": "true" }));
      host.refreshIcons();
    }
    planInputs.dataset.selection = current.id;
    for (const input of planInputs.querySelectorAll("input")) {
      input.checked = input.value === current.id;
      input.disabled = draft!.saved !== undefined || Boolean(locked);
    }
    const kept = draft!.saved ? t("providerPlanKept") : undefined;
    planTip.classList.toggle("tip", kept !== undefined);
    if (kept) planTip.dataset.tip = kept;
    else delete planTip.dataset.tip;
    const about = planAbout[current.id];
    const text = about ? t(about.note) : "";
    if (planNote.textContent !== text) {
      const changed = planNote.textContent !== "";
      planNote.textContent = text;
      if (changed && !reducedMotion.matches) planNote.animate([{ opacity: 0 }, { opacity: 1 }], inTiming);
    }
  }

  // ---- Cards -----------------------------------------------------------------------------------

  type Card = { root: HTMLElement; update(server: ProviderServerState): void };
  const rows = new Map<string, { signature: string; card: Card }>();

  function lockReason(server: ProviderServerState): Message | undefined {
    const needsKey = template(server.template)?.needsKey ?? true;
    if (!server.on && needsKey && !server.hasKey) return "providerNeedsKey";
  }

  function serverCard(server: ProviderServerState): Card {
    const tagName = templateName(server.template);
    // The plan shows beside the name only when it says more than the name. One line, with the full name in a tip.
    const tag = tagName !== server.name
      ? h("span", { class: "tip provider-tag-wrap", "data-tip": tagName }, h("span", { class: "provider-tag" }, tagName)) : undefined;
    const status = h("span", { class: "status", role: "status" });
    const timer = sessionTimer();
    const note = h("span", { class: "provider-card-note" });
    const quickInput = h("input", {
      type: "checkbox", role: "switch", "data-quick-start": true, "data-provider-quick": server.id,
    });
    const power = h("button", {
      type: "button", class: "power catalog-power", role: "switch", "aria-checked": "false", "aria-labelledby": `provider-${server.id}-name`,
      "data-provider-power": server.id,
    }, icon("power"));
    const powerTip = h("span", { class: "tip provider-power" }, power);
    const { root, link, quick: quickLabel } = card({
      id: `provider-${server.id}`,
      className: "proxy-card provider-card",
      link: { "data-provider": server.id, "aria-haspopup": "dialog", "aria-expanded": "false", "aria-controls": "proxy-modal" },
      icon: anyIcon(server.icon),
      name: server.name,
      afterName: tag,
      middle: [h("span", { class: "proxy-card-line" }, status, note)],
      timer,
      quick: { input: quickInput, hint: host.quickStartHint(), label: t("quickStart") },
      end: [powerTip],
    });
    return {
      root,
      update(current) {
        status.dataset.mode = current.on ? "manual" : "off";
        status.textContent = t(current.on ? "providerOn" : "off");
        const elapsed = current.on && current.elapsedSeconds !== null ? current.elapsedSeconds + (performance.now() - readAt) / 1000 : null;
        setSessionTimer(timer, { elapsed }, t);
        const reason = lockReason(current);
        const error = current.error ? errorKey(current.error, "providerStartFailed") : undefined;
        // The card says who may use it. A problem or the clients that use it now come first.
        note.textContent = error ? t(error) : reason ? t(reason) : current.on && current.sessions
          ? t("providerSessions").replace("{count}", String(current.sessions)) : host.sharedNote(current.id);
        note.toggleAttribute("data-warning", Boolean(error || reason));
        quickInput.checked = current.quickStart;
        quickInput.disabled = Boolean(locked);
        quickLabel.classList.toggle("reason", Boolean(locked));
        if (locked) quickLabel.dataset.tip = locked;
        else delete quickLabel.dataset.tip;
        power.setAttribute("aria-checked", String(current.on));
        power.setAttribute("aria-busy", String(pending.has(current.id)));
        power.disabled = Boolean(locked) || pending.has(current.id) || (reason !== undefined && !current.on);
        const tip = locked ?? (reason && !current.on ? t(reason) : undefined);
        if (tip) powerTip.dataset.tip = tip;
        else delete powerTip.dataset.tip;
        link.disabled = Boolean(locked);
        link.setAttribute("aria-expanded", String(draft?.saved?.id === current.id));
      },
    };
  }

  function renderCards(): void {
    // The cards that the first list brings appear at once. Only a card added later opens.
    const first = !shown;
    if (loaded) shown = true;
    const before = !first && servers.some(server => !rows.has(server.id)) ? places(cards) : undefined;
    const added: HTMLElement[] = [];
    const labels = [t("quickStart"), t("off"), t("providerOn"), host.quickStartHint(), templates.length];
    let built = false;
    for (const server of servers) {
      const signature = JSON.stringify([server.name, server.icon, server.template, labels]);
      let entry = rows.get(server.id);
      if (entry?.signature !== signature) {
        const next = serverCard(server);
        if (entry) entry.card.root.replaceWith(next.root);
        else if (!first) added.push(next.root);
        entry = { signature, card: next };
        rows.set(server.id, entry);
        built = true;
      }
      entry.card.update(server);
    }
    for (const [id, entry] of rows) {
      if (servers.every(server => server.id !== id)) {
        leave(entry.card.root);
        rows.delete(id);
      }
    }
    // The Pass-through card leads. A card that is closing keeps its place and does not count for the order.
    servers.forEach((server, index) => {
      const root = rows.get(server.id)!.card.root;
      const placed = [...cards.children].filter(child => !child.hasAttribute("data-leaving") && child !== passthrough);
      if (placed[index] !== root) cards.insertBefore(root, placed[index] ?? null);
    });
    if (built) host.refreshIcons();
    added.forEach(enter);
    if (before) glide(before);
  }

  /** One chip per provider. The templates of a family share a chip that opens their first plan. */
  function chipList(): { key: string; label: string; icon: string; open: string; about: string }[] {
    const list: { key: string; label: string; icon: string; open: string; about: string }[] = [];
    for (const entry of templates) {
      const key = entry.family?.toLowerCase() ?? entry.id;
      if (list.some(chip => chip.key === key)) continue;
      const about = chipAbout[key];
      list.push({
        key,
        label: entry.family ?? (entry.id === "other" ? t("providerOther") : entry.name),
        icon: entry.id === "other" ? "circle-plus" : entry.icon,
        open: entry.id,
        about: about ? t(about) : "",
      });
    }
    return list;
  }

  /** The groups of the window that adds a provider, by chip key. A key it does not list is a cloud service. */
  const groupOf = (key: string): "cloud" | "gateway" | "local" | "other" =>
    key === "other" ? "other" : ["openrouter", "vercel"].includes(key) ? "gateway" : ["ollama", "lmstudio"].includes(key) ? "local" : "cloud";
  const groupTitles: Record<"cloud" | "gateway" | "local", Message> = {
    cloud: "providerGroupCloud", gateway: "providerGroupGateway", local: "providerGroupLocal",
  };

  /**
   * The window that adds a provider: one row per chip, by group, filtered as the person types. "Another compatible
   * provider" closes the list, so a search never hides it. A row opens the provider form, as the chips did.
   */
  function renderChips(): void {
    const list = chipList();
    const signature = JSON.stringify([list, t("providerAddTemplate"), t("providerOtherRow"), t("providerGroupCloud")]);
    if (chips.dataset.signature !== signature) {
      chips.dataset.signature = signature;
      const row = (chip: ReturnType<typeof chipList>[number]) => {
        const other = chip.key === "other";
        const label = other ? t("providerOtherRow") : chip.label;
        return h("button", {
          type: "button", class: "provider-row", "data-template": chip.open, "data-search": `${chip.label} ${label}`.toLowerCase(),
          "data-group": groupOf(chip.key), "aria-label": t("providerAddTemplate").replace("{name}", label),
        }, h("span", { class: "provider-row-icon" }, anyIcon(chip.icon)),
        h("span", { class: "provider-row-text" }, h("span", { class: "provider-row-name" }, label),
          chip.about && !other ? h("span", { class: "provider-row-about" }, chip.about) : undefined),
        icon("chevron-right"));
      };
      const groups = (["cloud", "gateway", "local"] as const).map(group => {
        const rows = list.filter(chip => groupOf(chip.key) === group).map(row);
        return rows.length ? h("section", { class: "provider-group", "data-group": group },
          h("h3", { class: "provider-group-title" }, t(groupTitles[group])), ...rows) : undefined;
      });
      const other = list.find(chip => chip.key === "other");
      chips.replaceChildren(...groups.filter(Boolean) as HTMLElement[],
        h("p", { class: "setting-note provider-no-match", hidden: "" }, t("providerNoMatch")),
        ...(other ? [h("section", { class: "provider-group provider-group-other" }, row(other))] : []));
      host.refreshIcons();
      filterChips();
    }
    search.placeholder = t("providerSearch");
    search.setAttribute("aria-label", t("providerSearch"));
    for (const button of chips.querySelectorAll<HTMLButtonElement>("[data-template]")) button.disabled = Boolean(locked);
    setCollapse(empty, loaded && servers.length === 0);
  }

  /** Shows the rows whose name holds every word typed, and the groups that keep a row. */
  function filterChips(): void {
    const words = search.value.toLowerCase().split(/\s+/).filter(Boolean);
    let shown = 0;
    for (const group of chips.querySelectorAll<HTMLElement>(".provider-group:not(.provider-group-other)")) {
      let kept = 0;
      for (const row of group.querySelectorAll<HTMLElement>(".provider-row")) {
        row.hidden = !words.every(word => row.dataset.search!.includes(word));
        if (!row.hidden) kept++;
      }
      group.hidden = kept === 0;
      shown += kept;
    }
    const none = chips.querySelector<HTMLElement>(".provider-no-match");
    if (none) none.hidden = shown > 0;
  }

  function render(): void {
    renderCards();
    renderChips();
    renderForm();
  }

  // ---- State -----------------------------------------------------------------------------------

  /** Says who can use the server of the form: this Mac and the devices that the person here gave Control. */
  function renderWho(): void {
    const text = t(locked ? "providerWhoHidden" : "providerWhoControl");
    if (whoText.textContent !== text) whoText.textContent = text;
    const mark = locked ? "lock-keyhole" : "monitor-smartphone";
    if (whoMark.dataset.icon !== mark) {
      whoMark.dataset.icon = mark;
      whoMark.replaceChildren(icon(mark));
      host.refreshIcons();
    }
    whoLink.textContent = t("providerWhoManage");
    // Control is the person's own choice at this device, so a window that controls it shows why the link is off.
    whoLink.disabled = Boolean(locked);
    if (locked) whoLinkTip.dataset.tip = locked;
    else delete whoLinkTip.dataset.tip;
  }

  async function refresh(force = false): Promise<void> {
    if (!force && performance.now() - requested < 2000) return;
    requested = performance.now();
    try {
      if (templates.length === 0) templates = await desktop.getProviderTemplates();
      servers = await desktop.getProviderServers();
      readAt = performance.now();
      loaded = true;
      if (draft?.saved) {
        const saved = servers.find(server => server.id === draft!.saved!.id);
        // A deleted server takes its form with it.
        if (!saved) host.closeModal();
        else draft.saved = saved;
      }
    } catch {
      // A window that controls another device keeps the last list when the link drops.
    }
    render();
    host.changed();
  }

  function begin(next: Draft, trigger: HTMLElement): void {
    draft = next;
    key.value = "";
    for (const picker of Object.values(pickers)) picker.reset();
    render();
    host.openModal(trigger);
    if (!next.saved) suggestNew(next);
    scheduleTest(0);
  }

  function suggestNew(next: Draft): void {
    void desktop.suggestProviderPort().catch(() => null).then(port => {
      if (draft !== next || next.server.port) return;
      next.server.port = port ?? firstPort;
      render();
    });
  }

  function blank(entry: ProviderTemplate): ProviderServer {
    const taken = new Set(servers.map(server => server.name));
    let label = entry.id === "other" ? "" : entry.name;
    for (let count = 2; label && taken.has(label); count++) label = `${entry.name} ${count}`;
    return {
      id: "", template: entry.id, name: label, icon: entry.icon, anthropicUrl: entry.anthropicUrl, responsesUrl: entry.responsesUrl,
      models: { ...entry.models, codexReview: null, codexSubagent: null }, port: 0, quickStart: false, keyHeader: entry.keyHeader,
      extraHeaders: [], extraEnv: entry.extraEnv.map(([name, value]) => ({ name, value })),
    };
  }

  function fresh(server: ProviderServer, entry: ProviderTemplate, saved?: ProviderServerState): Draft {
    return {
      server: structuredClone(server), template: entry, workspace: "", saved, keyMode: "saved", test: undefined, more: false,
      advanced: false, deleting: false, busy: false, error: undefined, suggestion: undefined,
    };
  }

  /** Any change to where a Test goes, or with what key, asks for a new Test. */
  function untested(): void {
    if (draft && !draft.saved && draft.test !== "testing") draft.test = undefined;
  }

  let testTimer = 0;
  /** The Test runs by itself once the person stops typing, and when the template or an address changes. */
  function scheduleTest(delay = 700): void {
    window.clearTimeout(testTimer);
    if (!draft || draft.saved && !key.value.trim()) return;
    testTimer = window.setTimeout(() => void runTest(), delay);
  }

  /** What a Test depends on, so a result of an older question is dropped. */
  const testInput = () => JSON.stringify([draft && effective(), key.value.trim()]);

  async function runTest(): Promise<void> {
    if (!draft || !canTest()) return;
    const current = draft;
    const asked = testInput();
    current.test = "testing";
    render();
    let result: ProviderTest;
    try {
      result = await desktop.testProvider(effective(), key.value.trim() || null);
    } catch (error) {
      const server = effective();
      result = {
        ok: false, anthropicModels: server.anthropicUrl ? current.template.modelList : [],
        responsesModels: server.responsesUrl ? current.template.modelList : [],
        error: errorKey(error, "providerTestFailed") as ProviderTest["error"],
      };
    }
    if (draft !== current) return;
    if (testInput() !== asked) {
      current.test = undefined;
      render();
      scheduleTest(0);
      return;
    }
    current.test = result;
    // A model the template left empty takes the first one the provider lists.
    const models = current.server.models;
    for (const field of ["opus", "sonnet", "haiku"] as const) {
      if (!models[field]) models[field] = result.anthropicModels[0] ?? "";
    }
    if (!models.codex) models.codex = result.responsesModels[0] ?? "";
    if (current.saved) remember(current.saved.id, effective(), result);
    render();
  }

  async function saveDraft(): Promise<void> {
    if (!draft || draft.busy) return;
    const current = draft;
    const typed = key.value.trim();
    if (current.template.needsKey && !typed && !hasKey()) {
      current.error = "providerKeyMissing";
      render();
      return;
    }
    current.busy = true;
    current.error = undefined;
    render();
    try {
      const saved = await desktop.saveProviderServer(effective());
      current.server.id = saved.id;
      if (typeof current.test === "object") remember(saved.id, effective(), current.test);
      if (typed) {
        try {
          await desktop.setProviderKey(saved.id, typed);
        } catch (error) {
          // The server is saved without its key. The form stays open on it, so the key can go in again.
          await refresh(true);
          current.saved = servers.find(server => server.id === saved.id);
          current.keyMode = "enter";
          throw error;
        }
      }
      key.value = "";
      await refresh(true);
      if (!current.saved) {
        const created = servers.find(server => server.id === saved.id);
        if (created && !created.on) await setActive(created);
      }
      if (draft === current) host.closeModal();
    } catch (error) {
      current.error = errorKey(error, "saveFailed");
    } finally {
      current.busy = false;
      render();
    }
  }

  async function removeServer(): Promise<void> {
    if (!draft?.saved) return;
    const current = draft;
    current.busy = true;
    render();
    try {
      await desktop.deleteProviderServer(current.saved!.id);
      await refresh(true);
      host.closeModal();
    } catch (error) {
      current.error = errorKey(error, "saveFailed");
    } finally {
      current.busy = false;
      current.deleting = false;
      render();
    }
  }

  async function forgetKey(): Promise<void> {
    if (!draft?.saved) return;
    const current = draft;
    current.busy = true;
    try {
      await desktop.deleteProviderKey(current.saved!.id);
      await refresh(true);
      current.keyMode = "enter";
    } catch (error) {
      current.error = errorKey(error, "providerKeyFailed");
      current.keyMode = "saved";
    } finally {
      current.busy = false;
      render();
    }
  }

  async function setActive(server: ProviderServerState): Promise<void> {
    if (pending.has(server.id)) return;
    pending.add(server.id);
    render();
    host.changed();
    try {
      const statuses = await desktop.setProviderActive(server.id, !server.on);
      servers = servers.map(entry => {
        const status = statuses.find(candidate => candidate.id === entry.id);
        return status ? { ...entry, on: status.on, sessions: status.sessions, error: status.error } : entry;
      });
    } catch (error) {
      host.fail(errorKey(error, "providerStartFailed"));
      await refresh(true);
    } finally {
      pending.delete(server.id);
      render();
      host.changed();
    }
  }

  async function setQuick(server: ProviderServerState, quickStart: boolean): Promise<void> {
    servers = servers.map(entry => entry.id === server.id ? { ...entry, quickStart } : entry);
    render();
    try {
      await desktop.saveProviderServer({ ...toServer(server), quickStart });
    } catch (error) {
      host.fail(errorKey(error, "saveFailed"));
    }
    await refresh(true);
  }

  // ---- Events ----------------------------------------------------------------------------------

  search.addEventListener("input", filterChips);
  chips.addEventListener("click", event => {
    const button = (event.target as Element).closest<HTMLButtonElement>("[data-template]");
    const entry = button && template(button.dataset.template!);
    if (!entry || locked) return;
    // The form takes the place of the list, and closing it gives the focus back to what opened the list.
    const trigger = pickerFrom?.isConnected ? pickerFrom : button!;
    picker.close(false);
    begin(fresh(blank(entry), entry), trigger);
  });
  cards.addEventListener("click", event => {
    const target = event.target as Element;
    const open = target.closest<HTMLElement>("[data-provider]");
    const power = target.closest<HTMLElement>("[data-provider-power]");
    if (open && !locked) {
      const server = servers.find(entry => entry.id === open.dataset.provider);
      if (!server) return;
      const entry = template(server.template) ?? template("other")!;
      begin(fresh(toServer(server), entry, server), open);
    }
    if (power && !locked) {
      const server = servers.find(entry => entry.id === power.dataset.providerPower);
      if (server) void setActive(server);
    }
  });
  cards.addEventListener("change", event => {
    const input = event.target as HTMLInputElement;
    const server = servers.find(entry => entry.id === input.dataset.providerQuick);
    if (server && !locked) void setQuick(server, input.checked);
  });

  // Another plan is another template: its addresses, models, and settings replace the ones of the plan before.
  planInputs.addEventListener("change", event => {
    const next = template((event.target as HTMLInputElement).value);
    if (!draft || draft.saved || locked || !next || next === draft.template) return;
    const before = draft.server;
    const server = blank(next);
    if (before.name !== blank(draft.template).name) server.name = before.name;
    server.port = before.port;
    server.quickStart = before.quickStart;
    server.extraHeaders = before.extraHeaders;
    draft.template = next;
    draft.server = server;
    draft.test = undefined;
    draft.error = undefined;
    for (const picker of Object.values(pickers)) picker.reset();
    render();
    scheduleTest();
  });
  iconChoices.addEventListener("click", event => {
    const choice = (event.target as Element).closest<HTMLElement>("[data-icon]")?.dataset.icon;
    if (!draft || !choice) return;
    draft.server.icon = choice;
    render();
  });
  name.addEventListener("input", () => {
    if (!draft) return;
    draft.server.name = name.value;
    render();
  });
  // A workspace id is part of an address, so only letters, digits, and dashes reach the field.
  workspace.addEventListener("input", () => {
    if (!draft) return;
    const clean = workspace.value.replace(/[^A-Za-z0-9-]/g, "");
    if (clean !== workspace.value) workspace.value = clean;
    draft.workspace = clean;
    untested();
    render();
    scheduleTest();
  });
  for (const [field, input] of [["anthropicUrl", anthropicUrl], ["responsesUrl", responsesUrl]] as const) {
    input.addEventListener("input", () => {
      if (!draft) return;
      draft.server[field] = input.value.trim() || null;
      untested();
      render();
      scheduleTest();
    });
  }
  key.addEventListener("input", () => {
    untested();
    if (draft) draft.error = undefined;
    render();
    scheduleTest();
  });
  key.addEventListener("keydown", event => {
    if (event.key === "Enter") {
      window.clearTimeout(testTimer);
      void runTest();
    }
  });
  test.addEventListener("click", () => {
    window.clearTimeout(testTimer);
    void runTest();
  });
  replace.addEventListener("click", () => {
    if (!draft) return;
    draft.keyMode = "enter";
    render();
    key.focus();
  });
  keepKey.addEventListener("click", () => {
    if (!draft) return;
    key.value = "";
    draft.keyMode = "saved";
    render();
  });
  removeKey.addEventListener("click", () => {
    if (!draft) return;
    draft.keyMode = "confirm";
    render();
  });
  confirmKey.addEventListener("click", event => {
    const target = event.target as Element;
    if (target.closest("[data-confirm-key]")) void forgetKey();
    if (target.closest("[data-keep-key]") && draft) {
      draft.keyMode = "saved";
      render();
    }
  });
  port.addEventListener("input", () => {
    if (!draft) return;
    draft.server.port = port.valueAsNumber;
    if (draft.error === "providerPortTaken" || draft.error === "providerPortInUse") draft.error = undefined;
    render();
  });
  usePort.addEventListener("click", () => {
    if (!draft || !usePort.dataset.port) return;
    draft.server.port = Number(usePort.dataset.port);
    draft.suggestion = undefined;
    draft.error = undefined;
    port.value = usePort.dataset.port;
    render();
  });
  quick.addEventListener("change", () => {
    if (!draft) return;
    draft.server.quickStart = quick.checked;
    render();
  });
  headerInputs.addEventListener("change", event => {
    if (!draft) return;
    draft.server.keyHeader = (event.target as HTMLInputElement).value as ProviderKeyHeader;
    untested();
    render();
    scheduleTest();
  });
  for (const list of [headerList, envList]) {
    list.addEventListener("input", event => {
      const input = event.target as HTMLInputElement;
      if (!draft || !input.dataset.pair) return;
      const field = input.dataset.pair as "extraHeaders" | "extraEnv";
      const index = Number(input.dataset.index);
      // A variable name has capitals, digits, and underscores only.
      if (field === "extraEnv" && input.dataset.part === "name") {
        const clean = input.value.toUpperCase().replace(/[^A-Z0-9_]/g, "");
        if (clean !== input.value) input.value = clean;
      }
      if (field === "extraHeaders" && input.dataset.part === "name") {
        const clean = input.value.replace(/[^A-Za-z0-9-]/g, "");
        if (clean !== input.value) input.value = clean;
      }
      draft.server[field] = draft.server[field].map((pair, at) =>
        at === index ? { ...pair, [input.dataset.part!]: input.value } : pair);
      if (field === "extraHeaders") untested();
      render();
    });
    list.addEventListener("click", event => {
      const button = (event.target as Element).closest<HTMLElement>("[data-pair-remove]");
      if (!draft || !button) return;
      const field = button.dataset.pairRemove as "extraHeaders" | "extraEnv";
      draft.server[field] = draft.server[field].filter((_, at) => at !== Number(button.dataset.index));
      list.replaceChildren();
      render();
    });
  }
  for (const add of [addHeader, addEnv]) {
    add.addEventListener("click", () => {
      if (!draft) return;
      const field = add.dataset.add as "extraHeaders" | "extraEnv";
      draft.server[field] = [...draft.server[field], { name: "", value: "" }];
      render();
      (add.previousElementSibling?.lastElementChild?.firstElementChild as HTMLElement | null)?.focus();
    });
  }
  deleteButton.addEventListener("click", () => {
    if (!draft) return;
    draft.deleting = true;
    render();
  });
  deleteConfirm.addEventListener("click", event => {
    const target = event.target as Element;
    if (target.closest("[data-confirm-delete]")) void removeServer();
    if (target.closest("[data-keep-server]") && draft) {
      draft.deleting = false;
      render();
    }
  });
  save.addEventListener("click", () => void saveDraft());

  void refresh(true);

  return {
    panel,
    /** Opens the window that adds a provider, with the search cleared and in focus. */
    openPicker(from: HTMLElement): void {
      if (locked) return;
      pickerFrom = from;
      search.value = "";
      filterChips();
      picker.open(from, search);
    },
    /** The servers with their state. Another device sends only what they are and whether they run. */
    servers: () => servers,
    /** True once the first list of servers came. */
    loaded: () => loaded,
    template,
    recommended: (id: string) => recommendedModels(template(id)),
    /**
     * The lists of a saved server on this Mac. The first ask in a session runs a Test with the saved key, in the
     * background, and `changed` tells the client tools when it answers. Another device's servers have none.
     */
    models(id: string): { anthropic: string[]; responses: string[] } | undefined {
      const server = servers.find(entry => entry.id === id);
      if (!server || locked || !("anthropicUrl" in server)) return undefined;
      const known = lists.get(id);
      if (known?.where === where(server)) return known;
      const needsKey = template(server.template)?.needsKey ?? true;
      const ask = `${id} ${where(server)}`;
      if (!asked.has(ask) && (server.hasKey || !needsKey)) {
        asked.add(ask);
        void desktop.testProvider(toServer(server), null).then(result => {
          remember(id, server, result);
          if (result.ok) host.changed();
        }).catch(() => undefined);
      }
      return undefined;
    },
    anyOn: () => servers.some(server => server.on),
    /** Turns the gateway of a server on or off, as its power button in AI does. */
    toggle(id: string): void {
      const server = servers.find(entry => entry.id === id);
      if (server && !locked) void setActive(server);
    },
    /** True while the power of a server changes. */
    busy: (id: string) => pending.has(id),
    /** Why a server that is off cannot start, or nothing when it can. */
    powerBlocked: (server: ProviderServerState) => lockReason(server),
    refresh,
    log: () => log,
    async refreshLog(): Promise<void> {
      if (locked || !servers.some(server => server.on)) {
        log = [];
        return;
      }
      log = await desktop.getProviderLog().catch(() => log);
    },
    render(lockTip: string | undefined): void {
      locked = lockTip;
      void refresh();
      render();
    },
    /** The head of the modal while it shows the form. */
    heading(): { title: string; note: string; icon: string } | undefined {
      // A closing modal keeps the head it had.
      if (!draft) return lastHeading;
      const other = draft.template.id === "other";
      return lastHeading = {
        title: draft.saved ? draft.saved.name : other ? t("providerNewOther")
          : t("providerNew").replace("{name}", draft.template.family ?? draft.template.name),
        note: draft.saved ? draft.template.name : other ? t("providerOwn") : "",
        icon: draft.server.icon,
      };
    },
    /** Leaving the form discards what was typed in it. */
    discard(): void {
      draft = undefined;
      key.value = "";
      for (const picker of Object.values(pickers)) picker.reset();
      for (const card of rows.values()) card.card.root.querySelector(".tool-row-link")?.setAttribute("aria-expanded", "false");
    },
    focus(): void {
      (draft?.saved ? name : name.value ? key : name).focus();
    },
  };
}

export type Providers = ReturnType<typeof mountProviders>;
