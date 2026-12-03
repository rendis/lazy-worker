/**
 * The component library of the interface. Every button, notice, field, switch, choice, row and empty state of a view
 * is built here, and only here: a view composes these and never builds one of them by hand
 * (`npm run check:ui`, scripts/check-ui.mjs, refuses it). A piece that is missing is added here, with its one CSS
 * class, and then used everywhere. Larger pieces have their own module and are listed in AGENTS.md ("Building views"):
 * `tabset` (tabs.ts), `card` (cards.ts), `mountWindow` (windows.ts), `collapse`, `note` and `disclosure` (dom.ts).
 *
 * Words: a `label` is a string, or a node from `bind` when the words follow the language.
 */
import { h, icon, type Child } from "./dom";
import { messages } from "./messages";

export type Label = string | HTMLElement;
type Attributes = Record<string, string | boolean | undefined>;

function words(label: Label | undefined): Child {
  if (label === undefined) return undefined;
  return typeof label === "string" ? h("span", {}, label) : label;
}

function classes(...names: (string | false | undefined)[]): string {
  return names.filter(Boolean).join(" ");
}

// --- Buttons ---------------------------------------------------------------------------------------------------------

/**
 * The one action button (`.access-action`, devices.css): 32 px, 9 px corners. `primary` is the teal action a place
 * leads to (one per place); `secondary` is outlined and is every other action; `danger` is outlined in the warning
 * color and is the yes of every destructive action. An icon, when given, comes first.
 */
export function actionButton(options: {
  label?: Label | Child[];
  icon?: string;
  tone?: "primary" | "secondary" | "danger";
  type?: "button" | "submit";
  class?: string;
  attributes?: Attributes;
  onClick?: (event: MouseEvent) => void;
}): HTMLButtonElement {
  const button = h("button", {
    type: options.type ?? "button",
    class: classes("access-action", options.tone !== "primary" && "outline", options.tone === "danger" && "danger", options.class),
    ...options.attributes,
  }, options.icon ? icon(options.icon) : undefined, ...(Array.isArray(options.label) ? options.label : [words(options.label)]));
  if (options.onClick) button.addEventListener("click", options.onClick);
  return button;
}

/** A link inside a sentence (`.text-link`): underlined words, never a way to run a command. `danger` is for a destructive one. */
export function textLink(options: { label: Label | Child[]; tone?: "danger"; class?: string; attributes?: Attributes; onClick?: (event: MouseEvent) => void }): HTMLButtonElement {
  const link = h("button", { type: "button", class: classes("text-link", options.tone === "danger" && "danger-link", options.class), ...options.attributes },
    ...(Array.isArray(options.label) ? options.label : [words(options.label)]));
  if (options.onClick) link.addEventListener("click", options.onClick);
  return link;
}

/**
 * The "i" that explains an option (`.option-info`): its words show as a tip on hover and keyboard focus. Give `text`, or
 * `textKey` (a message key that main.ts translates and keeps in the language). `glyph` changes the icon.
 */
export function infoTip(options: { text?: string; textKey?: string; glyph?: string; class?: string; attributes?: Attributes } = {}): HTMLElement {
  return h("span", {
    class: classes("tip option-info", options.class), tabindex: "0", role: "img",
    "data-tip": options.text, "aria-label": options.text, "data-tip-text": options.textKey, ...options.attributes,
  }, icon(options.glyph ?? "info"));
}

/**
 * One question asked where the action started (`.confirm-inline`): the question, the verb of the action as a danger
 * button, and Cancel. Nothing else of the row moves; the caller shows and hides `root`. Escape in it answers no.
 */
