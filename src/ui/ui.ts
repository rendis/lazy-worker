/**
 * The component library of the interface. Every button, notice, field, switch, choice, row and empty state of a view
 * is built here, and only here: a view composes these and never builds one of them by hand
 * (`npm run check:ui`, scripts/check-ui.mjs, refuses it). A piece that is missing is added here, with its one CSS
 * class, and then used everywhere. Larger pieces have their own module and are listed in AGENTS.md ("Building views"):
 * `tabset` (tabs.ts), `card` (cards.ts), `mountWindow` (windows.ts), `collapse`, `note` and `disclosure` (dom.ts).
 *
 * Words: a `label` is a string, or a node from `bind` when the words follow the language.
 *
 * Pages: index.html writes none of these pieces. It leaves a slot, `<tag data-ui="builder" data-ui-...>`, or for a window
 * `<template data-ui="window" id="...-window">`, and `mountUi` (the first call of main.ts) replaces each slot with what its
 * builder makes. A slot keeps its `id`, its `class` and every other attribute (`data-label`, `aria-*`, `hidden`, `disabled`),
 * which go to the piece it becomes; `data-ui-*` attributes are the options of the builder, and words are `data-ui-words`
 * (a key of `messages`, which main.ts keeps in the language), or the text of the slot where no key exists.
 */
import { disclosureTrigger, drawIcons, h, icon, type Child } from "./dom";
import { messages, type Message } from "../i18n/messages";
import { inTiming, outTiming, reducedMotion, setHidden } from "./motion";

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
  /** An icon after the words, such as an arrow that leads on. */
  trailing?: string;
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
  }, options.icon ? icon(options.icon) : undefined, ...(Array.isArray(options.label) ? options.label : [words(options.label)]),
  options.trailing ? icon(options.trailing) : undefined);
  if (options.onClick) button.addEventListener("click", options.onClick);
  return button;
}

/** How long a button keeps saying that it opens after the app took the request: the system shows the window a moment later. */
const OPENING_HOLD = 2500;

/**
 * Marks a button as opening, or takes the mark away, for a view that draws from its state: the ring sits after the
 * icon, which hides, so the icon stays the first child. `whileOpening` does this around a call.
 */
export function setOpening(button: HTMLElement, opening: boolean): void {
  if (button.hasAttribute("data-opening") === opening) return;
  button.toggleAttribute("data-opening", opening);
  if (!opening) {
    button.removeAttribute("aria-busy");
    button.querySelector(":scope > .busy-ring")?.remove();
    return;
  }
  button.setAttribute("aria-busy", "true");
  const ring = h("span", { class: "busy-ring", "aria-hidden": "true" });
  const first = button.firstElementChild;
  if (first) first.after(ring); else button.prepend(ring);
}

/**
 * Shows that a button opens something that takes a moment (a screen, a terminal, a window of another device): a ring
 * turns in the place of its icon, its word says so, and a second press does nothing. It ends when `run` fails, or
 * `OPENING_HOLD` after it succeeds, because the window that opens comes from the system a moment later.
 */
export async function whileOpening<T>(buttons: { button: HTMLButtonElement; word?: HTMLElement; opening?: string }[], run: () => Promise<T>): Promise<T | undefined> {
  if (buttons.some(({ button }) => button.hasAttribute("data-opening"))) return undefined;
  const restore = buttons.map(({ button, word, opening }) => {
    const before = word?.textContent ?? "";
    setOpening(button, true);
    if (word && opening) word.textContent = opening;
    return () => {
      setOpening(button, false);
      if (word && opening && word.textContent === opening) word.textContent = before;
    };
  });
  const end = () => restore.forEach(put => put());
  try {
    const result = await run();
    window.setTimeout(end, OPENING_HOLD);
    return result;
  } catch (error) {
    end();
    throw error;
  }
}

/** Changes the tone of an `actionButton` that is on the page: the forward action of a flow is primary only while nothing blocks it. */
export function setTone(button: HTMLElement, tone: "primary" | "secondary"): void {
  button.classList.toggle("outline", tone !== "primary");
}

/** A link inside a sentence (`.text-link`): underlined words, never a way to run a command. `danger` is for a destructive one. */
export function textLink(options: { label: Label | Child[]; tone?: "danger"; class?: string; attributes?: Attributes; onClick?: (event: MouseEvent) => void }): HTMLButtonElement {
  const link = h("button", { type: "button", class: classes("text-link", options.tone === "danger" && "danger-link", options.class), ...options.attributes },
    ...(Array.isArray(options.label) ? options.label : [words(options.label)]));
  if (options.onClick) link.addEventListener("click", options.onClick);
  return link;
}

/**
 * A tip around its content (`.tip`): `text` shows on hover and keyboard focus, or `textKey` (a message key that main.ts
 * translates and keeps in the language). Put any element in it; a disabled button needs it to say why it is off.
 */
export function tip(options: { as?: "span" | "div"; text?: string; textKey?: Message; class?: string; attributes?: Attributes }, ...children: Child[]): HTMLElement {
  return h(options.as ?? "span", { class: classes("tip", options.class), "data-tip": options.text, "data-tip-text": options.textKey, ...options.attributes }, ...children);
}

/**
 * A card that opens under its control on hover and keyboard focus (`.hover-card`): what a tip cannot hold, such as rows
 * and a bar. It only informs: it takes no focus, a press on the control closes it, and so does Escape. The caller fills
 * `panel`; `end` lines it up with the end of the control.
 */
export function hoverCard(anchor: HTMLElement, options: { id: string; class?: string; end?: boolean }): { root: HTMLElement; panel: HTMLElement } {
  const panel = h("div", { class: classes("popover hover-card-panel", options.class), id: options.id, role: "tooltip" });
  const root = h("span", { class: "hover-card", "data-end": options.end ? "" : undefined }, anchor, panel);
  anchor.setAttribute("aria-describedby", options.id);
  let closing = 0;
  const set = (open: boolean) => {
    window.clearTimeout(closing);
    // The pointer crosses the gap between the control and its card without closing it.
    if (open) panel.toggleAttribute("data-open", true);
    else closing = window.setTimeout(() => panel.removeAttribute("data-open"), 120);
  };
  root.addEventListener("pointerenter", () => set(true));
  root.addEventListener("pointerleave", () => set(false));
  anchor.addEventListener("focus", () => { if (anchor.matches(":focus-visible")) set(true); });
  anchor.addEventListener("blur", () => set(false));
  anchor.addEventListener("click", () => set(false));
  anchor.addEventListener("keydown", event => { if (event.key === "Escape") set(false); });
  return { root, panel };
}

/** The sliding pill of a `segments` group or of a tab bar (`.segment-indicator`), which segments.ts places. */
export function segmentIndicator(): HTMLElement {
  return h("span", { class: "segment-indicator", "aria-hidden": "true" });
}