export function confirmInline(options: {
  question: Label; yes: Label; no?: Label; onYes?: () => void; onNo?: () => void; hidden?: boolean; class?: string;
  yesAttributes?: Attributes; noAttributes?: Attributes;
  /** `danger` (the default) is for what cannot be undone; `primary` is for a question about something safe, such as an export. */
  tone?: "danger" | "primary";
}): { root: HTMLElement; question: HTMLElement; yes: HTMLButtonElement; no: HTMLButtonElement } {
  const question = typeof options.question === "string" ? h("span", { class: "setting-note" }, options.question) : options.question;
  question.classList.add("setting-note");
  question.setAttribute("role", "alert");
  const yes = actionButton({ tone: options.tone ?? "danger", label: options.yes, onClick: options.onYes, attributes: options.yesAttributes });
  const no = actionButton({
    label: options.no ?? h("span", { "data-text": "cancel" }, messages.en.cancel), onClick: options.onNo, attributes: options.noAttributes,
  });
  const root = h("div", { class: classes("confirm-inline", options.class), hidden: options.hidden }, question, yes, no);
  root.addEventListener("keydown", event => {
    if (event.key !== "Escape" || !options.onNo) return;
    event.stopPropagation();
    options.onNo();
  });
  return { root, question, yes, no };
}

/** A tool's status in words (`.status`, with its dot): `data-mode` says off, manual or another state, and the caller sets the words. */
export function statusLabel(options: { class?: string; attributes?: Attributes } = {}): HTMLElement {
  return h("span", { class: classes("status", options.class), "data-mode": "off", role: "status", ...options.attributes }, "Off");
}

/** The status as its dot alone (`.status-dot`), with its word as a tip: the header of a tool, where a word would read as a label. */
export function statusDot(options: { attributes?: Attributes } = {}): HTMLElement {
  return statusLabel({ class: "tip status-dot", attributes: { tabindex: "0", ...options.attributes } });
}

/**
 * The power button of a tool, a card or a server (`.power`): a switch that stays recessed in teal while on. `busy` adds
 * the spinner that takes the place of the power mark while a change runs. `route` is the small size of a route list.
 */
export function powerButton(options: { label?: string; labelledBy?: string; size?: "route"; busy?: boolean; attributes?: Attributes; onClick?: (event: MouseEvent) => void } = {}): HTMLButtonElement {
  const button = h("button", {
    type: "button", class: options.size === "route" ? "power route-power" : "power catalog-power", role: "switch", "aria-checked": "false",
    "aria-label": options.label, "aria-labelledby": options.labelledBy, ...options.attributes,
  }, icon("power"), options.busy && icon("loader-circle"));
  if (options.onClick) button.addEventListener("click", options.onClick);
  return button;
}

/**
 * The Quick start switch of a tool (`.switch.catalog-switch`): `labelledBy` names the word and the tool it belongs to,
 * and `hint` is what its tip says. Give `input` to adopt one that is made already. The input is returned to be wired.
 */
export function quickStartSwitch(options: { labelledBy?: string; hint?: string; attributes?: Attributes; input?: HTMLInputElement }): { root: HTMLLabelElement; input: HTMLInputElement } {
  const input = options.input ?? h("input", { type: "checkbox", role: "switch", disabled: true, ...options.attributes });
  if (options.labelledBy) {
    input.removeAttribute("aria-label");
    input.setAttribute("aria-labelledby", options.labelledBy);
  }
  return { input, root: h("label", { class: "switch catalog-switch", "data-quick-start-hint": options.hint ?? "" }, input, h("span", { "aria-hidden": "true" })) };
}

/**
 * A button that copies text (`.icon-button`, icon only): `copy` does the copying through the app's pasteboard, and the icon
 * turns into a check for a moment when it worked. `onError` gets a failure. `label` is the tip, "Copy the ...".
 */
export function copyButton(options: {
  label: string; copy: () => Promise<unknown>; onError?: (error: unknown) => void; class?: string; attributes?: Attributes;
  /** What the tip says for a moment after the copy ("Copied"). */
  copied?: string;
}): ReturnType<typeof iconButton> {
  let timer: number | undefined;
  let label = options.label;
  const made = iconButton({ icon: "copy", label, class: classes("copy-button", options.class), attributes: options.attributes });
  made.button.append(icon("check"));
  made.button.addEventListener("click", () => {
    void options.copy().then(() => {
      made.button.setAttribute("data-copied", "");
      if (options.copied) made.setLabel(options.copied);
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        made.button.removeAttribute("data-copied");
        made.setLabel(label);
      }, 1400);
    }).catch(error => options.onError?.(error));
  });
  return { ...made, setLabel(text: string): void { label = text; made.setLabel(text); } };
}