/** Gives an element that exists already its tip, or takes it away: its `data-tip` is set where its words change. */
export function setTip(node: HTMLElement, on: boolean): void {
  node.classList.toggle("tip", on);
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

/** The question before an action, as `confirmCard` makes it. */
export type ConfirmCard = {
  /** Shows the card at `anchor`, the button that asked. Another open question is cancelled first. */
  open(anchor: HTMLElement): void;
  /** Takes the card away without an answer (neither `onYes` nor `onNo` runs): for a place whose state ended the question. */
  close(): void;
  isOpen(): boolean;
  root: HTMLElement; question: HTMLElement; yes: HTMLButtonElement; no: HTMLButtonElement;
};

/** The one open question of the page: opening another cancels it. */
let openConfirm: { cancel(): void } | undefined;
let confirmIds = 0;

/**
 * The one question before an action (`.confirm-card`): a small card that floats at the button that asked, as a popover of
 * the system does. It takes no room, so nothing of the page moves, hides or reflows, and the button stays where it is
 * (`aria-expanded="true"` while the card shows). The card holds a mark of its tone, the question in bold, an optional plain
 * line under it (`detail`), one filled button with the verb of the action (`yesIcon`, the action's own glyph), and a small
 * cross for Cancel. Escape, a press outside, and a press on the button that asked answer it with Cancel too, and so does the
 * button scrolling out of sight or going away. It opens below the button, its end on the button's end, above it when there
 * is no room, always inside the window and the dialog that hold the button. Focus goes to the cross, and back to the button.
 *
 * Build it once with its words and answers, then `open(anchor)` it from the button's press; `close()` takes it away
 * without an answer. Only one question shows at a time.
 */
export function confirmCard(options: {
  question: Label; yes: Label; onYes?: () => void; onNo?: () => void; class?: string;
  /** The icon of the yes, the glyph of the action it confirms (`trash-2` for Delete). */
  yesIcon?: string;
  yesAttributes?: Attributes; noAttributes?: Attributes;
  /** A plain line under the question that says what the answer does. */
  detail?: Label;
  /** `danger` (the default, red) is for what cannot be undone; `warning` (amber) for a grant that can be taken back; `primary` is for a question about something safe, such as an export. */
  tone?: "danger" | "warning" | "primary";
}): ConfirmCard {
  const tone = options.tone ?? "danger";
  const id = `confirm-${++confirmIds}`;
  const question = typeof options.question === "string" ? h("span", {}, options.question) : options.question;
  question.classList.add("confirm-question");
  question.id = `${id}-question`;
  const detail = options.detail === undefined ? undefined : h("span", { class: "confirm-detail", id: `${id}-detail` }, options.detail);
  const yes = actionButton({
    tone: "primary", icon: options.yesIcon ?? (tone === "danger" ? "trash-2" : "check"), label: options.yes,
    class: "confirm-yes", attributes: options.yesAttributes,
  });
  const cancel = iconButton({ icon: "x", label: messages.en.cancel, class: "confirm-no", attributes: { "data-confirm-no": "", "data-label": "cancel", ...options.noAttributes } });
  cancel.root.dataset.tipText = "cancel";
  const no = cancel.button;
  const root = h("div", {
    class: classes("confirm-card", options.class), "data-tone": tone, role: "alertdialog",
    "aria-labelledby": question.id, "aria-describedby": detail?.id,
  },
  h("span", { class: "confirm-mark", "aria-hidden": "true" }, icon(tone === "primary" ? "circle-help" : "triangle-alert")),
  h("span", { class: "confirm-body" }, question, detail),
  h("span", { class: "confirm-answers" }, yes, cancel.root));

  let anchor: HTMLElement | undefined;
  let hadExpanded: string | null = null;
  let frame = 0;
  /** The ancestors of the anchor that clip it: when it leaves their box, it left the sight of the person. */
  let clips: Element[] = [];
  let bounds: Element | null = null;

  const handle = { cancel: () => finish(false) };

  const outside = (event: PointerEvent): void => {
    const target = event.target as Node | null;
    if (!anchor || (target && root.contains(target))) return;
    // A press on the button that asked closes the card, and its click must not open it again.
    if (target && anchor.contains(target)) swallowClick(anchor);
    finish(false);
  };
  // Before any other listener of the page, so Escape answers the question and never closes the window under it.
  const keys = (event: KeyboardEvent): void => {
    if (event.key !== "Escape" || event.isComposing) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    finish(false);
  };

  /** The anchor is on the page, shown, not inert, and inside every pane that clips it: the question still points at it. */
  function shown(node: HTMLElement): boolean {
    if (!node.isConnected || node.getClientRects().length === 0 || node.closest("[inert]")) return false;
    const at = node.getBoundingClientRect();
    return clips.every(clip => {
      const box = clip.getBoundingClientRect();
      return at.bottom > box.top + 2 && at.top < box.bottom - 2 && at.right > box.left + 2 && at.left < box.right - 2;
    });
  }

  /** Where the card goes: below the anchor, its end on the anchor's end, above when there is no room, inside the bounds. */
  function place(): void {
    if (!anchor) return;
    const at = anchor.getBoundingClientRect();
    const room = { left: 0, top: 0, right: window.innerWidth, bottom: window.innerHeight };
    if (bounds) {
      const box = bounds.getBoundingClientRect();
      room.left = Math.max(room.left, box.left);
      room.top = Math.max(room.top, box.top);
      room.right = Math.min(room.right, box.right);
      room.bottom = Math.min(room.bottom, box.bottom);
    }
    const width = root.offsetWidth;
    const height = root.offsetHeight;
    // A small window (the floating panel) keeps a smaller edge, so the card still fits whole.
    const edge = Math.max(0, Math.min(8, (room.bottom - room.top - height) / 2, (room.right - room.left - width) / 2));
    const gap = 6;
    const below = at.bottom + gap + height <= room.bottom - edge;
    const above = !below && at.top - gap - height >= room.top + edge;
    const wanted = above ? at.top - gap - height : at.bottom + gap;
    const top = Math.max(room.top + edge, Math.min(wanted, room.bottom - edge - height));
    // Its end on the anchor's end; an anchor near the start of its room gets the card from its own start instead.
    const end = at.right - width >= room.left + edge ? at.right - width : at.left;
    const left = Math.max(room.left + edge, Math.min(end, room.right - edge - width));
    root.toggleAttribute("data-above", above);
    // A transformed or contained ancestor is the box a fixed card is placed in, not the window: the card is moved by what it is off.
    const shift = fixedOrigin();
    root.style.setProperty("left", `${Math.round(left - shift.x)}px`);
    root.style.setProperty("top", `${Math.round(top - shift.y)}px`);
  }
  /** The corner of the box a fixed card is placed in, measured once per open on a still card. */
  let origin: { x: number; y: number } | undefined;
  function fixedOrigin(): { x: number; y: number } {
    if (origin) return origin;
    const before = { left: root.style.left, top: root.style.top, transform: root.style.transform, animations: root.getAnimations() };
    before.animations.forEach(animation => animation.pause());
    root.style.setProperty("left", "0px");
    root.style.setProperty("top", "0px");
    root.style.setProperty("transform", "none");
    const box = root.getBoundingClientRect();
    origin = { x: box.left, y: box.top };
    root.style.left = before.left;
    root.style.top = before.top;
    root.style.transform = before.transform;
    before.animations.forEach(animation => animation.play());
    return origin;
  }
  // Every frame while it shows: it follows its anchor through a resize, a scroll of any pane, and a change of the layout.
  function follow(): void {
    if (!anchor) return;
    if (!shown(anchor)) { finish(false); return; }
    place();
    frame = requestAnimationFrame(follow);
  }

  function finish(answer: boolean | undefined): void {
    if (!anchor) return;
    const from = anchor;
    anchor = undefined;
    cancelAnimationFrame(frame);
    if (openConfirm === handle) openConfirm = undefined;
    document.removeEventListener("pointerdown", outside, true);
    window.removeEventListener("keydown", keys, true);
    if (hadExpanded === null) from.removeAttribute("aria-expanded");
    else from.setAttribute("aria-expanded", hadExpanded);
    const focused = root.contains(document.activeElement) || document.activeElement === document.body;
    leave(root);
    if (focused && from.isConnected && from.getClientRects().length > 0 && !from.closest("[inert]")) from.focus({ preventScroll: true });
    if (answer === true) options.onYes?.();
    else if (answer === false) options.onNo?.();
  }

  yes.addEventListener("click", () => finish(true));
  no.addEventListener("click", () => finish(false));

  return {
    root, question, yes, no,
    isOpen: () => anchor !== undefined,
    close: () => finish(undefined),
    open(target: HTMLElement): void {
      if (anchor === target) return;
      if (anchor) finish(undefined);
      clips = [];
      for (let node = target.parentElement; node && node !== document.body && node !== document.documentElement; node = node.parentElement) {
        const style = getComputedStyle(node);
        if (style.overflowX !== "visible" || style.overflowY !== "visible") clips.push(node);
      }
      // A button that is not in sight asks nothing: a view that draws from its state may open it while it is hidden.
      if (!shown(target)) return;
      const other = openConfirm;
      openConfirm = handle;
      anchor = target;
      origin = undefined;
      hadExpanded = target.getAttribute("aria-expanded");
      target.setAttribute("aria-expanded", "true");
      // Inside a window the card lives in its overlay, which is neither covered nor made inert while the window shows; a page
      // that is one panel (the floating panel) marks its root with `data-confirm-bounds`, which holds the card and bounds it.
      // In a view, the card stays in the view: it never covers the sidebar.
      const layer = target.closest(".log-overlay, [data-confirm-bounds]") ?? document.body;
      bounds = target.closest(".log-window, [role=dialog], [data-confirm-bounds], main");
      leaving.get(root)?.();
      layer.append(root);
      drawIcons();
      place();
      enter(root);
      no.focus({ preventScroll: true });
      document.addEventListener("pointerdown", outside, true);
      window.addEventListener("keydown", keys, true);
      frame = requestAnimationFrame(follow);
      // Last, so a place that draws from its state and reopens this one on the other's Cancel finds it open already.
      if (other && other !== handle) other.cancel();
    },
  };
}

/** Drops the click that follows a press on `node`: the press closed a card, and the click would open it again. */
function swallowClick(node: HTMLElement): void {
  const swallow = (event: MouseEvent): void => {
    if (event.target instanceof Node && node.contains(event.target)) {
      event.preventDefault();
      event.stopImmediatePropagation();
    }
    stop();
  };
  const stop = (): void => {
    window.clearTimeout(timer);
    window.removeEventListener("click", swallow, true);
  };
  window.addEventListener("click", swallow, true);
  const timer = window.setTimeout(stop, 800);
}

/** The end of a card that is fading out, so an open in the middle of it keeps the card. */
const leaving = new WeakMap<HTMLElement, () => void>();

/** A card comes from its anchor: a fade with a small scale and slide from the side of the button. */
function enter(card: HTMLElement): void {
  if (reducedMotion.matches || !card.animate) return;
  const from = card.hasAttribute("data-above") ? "translateY(4px) scale(.97)" : "translateY(-4px) scale(.97)";
  card.animate([{ opacity: 0, transform: from }, { opacity: 1, transform: "none" }], inTiming);
}

/** A card leaves with a fade, then goes from the page. */
function leave(card: HTMLElement): void {
  if (reducedMotion.matches || !card.animate) { card.remove(); return; }
  const animation = card.animate([{ opacity: 1 }, { opacity: 0 }], { ...outTiming, fill: "forwards" });
  let done = false;
  const end = (): void => {
    if (done) return;
    done = true;
    leaving.delete(card);
    animation.cancel();
    card.remove();
  };
  // An open while it fades keeps the card: the fade stops and the card stays.
  leaving.set(card, () => { done = true; leaving.delete(card); animation.cancel(); });
  void animation.finished.then(end, end);
  window.setTimeout(end, outTiming.duration + 60);
}

/**
 * A search field (`.search-field`): a lens, the text, and an icon button that clears it, hidden while the text is empty.
 * The piece only; the place that uses it filters on `input` and clears on the button and on Escape.
 */
export function searchField(options: { placeholder: string; clearLabel: string; class?: string }): {
  root: HTMLLabelElement; input: HTMLInputElement; clear: HTMLElement; clearButton: HTMLButtonElement; setWords(placeholder: string, clearLabel: string): void;
} {
  const input = h("input", {
    class: "search-field-input", type: "text", autocomplete: "off", spellcheck: "false", maxlength: "200",
    placeholder: options.placeholder, "aria-label": options.placeholder,
  });
  const clearControl = iconButton({ icon: "x", label: options.clearLabel, class: "search-field-clear" });
  // The tip wrapper is what hides and shows, so a hidden button leaves no empty box in the line.
  setHidden(clearControl.root, true);
  const root = h("label", { class: classes("search-field", options.class) }, icon("search"), input, clearControl.root);
  return {
    root, input, clear: clearControl.root, clearButton: clearControl.button,
    setWords(placeholder, clearLabel) {
      input.placeholder = placeholder;
      input.setAttribute("aria-label", placeholder);
      clearControl.setLabel(clearLabel);
    },
  };
}

/** A tool's status in words (`.status`, with its dot): `data-mode` says off, manual or another state, and the caller sets the words. */
export function statusLabel(options: { class?: string; attributes?: Attributes } = {}): HTMLElement {
  return h("span", { class: classes("status", options.class), "data-mode": "off", role: "status", ...options.attributes }, "Off");
}

/**
 * The power button of a tool, a card or a server (`.power`): a switch that stays recessed in teal while on. `busy` adds
 * the spinner that takes the place of the power mark while a change runs. `route` is the small size of a route list, and `header` the size of a view header.
 */
export function powerButton(options: { label?: string; labelledBy?: string; size?: "route" | "header"; busy?: boolean; attributes?: Attributes; onClick?: (event: MouseEvent) => void } = {}): HTMLButtonElement {
  const button = h("button", {
    type: "button", class: options.size === "route" ? "power route-power" : options.size === "header" ? "power" : "power catalog-power", role: "switch", "aria-checked": "false",
    "aria-label": options.label, "aria-labelledby": options.labelledBy, ...options.attributes,
  }, icon("power"), options.busy && icon("loader-circle"));
  if (options.onClick) button.addEventListener("click", options.onClick);
  return button;
}

/**
 * The Quick start switch of a tool (`.switch.catalog-switch`): `labelledBy` names the word and the tool it belongs to,
 * and `hint` is what its tip says. Give `input` to adopt one that is made already. The input is returned to be wired.
 */
export function quickStartSwitch(options: { labelledBy?: string; hint?: string | false; attributes?: Attributes; input?: HTMLInputElement }): { root: HTMLLabelElement; input: HTMLInputElement } {
  const input = options.input ?? h("input", { type: "checkbox", role: "switch", disabled: true, ...options.attributes });
  if (options.labelledBy) {
    input.removeAttribute("aria-label");
    input.setAttribute("aria-labelledby", options.labelledBy);
  }
  // `hint: false` leaves the tip to what holds the switch: the Quick start pill carries it over its whole surface.
  return { input, root: h("label", { class: "switch catalog-switch", "data-quick-start-hint": options.hint === false ? undefined : options.hint ?? "" }, input, h("span", { "aria-hidden": "true" })) };
}

/**
 * The "At open" mark of a row of Home (`.bolt-toggle`): a bolt that is filled and tinted when the tool turns on by itself
 * when Lazy Worker opens, and an outline when it does not. It is a toggle button (`aria-pressed`), never a switch, so the
 * power switch at the edge of the row stays the only one. `labelledBy` names the word and the tool; the tip is written by
 * the frame (`data-quick-tip`) for what the mark does now. The button is returned to be wired.
 */
export function boltToggle(options: { labelledBy?: string; attributes?: Attributes }): { root: HTMLElement; button: HTMLButtonElement } {
  const button = h("button", { type: "button", class: "bolt-toggle", "aria-pressed": "false", disabled: true, ...options.attributes }, icon("zap"));
  if (options.labelledBy) button.setAttribute("aria-labelledby", options.labelledBy);
  return { button, root: h("span", { class: "tip bolt-tip", "data-quick-tip": true, "data-tip": "" }, button) };
}

/**
 * The controls of anything that turns on (`.tool-pills`), one standard everywhere: a pill with what it does, its status
 * in words, how long it runs, and its switch; and, unless `quick` is left out, a pill with Quick start and its switch. Each pill names itself, so
 * nothing reads as an unnamed control. `name` carries the id that labels the power and the Quick start switch.
 * The Quick start pill carries its tip over its whole surface, and the frame writes it for what it turns on, whether it
 * is marked, and the startup setting. `tip` says in plain words what turning it on does; leave it out when the power carries a tip of its own (a reason
 * it is off). `extra` follows the status, such as a permission warning.
 */
export function pills(parts: {
  glyph: HTMLElement; name: HTMLElement; tip?: { key?: Message; text?: string }; status: HTMLElement; extra?: Child;
  timer?: HTMLElement; power: Child; quick?: HTMLInputElement; hint?: string;
  /** What Quick start turns on, in words, when it is not a tool (a provider's name). Its tip names it. */
  quickName?: string;
}): { root: HTMLElement; quickRoot?: HTMLLabelElement } {
  parts.name.classList.add("tool-pill-name");
  const quickId = `${parts.name.id}-quick`;
  // The whole pill carries the tip (`data-quick-tip`), which the frame writes for what it turns on and its state.
  const quickRoot = parts.quick && h("label", { class: "tool-pill quick-switch tip", "data-quick-tip": true, "data-quick-name": parts.quickName, "data-tip": parts.hint },
    icon("zap"), h("span", { class: "tool-pill-name", id: quickId, "data-text": "quickStart" }, messages.en.quickStart),
    quickStartSwitch({ input: parts.quick, labelledBy: `${quickId} ${parts.name.id}`, hint: false }).root);
  const content = [parts.glyph, parts.name, parts.status, parts.extra, parts.timer, parts.power];
  const main = parts.tip
    ? tip({ as: "div", class: "tool-pill", textKey: parts.tip.key, text: parts.tip.text ?? (parts.tip.key && messages.en[parts.tip.key]) }, ...content)
    : h("div", { class: "tool-pill" }, ...content);
  return { root: h("div", { class: "tool-pills", role: "group", "aria-labelledby": parts.name.id }, main, quickRoot), quickRoot };
}

/** The `pills` of a tool, bound by the frame through their `data-tool-*`. Its name labels the power, `<id>-pill-name`. */
/** `quick: false` leaves Quick start out, for a tool that stays as the person left it (Detect meetings). */
export function toolPills(options: { id: string; icon: string; name: Message; tip: Message; tool: string; timer?: boolean; extra?: Child; quick?: boolean }): {
  root: HTMLElement; power: HTMLButtonElement; status: HTMLElement;
} {
  const nameId = `${options.id}-pill-name`;
  const status = statusLabel({ attributes: { "data-tool-status": options.tool } });
  const power = powerButton({ size: "header", labelledBy: nameId, attributes: { "data-tool-power": options.tool, disabled: true } });
  const { root } = pills({
    glyph: icon(options.icon), name: h("span", { id: nameId, "data-text": options.name }, messages.en[options.name]), tip: { key: options.tip },
    status, extra: options.extra, power,
    timer: options.timer === false ? undefined : h("span", { class: "session-timer", role: "timer", "aria-hidden": "true", "data-tool-timer": options.tool }),
    quick: options.quick === false ? undefined : h("input", { type: "checkbox", role: "switch", disabled: true, "data-tool-include": options.tool }),
  });
  return { root, power, status };
}

/**
 * A button that copies text (`.icon-button`, icon only): `copy` does the copying through the app's pasteboard, and the icon
 * turns into a check for a moment when it worked. `onError` gets a failure. `label` is the tip, "Copy the ...".
 */
export function copyButton(options: {
  label: string; copy: () => Promise<unknown>; onError?: (error: unknown) => void; class?: string; attributes?: Attributes;
  /** What the tip says for a moment after the copy ("Copied"): a function reads it in the language of that moment. */
  copied?: string | (() => string);
}): ReturnType<typeof iconButton> {
  let timer: number | undefined;
  let label = options.label;
  const made = iconButton({ icon: "copy", label, class: classes("copy-button", options.class), attributes: options.attributes });
  made.button.append(icon("check"));
  made.button.addEventListener("click", () => {
    void options.copy().then(() => {
      made.button.setAttribute("data-copied", "");
      const copied = typeof options.copied === "function" ? options.copied() : options.copied;
      if (copied) made.setLabel(copied);
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        made.button.removeAttribute("data-copied");
        made.setLabel(label);
      }, 1400);
    }).catch(error => options.onError?.(error));
  });
  return { ...made, setLabel(text: string): void { label = text; made.setLabel(text); } };
}