/**
 * Puts an `infoTip` in the place of each `<span data-info-tip="messageKey">` that index.html holds (its id, if any, stays).
 * Run once at start, before anything looks for those places.
 */
export function mountInfoTips(root: ParentNode = document): void {
  for (const slot of root.querySelectorAll<HTMLElement>("[data-info-tip]")) {
    const tip = infoTip({ textKey: slot.dataset.infoTip || undefined, attributes: slot.id ? { id: slot.id } : undefined });
    slot.replaceWith(tip);
  }
}

/** A small option you press (`.chip`): an icon, words, and an icon at the end when given. */
export function chip(options: { label: Label; icon?: string | HTMLElement; trailing?: string; class?: string; attributes?: Attributes; onClick?: (event: MouseEvent) => void }): HTMLButtonElement {
  const button = h("button", { type: "button", class: classes("chip", options.class), ...options.attributes },
    typeof options.icon === "string" ? icon(options.icon) : options.icon, words(options.label), options.trailing ? icon(options.trailing) : undefined);
  if (options.onClick) button.addEventListener("click", options.onClick);
  return button;
}

/** The number at the end of a line of a list (`.count-badge`). An empty text shows nothing. */
export function countBadge(text = "", options: { class?: string } = {}): HTMLElement {
  return h("span", { class: classes("count-badge", options.class) }, text);
}

/**
 * Record, wherever a recording can start: an outlined action with an empty dotted ring (`.record-dot`) that fills under
 * a hover and a press, and, while `aria-pressed` is true, a red fill and the square of Stop (meetings.css).
 */
export function recordButton(options: { label: Label; class?: string; attributes?: Attributes; onClick?: (event: MouseEvent) => void }): HTMLButtonElement {
  const button = h("button", { type: "button", class: classes("access-action outline record-button", options.class), ...options.attributes },
    h("span", { class: "record-dot", "aria-hidden": "true" }), icon("square"), words(options.label));
  if (options.onClick) button.addEventListener("click", options.onClick);
  return button;
}

/**
 * A button with an icon only (`.icon-button`): its words are its accessible name and its tip, which shows on hover and
 * keyboard focus. `root` is what goes in the page (the tip around the button). Pass `tip: false` only where another
 * element already shows the words.
 */
export function iconButton(options: {
  /** A Lucide name, or a node of its own such as a brand mark. */
  icon: string | HTMLElement;
  label: string;
  class?: string;
  attributes?: Attributes;
  tip?: boolean;
  onClick?: (event: MouseEvent) => void;
}): Explained & { setLabel(text: string): void } {
  const button = h("button", { type: "button", class: classes("icon-button", options.class), "aria-label": options.label, ...options.attributes },
    typeof options.icon === "string" ? icon(options.icon) : options.icon);
  if (options.onClick) button.addEventListener("click", options.onClick);
  if (options.tip === false) {
    return { button, root: button, setLabel: text => button.setAttribute("aria-label", text), disable: off => { button.disabled = off !== undefined; } };
  }
  const explained = withReason(button, options.label);
  return {
    ...explained,
    setLabel(text: string): void {
      button.setAttribute("aria-label", text);
      explained.rename(text);
    },
  };
}

/** A button in its tip (`root`), whose tip gives its name, or, while it is off, the reason why. */
export type Explained = {
  button: HTMLButtonElement;
  root: HTMLElement;
  /** Turns the button off with `reason` as its tip, or back on (no reason) with its name. */
  disable(reason: string | undefined, name?: string): void;
};