/** A small option you press (`.chip`): an icon, words, and an icon at the end when given. */
export function chip(options: { label: Label; icon?: string | HTMLElement; trailing?: string; class?: string; attributes?: Attributes; onClick?: (event: MouseEvent) => void }): HTMLButtonElement {
  const button = h("button", { type: "button", class: classes("chip", options.class), ...options.attributes },
    typeof options.icon === "string" ? icon(options.icon) : options.icon, words(options.label), options.trailing ? icon(options.trailing) : undefined);
  if (options.onClick) button.addEventListener("click", options.onClick);
  return button;
}

/**
 * How far a long job is (`.progress-bar`): `set` takes a share from 0 to 1, or null while the job cannot say (the bar
 * then moves on its own). `paused` dims it. Its label names the job for assistive technology.
 */
export function progressBar(options: { label?: string; class?: string } = {}): {
  root: HTMLElement; set(share: number | null): void; paused(on: boolean): void;
} {
  const root = h("span", {
    class: classes("progress-bar", options.class), role: "progressbar", "aria-valuemin": "0", "aria-valuemax": "100",
    ...(options.label ? { "aria-label": options.label } : {}),
  }, h("span", {}));
  return {
    root,
    set(share) {
      root.toggleAttribute("data-indeterminate", share === null);
      if (share === null) {
        root.removeAttribute("aria-valuenow");
        return;
      }
      const clamped = Math.min(1, Math.max(0, share));
      root.setAttribute("aria-valuenow", String(Math.floor(clamped * 100)));
      root.style.setProperty("--progress", String(clamped));
    },
    paused(on) {
      root.toggleAttribute("data-paused", on);
    },
  };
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

/**
 * One option of an exclusive choice told in full (`.choice-card`): its icon in a tile, its name, a line of what it is,
 * the facts that decide it as small tags (`tags`: needs internet, private, its size), and a place at its foot (`foot`)
 * for its state or its one action. A ring at its corner fills with a check when it is the chosen one. The card is a
 * radio of its group (`role="radiogroup"` on the parent), so a press anywhere on it chooses it; an action in its foot
 * stops the press, so it never chooses by accident.
 */
export function choiceCard(options: {
  icon: string | HTMLElement; title: Label; note: Label;
  tags?: { label: Label; icon?: string; tone?: "good" | "download" }[]; foot?: Child; class?: string; attributes?: Attributes;
}) {
  const lead = typeof options.icon === "string" ? icon(options.icon) : options.icon;
  const tags = options.tags?.length
    ? h("div", { class: "choice-card-tags" }, ...options.tags.map(tag => h("span", { class: "choice-card-tag", "data-tone": tag.tone }, tag.icon ? icon(tag.icon) : undefined, tag.label)))
    : undefined;
  const foot = h("div", { class: "choice-card-foot" }, options.foot);
  foot.addEventListener("click", event => { if ((event.target as HTMLElement).closest("button, select, a")) event.stopPropagation(); });
  const root = h("div", { class: classes("choice-card", options.class), role: "radio", tabindex: "0", "aria-checked": "false", ...options.attributes },
    h("span", { class: "choice-card-mark", "aria-hidden": "true" }, icon("check")),
    h("span", { class: "choice-card-icon", "aria-hidden": "true" }, lead),
    h("span", { class: "choice-card-title" }, options.title),
    h("p", { class: "choice-card-note" }, options.note), tags, foot);
  root.addEventListener("keydown", event => {
    if (event.target !== root || (event.key !== " " && event.key !== "Enter")) return;
    event.preventDefault();
    root.click();
  });
  return { root, foot, select(on: boolean): void { root.setAttribute("aria-checked", String(on)); } };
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
  const root = tip({ text: label }, button);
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
export function notice(options: { text: Label; icon?: string; action?: HTMLElement; tone?: "pending" | "warning"; class?: string; role?: "status" | "alert"; attributes?: Attributes }): HTMLElement {
  return h("div", {
    class: classes("notice-wash", options.class), role: options.role ?? "status",
    "data-tone": options.tone === "warning" ? "warning" : undefined, ...options.attributes,
  }, icon(options.icon ?? "triangle-alert"), words(options.text), options.action);
}

/**
 * What a place shows while it has nothing yet (`.empty-state`, style.css): an icon, a title, one sentence that says why,
 * and at most the one action that changes it. When the header of the view already offers that action, give none.
 */
export function emptyState(options: { icon: string; title: Label; text?: Label; action?: HTMLElement; /** More below the action, for a place that asks for something, such as the locked vault. */ more?: Child[]; class?: string; attributes?: Attributes }): HTMLElement {
  return h("div", { class: classes("empty-state", options.class), ...options.attributes }, icon(options.icon),
    typeof options.title === "string" ? h("h2", {}, options.title) : options.title,
    options.text === undefined ? undefined : typeof options.text === "string" ? h("p", { class: "setting-note" }, options.text) : options.text,
    options.action, ...(options.more ?? []));
}

/**
 * The title that a summary proposes (`.suggest-bar`, style.css): a sparkle, the proposal, and its Accept and Edit. The person
 * answers; nothing renames a meeting by itself. `before` goes between the proposal and the buttons (the field that Edit asks
 * in place), `after` at the end (its Save).
 */
export function suggestionBar(options: { accept: Label; edit: Label; before?: Child[]; after?: Child[]; class?: string }): {
  root: HTMLElement; text: HTMLElement; accept: HTMLButtonElement; edit: HTMLButtonElement;
} {
  const text = h("span", { class: "suggest-text" });
  const accept = actionButton({ icon: "check", label: options.accept, tone: "primary" });
  const edit = actionButton({ icon: "pencil", label: options.edit });
  const root = h("div", { class: classes("suggest-bar", options.class), role: "status" }, icon("sparkles"), text, ...(options.before ?? []), accept, edit, ...(options.after ?? []));
  return { root, text, accept, edit };
}

// --- Fields and controls -------------------------------------------------------------------------------------------------

/** A text field (`.field`): an input, or a text area with `rows`. */
export function textField(options: { attributes?: Attributes; class?: string; rows?: number }): HTMLInputElement | HTMLTextAreaElement {
  const attributes = { class: classes("field", options.class), autocomplete: "off", spellcheck: "false", ...options.attributes };
  return options.rows ? h("textarea", { rows: String(options.rows), ...attributes }) : h("input", { type: "text", ...attributes });
}

/**
 * A compound input whose leading icon and text input share one outer focus border (`.lw-icon-field`).
 * An optional submit button stays independently focusable without highlighting the field wrapper.
 */
export function iconField(options: {
  type?: "text" | "search" | "url";
  label: string;
  icon: string | Element;
  submit?: HTMLButtonElement;
  class?: string;
  attributes?: Attributes;
  onSubmit?: (value: string, event: SubmitEvent) => void;
}): { field: HTMLElement; input: HTMLInputElement } {
  const leading = typeof options.icon === "string" ? icon(options.icon) : options.icon;
  leading.setAttribute("aria-hidden", "true");
  const input = h("input", {
    type: options.type ?? "search",
    placeholder: options.label,
    "aria-label": options.label,
    autocomplete: "off",
    spellcheck: "false",
    ...options.attributes,
  });
  const tag = options.submit || options.onSubmit ? "form" : "div";
  const field = h(tag, { class: classes("lw-icon-field", options.class) }, leading, input);
  if (options.submit) {
    options.submit.type = "submit";
    field.append(options.submit);
  }
  if (options.onSubmit && field instanceof HTMLFormElement) {
    field.addEventListener("submit", event => {
      event.preventDefault();
      options.onSubmit?.(input.value, event);
    });
  }
  return { field, input };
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
export function switchControl(options: { attributes?: Attributes; class?: string; /** Attributes of `root`, such as the Quick start hint. */ root?: Attributes } = {}): { root: HTMLElement; input: HTMLInputElement } {
  const input = h("input", { type: "checkbox", switch: true, role: "switch", ...options.attributes });
  return { input, root: h("span", { class: classes("switch", options.class), ...options.root }, input, h("span", { "aria-hidden": "true" })) };
}

/** One option of `segments`: its value, its words (a label, or several nodes), an icon, and a class or attributes of its own, such as a tip. */
export type SegmentChoice = { value: string; /** Shows a tip, whose words the caller sets in `data-tip`. */ tip?: boolean; label: Label | Child[]; icon?: string; class?: string; attributes?: Attributes; /** Attributes of the radio input of a `radio` group. */ input?: Attributes };

function segmentOption(options: { name: string; radio?: string }, choice: SegmentChoice): HTMLElement {
  const content = [choice.icon ? icon(choice.icon) : undefined, ...(Array.isArray(choice.label) ? choice.label : [words(choice.label)])];
  if (options.radio) {
    return h("label", { class: classes(choice.tip && "tip", choice.class) || undefined, ...choice.attributes },
      h("input", { type: "radio", name: options.radio, value: choice.value, ...choice.input }), h("span", {}, ...content));
  }
  return h("button", { type: "button", class: classes(choice.tip && "tip", choice.class) || undefined, [`data-${options.name}`]: choice.value, "aria-pressed": "false", ...choice.attributes }, ...content);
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
  /** Any other attribute of the group, such as `data-selection` or `aria-describedby`. */
  attributes?: Attributes;
};

/** An empty `segments` group, for a list of options that comes with the data. Fill it with `fillSegments`. */
export function segmentsGroup(options: SegmentsOptions): HTMLElement {
  return h("div", {
    class: classes("segments", options.icons && "segment-icons", options.radio && "radio-segments", options.class),
    role: options.radio ? "radiogroup" : "group", "aria-label": options.label, "aria-labelledby": options.labelledBy, "data-fit": options.fit,
    ...options.attributes,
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

// --- Help, warnings, disclosure triggers and bulk actions ---------------------------------------------------------------

/**
 * A help button with its popover (`.help-button`, `.help-panel`): `root` holds both. The popover shows the `content` you
 * give, or, with `clip`, a paragraph and the clip of the tool (`.help-clip`, a video that modules.ts plays while it
 * shows). `mountTools` (modules.ts) wires every `[data-help-button]`, so a button built here needs nothing more.
 */
export function helpPopover(options: {
  labelKey: Message; glyph?: string; class?: string; buttonClass?: string; panelClass?: string; panelId?: string; content?: Node[]; clip?: boolean;
  attributes?: Attributes;
}): { root: HTMLElement; button: HTMLButtonElement; panel: HTMLElement } {
  const button = h("button", {
    type: "button", class: classes("help-button", options.buttonClass), "data-help-button": true, "data-label": options.labelKey,
    "aria-label": english(options.labelKey), "aria-expanded": "false", "aria-controls": options.panelId,
  }, icon(options.glyph ?? "circle-help"));
  const clip = options.clip ? [
    h("p"),
    h("button", { type: "button", class: "help-clip", "data-label": "enlargeClip", "aria-label": messages.en.enlargeClip, "aria-pressed": "false" },
      h("video", { muted: true, loop: true, playsinline: true, preload: "none", tabindex: "-1" }), icon("maximize-2")),
  ] : [];
  const panel = h("div", { class: classes("popover help-panel", options.panelClass), id: options.panelId, "aria-hidden": "true", inert: true }, ...clip, ...(options.content ?? []));
  return { root: h("div", { class: options.class, ...options.attributes }, button, panel), button, panel };
}

/**
 * What a place shows while a feature waits for a permission (`.permission-missing`): "Permission missing" and the one
 * action that fixes it, "Allow". Whoever builds it lifts `hidden` while the permission is missing and answers `allow`.
 */
export function permissionMissing(options: { feature: string; label?: Message; detailsTip?: Message; class?: string; attributes?: Attributes }): { root: HTMLElement; allow: HTMLButtonElement } {
  const allow = actionButton({
    icon: "lock-keyhole-open", label: h("span", { "data-text": "permissionAllow" }, messages.en.permissionAllow), class: "permission-missing-allow",
    attributes: { "data-permission-allow": options.feature },
  });
  const label = options.label ?? "permissionMissing";
  const content = [icon("triangle-alert"), h("span", { "data-text": label }, messages.en[label])];
  const badge = options.detailsTip
    ? tip({ textKey: options.detailsTip }, h("button", { type: "button", class: "permission-missing-label", "data-permission-details": options.feature }, ...content))
    : h("span", { class: "permission-missing-label" }, ...content);
  const root = h("span", { class: classes("permission-missing", options.class), "data-permission-missing": options.feature, hidden: true, ...options.attributes },
    badge, allow);
  return { root, allow };
}

/** What a permission is now, in words (`.permission-state`): `allowed`, `missing` (it waits for the person) or `idle` (not needed yet). */
export type PermissionStateKind = "allowed" | "missing" | "idle";
export function permissionState(options: { class?: string; attributes?: Attributes } = {}): HTMLElement {
  return h("span", { class: classes("permission-state", options.class), "data-state": "idle", role: "status", ...options.attributes },
    icon("circle-check"), h("span"));
}
export function setPermissionState(node: HTMLElement, state: PermissionStateKind, words: string): void {
  node.dataset.state = state;
  node.lastElementChild!.textContent = words;
}

/**
 * The Quick start bulk actions (`.selected-action`): Start selected and Stop selected on one surface that crossfades
 * between them (`updateQuickStartMode` in modules.ts sets `data-mode`). The one place that writes them.
 */
export function bulkActions(options: { class?: string; attributes?: Attributes } = {}): HTMLElement {
  const action = (id: string, glyph: string, key: Message, hidden: boolean): HTMLButtonElement => h("button", {
    id, class: "selected-action", type: "button", disabled: true, "aria-hidden": hidden ? "true" : undefined, tabindex: hidden ? "-1" : undefined,
  }, icon(glyph), h("span", { "data-text": key }, english(key)));
  return h("div", { class: options.class, "data-mode": "start", ...options.attributes },
    action("start-selected", "power", "startSelected", false), action("stop-selected", "square", "stopSelected", true),
    h("span", { class: "selected-action-surface", "aria-hidden": "true" }));
}

/**
 * Sizes the bulk actions to their longest words on one line (`--selected-action-width`), measured on a copy outside the
 * layout, so the surface keeps one width between Start selected and Stop selected. Call it once the words are set.
 */
export function fitBulkActions(root: HTMLElement): void {
  const widths = [...root.querySelectorAll<HTMLButtonElement>(".selected-action")].map(button => {
    const probe = button.cloneNode(true) as HTMLButtonElement;
    probe.removeAttribute("id");
    probe.style.cssText = "position: fixed; inset: auto; width: max-content; visibility: hidden; pointer-events: none;";
    document.body.append(probe);
    const width = Math.ceil(probe.getBoundingClientRect().width);
    probe.remove();
    return width;
  });
  if (widths.length) root.style.setProperty("--selected-action-width", `${Math.max(...widths)}px`);
}

// --- Windows ---------------------------------------------------------------------------------------------------------

/**
 * A window over the view (`.log-overlay` with its `.log-window`), the only place that writes their markup. `id` is the
 * overlay's, and the ids of the rest follow it (`<base>-title`, `<base>-close`, `<base>-back`, with `base` the id without
 * "-window"). The header holds a `back` button when given, the icon, the title, `headerActions`, a divider when asked, and
 * the close button; `body` follows, then `footer`. Open it with `mountWindow` (windows.ts), which takes `root` and `close`.
 */
export function windowShell(options: {
  id: string;
  /** Classes of the window itself, after `log-window`. */
  class?: string;
  /** Attributes of the window itself, such as `aria-describedby`. `role` and `aria-labelledby` are set here. */
  attributes?: Attributes;
  /** A Lucide name, or a node of its own that keeps its place for the page to fill. */
  icon?: string | HTMLElement;
  title?: string;
  /** `data-text` of the title, so main.ts keeps it in the language. */
  titleKey?: Message;
  /** A line under the title (the heading then groups the two, in `headingClass`). */
  subtitle?: HTMLElement;
  headingClass?: string;
  /** Wraps the title and `titleActions` in a row of this class. */
  titleClass?: string;
  titleActions?: Node[];
  headerActions?: Node[];
  divider?: boolean;
  back?: { label: string; key?: Message };
  /** No header at all: the window labels itself through its attributes. */
  headerless?: boolean;
  body?: Node[];
  footer?: HTMLElement;
}): { root: HTMLElement; section: HTMLElement } {
  const base = options.id.replace(/-window$/, "");
  const section = h("section", {
    class: classes("log-window", options.class), role: "dialog", "aria-labelledby": options.headerless ? undefined : `${base}-title`, ...options.attributes,
  });
  if (!options.headerless) {
    const title = h("h2", { id: `${base}-title`, "data-text": options.titleKey }, options.title ?? (options.titleKey ? english(options.titleKey) : undefined));
    const heading = options.titleClass ? h("div", { class: options.titleClass }, title, ...(options.titleActions ?? [])) : title;
    const lead = options.icon === undefined ? undefined : typeof options.icon === "string" ? icon(options.icon) : options.icon;
    const back = options.back && iconButton({
      icon: "arrow-left", label: options.back.label, tip: false, attributes: { id: `${base}-back`, "data-label": options.back.key, hidden: true },
    }).button;
    const close = iconButton({ icon: "x", label: messages.en.close, tip: false, attributes: { id: `${base}-close`, "data-label": "close" } }).button;
    const grouped = options.subtitle ? h("div", { class: options.headingClass }, heading, options.subtitle) : heading;
    section.append(h("header", {}, back, lead, grouped, ...(options.headerActions ?? []),
      options.divider ? h("span", { class: "header-divider", "aria-hidden": "true" }) : undefined, close));
  }
  section.append(...(options.body ?? []), ...(options.footer ? [options.footer] : []));
  return { root: h("div", { class: "log-overlay", id: options.id, inert: true }, section), section };
}

// --- Slots -----------------------------------------------------------------------------------------------------------

const english = (key: string): string => (messages.en as Record<string, string>)[key] ?? "";
const option = (node: Element, name: string): string | undefined => node.getAttribute(`data-ui-${name}`) ?? undefined;
const flag = (node: Element, name: string): boolean => node.hasAttribute(`data-ui-${name}`);

/** The attributes a slot keeps for the piece it becomes: all but its options, its class, and the names in `skip`. */
function carried(slot: Element, ...skip: string[]): Attributes {
  const kept: Attributes = {};
  for (const { name, value } of slot.attributes) {
    if (name === "data-ui" || name.startsWith("data-ui-") || name === "class" || skip.includes(name)) continue;
    kept[name] = value;
  }
  return kept;
}

/** The words of a slot: a `data-text` span for its key, or the plain text it holds. */
function wordsOf(slot: Element): Label | undefined {
  const key = option(slot, "words");
  const id = option(slot, "label-id");
  if (key) return h("span", { id, "data-text": key }, english(key));
  const text = slot.textContent?.trim();
  return text ? (id ? h("span", { id }, text) : text) : undefined;
}

/** Elements only: a slot's content without the white space between its tags. */
const elementsOf = (slot: Element): HTMLElement[] => [...slot.children].filter((child): child is HTMLElement => child instanceof HTMLElement);

/** The label of a row: the words of its key, with its info tip when it has one. */
function labelOf(slot: Element): HTMLElement | undefined {
  const key = option(slot, "words");
  if (!key) return undefined;
  const target = option(slot, "for");
  const label = h(target ? "label" : "span", { class: "setting-label", id: option(slot, "label-id"), for: target, "data-text": key }, english(key));
  if (!slot.hasAttribute("data-ui-info")) return label;
  const infoId = option(slot, "info-id");
  return h("span", { class: "option-name" }, label, infoTip({ textKey: option(slot, "info") || undefined, attributes: infoId ? { id: infoId } : undefined }));
}

const SLOTS: Record<string, (slot: HTMLElement) => Node> = {
  tip: slot => tip({ text: option(slot, "text"), textKey: option(slot, "text-key") as Message | undefined, class: slot.className || undefined, attributes: carried(slot) },
    ...[...slot.childNodes].filter(node => node.nodeType !== Node.TEXT_NODE || node.textContent?.trim())),
  help: slot => helpPopover({
    labelKey: (slot.getAttribute("data-label") ?? "howItWorks") as Message, glyph: option(slot, "icon"), class: slot.className || undefined,
    buttonClass: option(slot, "button-class"), panelClass: option(slot, "panel-class"), panelId: option(slot, "panel-id"), clip: flag(slot, "clip"),
    content: elementsOf(slot), attributes: carried(slot, "data-label"),
  }).root,
  bulkActions: slot => bulkActions({ class: slot.className || undefined, attributes: carried(slot) }),
  disclosureRow: slot => disclosureTrigger([
    h("span", { class: "setting-label", "data-text": option(slot, "words") }, english(option(slot, "words") ?? "")),
    h("span", { class: "setting-note", "data-text": option(slot, "note") }, english(option(slot, "note") ?? "")),
  ], { attributes: carried(slot) }),
  actionButton: slot => actionButton({
    label: wordsOf(slot), icon: option(slot, "icon"), trailing: option(slot, "icon-end"), tone: (option(slot, "tone") ?? "primary") as "primary" | "secondary" | "danger",
    class: slot.className || undefined, attributes: carried(slot),
  }),
  recordButton: slot => recordButton({ label: wordsOf(slot) ?? "", class: slot.className || undefined, attributes: carried(slot) }),
  iconButton: slot => {
    const glyphs = [...(option(slot, "icon")?.split(" ") ?? []).map(icon), ...elementsOf(slot)];
    const key = slot.getAttribute("data-label");
    const label = slot.getAttribute("aria-label") ?? (key ? english(key) : "");
    const made = iconButton({ icon: glyphs[0] as HTMLElement, label, tip: flag(slot, "tip"), class: slot.className || undefined, attributes: carried(slot, "aria-label") });
    if (!label) made.button.removeAttribute("aria-label");
    made.button.append(...glyphs.slice(1));
    return made.root;
  },
  infoTip: slot => infoTip({ textKey: option(slot, "text"), glyph: option(slot, "icon"), class: slot.className || undefined, attributes: carried(slot) }),
  field: slot => textField({ class: slot.className || undefined, attributes: carried(slot) }),
  powerButton: slot => powerButton({ size: "header", attributes: carried(slot) }),
  switch: slot => {
    const hint = slot.getAttribute("data-quick-start-hint");
    return switchControl({
      class: slot.className || undefined, attributes: carried(slot, "data-quick-start-hint"), root: hint === null ? undefined : { "data-quick-start-hint": hint },
    }).root;
  },
  segments: slot => segments({
    name: option(slot, "name") ?? "", radio: option(slot, "radio"), icons: flag(slot, "icons"), fit: flag(slot, "fit"),
    class: slot.className || undefined, attributes: carried(slot),
    choices: elementsOf(slot).filter(choice => choice.hasAttribute("data-ui-choice")).map(choice => ({
      value: option(choice, "value") ?? "", label: wordsOf(choice) ?? "", icon: option(choice, "icon"), class: choice.className || undefined,
      attributes: carried(choice, "checked"), input: choice.hasAttribute("checked") ? { checked: true } : undefined,
    })),
  }),
  settingRow: slot => {
    const kids = elementsOf(slot);
    const partOf = (name: string): HTMLElement | undefined => kids.find(kid => kid.getAttribute("data-ui-part") === name);
    const [lead, own, aside] = [partOf("lead"), partOf("label"), partOf("note")];
    const noteKey = option(slot, "note");
    aside?.classList.add("setting-note");
    for (const kid of [lead, own, aside]) kid?.removeAttribute("data-ui-part");
    return settingRow({
      icon: lead ?? option(slot, "icon"), label: own ?? labelOf(slot) ?? "",
      note: noteKey ? h("span", { class: "setting-note", id: option(slot, "note-id"), "data-text": noteKey }, english(noteKey)) : aside,
      as: option(slot, "as") as "label" | undefined, plain: flag(slot, "plain") || slot.hasAttribute("data-ui-info") || own !== undefined,
      class: slot.className || undefined, attributes: carried(slot), control: kids.filter(kid => kid !== lead && kid !== own && kid !== aside),
    });
  },
  notice: slot => {
    const [text, action] = elementsOf(slot);
    return notice({
      text: text ?? "", icon: option(slot, "icon"), action, tone: option(slot, "tone") as "warning" | undefined,
      class: slot.className || undefined, role: slot.getAttribute("role") === "alert" ? "alert" : undefined, attributes: carried(slot, "role"),
    });
  },
};

/** What a `<template data-ui="window">` becomes: its attributes and its marked children shape the shell, the rest is the body. */
function windowOf(template: HTMLTemplateElement): HTMLElement {
  const content = [...template.content.cloneNode(true).childNodes];
  const take = (name: string): HTMLElement[] => {
    const found = content.filter((node): node is HTMLElement => node instanceof HTMLElement && node.hasAttribute(`data-ui-${name}`));
    for (const node of found) {
      node.removeAttribute(`data-ui-${name}`);
      content.splice(content.indexOf(node), 1);
    }
    return found;
  };
  const headerActions = take("header");
  const titleActions = take("title-extra");
  const [subtitle] = take("subtitle");
  const [footer] = take("footer");
  const iconId = option(template, "icon-id");
  return windowShell({
    id: template.id, class: template.className || undefined, attributes: carried(template, "id"),
    icon: iconId ? h("span", { class: option(template, "icon-class"), id: iconId }) : option(template, "icon"),
    titleKey: option(template, "title") as Message | undefined, title: option(template, "title-text"),
    subtitle, headingClass: option(template, "heading-class"), titleClass: option(template, "title-class"), titleActions, headerActions,
    divider: flag(template, "divider"), headerless: flag(template, "headerless"), back: flag(template, "back") ? { label: english("back"), key: "back" } : undefined,
    body: content.filter(node => node.nodeType !== Node.TEXT_NODE || node.textContent?.trim()), footer,
  }).root;
}

/** Replaces each slot below `root` with its builder's piece, the innermost first, so a slot that holds others reads them built. */
function mountSlots(root: ParentNode): void {
  for (const slot of [...root.querySelectorAll<HTMLElement>("[data-ui]")].reverse()) {
    const builder = SLOTS[slot.dataset.ui ?? ""];
    if (!builder) throw new Error(`No builder for the slot "${slot.dataset.ui}"`);
    slot.replaceWith(builder(slot));
  }
}

/**
 * Builds every piece that a page leaves as a slot. Run it first, before anything looks for an id: windows first (their
 * bodies hold slots too), then the slots of the page and of its templates.
 */
export function mountUi(root: Document = document): void {
  for (const template of root.querySelectorAll<HTMLTemplateElement>('template[data-ui="window"]')) template.replaceWith(windowOf(template));
  for (const template of root.querySelectorAll<HTMLTemplateElement>("template:not([data-ui])")) mountSlots(template.content);
  mountSlots(root);
}