/**
 * Puts a button in a tip that says its name, and, while it is off, why: the wrapper carries the tip, because a disabled
 * button shows none. Use it for any button that can be off for a reason the person should read.
 */
export function withReason(button: HTMLButtonElement, label: string): Explained & { rename(text: string): void } {
  const root = h("span", { class: "tip", "data-tip": label }, button);
  let name = label;
  let reason: string | undefined;
  const draw = (): void => { if (root.dataset.tip !== (reason ?? name)) root.dataset.tip = reason ?? name; };
  return {
    button,
    root,
    disable(why: string | undefined, newName?: string): void {
      if (newName !== undefined) name = newName;
      reason = why;
      const off = why !== undefined;
      if (button.disabled !== off) button.disabled = off;
      draw();
    },
    rename(text: string): void {
      name = text;
      draw();
    },
  };
}

// --- Notices ---------------------------------------------------------------------------------------------------------

/**
 * The notice of a place (`.notice-wash`, style.css): a thin wash inside the pane it concerns, its icon at the start, one
 * line of words, and its way forward at the end. `warning` is for what can do harm.
 */
export function notice(options: { text: Label; icon?: string; action?: HTMLElement; tone?: "pending" | "warning"; class?: string; role?: "status" | "alert" }): HTMLElement {
  return h("div", {
    class: classes("notice-wash", options.class), role: options.role ?? "status",
    "data-tone": options.tone === "warning" ? "warning" : undefined,
  }, icon(options.icon ?? "triangle-alert"), words(options.text), options.action);
}

/**
 * What a place shows while it has nothing yet (`.empty-state`, style.css): an icon, a title, one sentence that says why,
 * and at most the one action that changes it. When the header of the view already offers that action, give none.
 */
export function emptyState(options: { icon: string; title: Label; text?: Label; action?: HTMLElement; class?: string }): HTMLElement {
  return h("div", { class: classes("empty-state", options.class) }, icon(options.icon),
    typeof options.title === "string" ? h("h2", {}, options.title) : options.title,
    options.text === undefined ? undefined : typeof options.text === "string" ? h("p", { class: "setting-note" }, options.text) : options.text,
    options.action);
}

// --- Fields and controls -------------------------------------------------------------------------------------------------

/** A text field (`.field`): an input, or a text area with `rows`. */
export function textField(options: { attributes?: Attributes; class?: string; rows?: number }): HTMLInputElement | HTMLTextAreaElement {
  const attributes = { class: classes("field", options.class), autocomplete: "off", spellcheck: "false", ...options.attributes };
  return options.rows ? h("textarea", { rows: String(options.rows), ...attributes }) : h("input", { type: "text", ...attributes });
}

/** A native menu in the look of a field (`.field`). */
export function selectField(options: { class?: string; attributes?: Attributes; choices?: { value: string; label: Label }[] }): HTMLSelectElement {
  const select = h("select", { class: classes("field", options.class), ...options.attributes });
  for (const choice of options.choices ?? []) {
    select.append(h("option", { value: choice.value }, typeof choice.label === "string" ? choice.label : choice.label.textContent ?? ""));
  }
  return select;
}

/** An on/off switch (`.switch`): `input` is the checkbox, `root` what goes in the page. */
export function switchControl(options: { attributes?: Attributes; class?: string } = {}): { root: HTMLElement; input: HTMLInputElement } {
  const input = h("input", { type: "checkbox", switch: true, role: "switch", ...options.attributes });
  return { input, root: h("span", { class: classes("switch", options.class) }, input, h("span", { "aria-hidden": "true" })) };
}

/** One option of `segments`: its value, its words (a label, or several nodes), an icon, and a class or attributes of its own, such as a tip. */
export type SegmentChoice = { value: string; label: Label | Child[]; icon?: string; class?: string; attributes?: Attributes; /** Attributes of the radio input of a `radio` group. */ input?: Attributes };

function segmentOption(options: { name: string; radio?: string }, choice: SegmentChoice): HTMLElement {
  const content = [choice.icon ? icon(choice.icon) : undefined, ...(Array.isArray(choice.label) ? choice.label : [words(choice.label)])];
  if (options.radio) {
    return h("label", { class: choice.class, ...choice.attributes },
      h("input", { type: "radio", name: options.radio, value: choice.value, ...choice.input }), h("span", {}, ...content));
  }
  return h("button", { type: "button", class: choice.class, [`data-${options.name}`]: choice.value, "aria-pressed": "false", ...choice.attributes }, ...content);
}

/**
 * An exclusive choice (`.segments`, its pill placed by segments.ts). Each option is a button with its value in
 * `data-<name>`, or a radio when `radio` names the group. `icons` shows the icon of each option beside its words.
 * Give every option in `choices`; a list that changes with the data is set again with `fillSegments`.
 */
export function segments(options: SegmentsOptions & { choices: SegmentChoice[] }): HTMLElement {
  const group = segmentsGroup(options);
  fillSegments(group, options, options.choices);
  return group;
}

type SegmentsOptions = {
  name: string;
  label?: string;
  labelledBy?: string;
  radio?: string;
  icons?: boolean;
  fit?: boolean;
  class?: string;
};

/** An empty `segments` group, for a list of options that comes with the data. Fill it with `fillSegments`. */
export function segmentsGroup(options: SegmentsOptions): HTMLElement {
  return h("div", {
    class: classes("segments", options.icons && "segment-icons", options.radio && "radio-segments", options.class),
    role: options.radio ? "radiogroup" : "group", "aria-label": options.label, "aria-labelledby": options.labelledBy, "data-fit": options.fit,
  });
}

/** Sets the options of a `segments` group again, with its pill. */
export function fillSegments(group: HTMLElement, options: { name: string; radio?: string }, choices: SegmentChoice[]): void {
  group.replaceChildren(...choices.map(choice => segmentOption(options, choice)), h("span", { class: "segment-indicator", "aria-hidden": "true" }));
}

// --- Rows ------------------------------------------------------------------------------------------------------------

/** A title with its note under it (`.option-text`): the words of a row or a choice card. */
export function textBlock(label: Label, note?: Label | Child, options: { plain?: boolean } = {}): HTMLElement {
  const title = typeof label === "string" ? h("span", {}, label) : label;
  if (!options.plain) title.classList.add("setting-label");
  const under = typeof note === "string" ? h("span", { class: "setting-note" }, note) : note;
  return h("span", { class: "option-text" }, title, under);
}

/**
 * A line of settings in a tool (`.setting-row`): its icon, its label, a `note` under the label when given (the two in
 * `.option-text`), and its control at the end. `icon` is a name, a node of its own (a brand mark), or nothing, which
 * keeps its place empty so the words line up. A `label` element row (`as: "label"`) lets a click on the words reach
 * the control; a `button` row (`as: "button"`) is a whole line that does one thing, such as adding an item. `plain` keeps a label node as it is, for words that are not a title (a total, a status line).
 */
export function settingRow(options: {
  icon?: string | HTMLElement;
  label: Label;
  note?: Label | Child;
  control?: Child | Child[];
  class?: string;
  as?: "div" | "label" | "button";
  plain?: boolean;
  attributes?: Attributes;
}): HTMLElement {
  const lead = typeof options.icon === "string" ? icon(options.icon) : options.icon ?? h("span", { "aria-hidden": "true" });
  let text: HTMLElement;
  if (options.note === undefined) {
    text = typeof options.label === "string" ? h("span", {}, options.label) : options.label;
    if (!options.plain) text.classList.add("setting-label");
  } else {
    text = textBlock(options.label, options.note, { plain: options.plain });
  }
  const controls = Array.isArray(options.control) ? options.control : [options.control];
  const tag = options.as ?? "div";
  const attributes = { class: classes("setting-row", options.class), ...(tag === "button" ? { type: "button" } : {}), ...options.attributes };
  return h(tag, attributes, lead, text, ...controls);
}
