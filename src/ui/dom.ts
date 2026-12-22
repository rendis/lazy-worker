/** Small DOM pieces that every view and window builds with: elements, words that follow the language, and collapses. */
import type { Message } from "../i18n/messages";
import { fadeText } from "./motion";

export type Child = Node | string | false | undefined;

export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K, attributes: Record<string, string | boolean | undefined> = {}, ...children: Child[]
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  for (const [name, value] of Object.entries(attributes)) {
    if (value === true) node.setAttribute(name, "");
    else if (value !== false && value !== undefined) node.setAttribute(name, value);
  }
  node.append(...children.filter((child): child is Node | string => Boolean(child)));
  return node;
}

export function icon(name: string): HTMLElement {
  return h("i", { "data-lucide": name });
}

let iconRenderer = (): void => {};
/** The page says once how its `data-lucide` marks become icons (`main.ts`), so a piece that builds icons later can draw them. */
export function setIconRenderer(render: () => void): void {
  iconRenderer = render;
}
/** Draws the icons of what was added since the last call. */
export function drawIcons(): void {
  iconRenderer();
}

/** An icon-only control with its tip and its accessible name, both `text`. The tip shows on hover and on keyboard focus. */
export function tipped(button: HTMLElement, text: string): HTMLElement {
  button.setAttribute("aria-label", text);
  return h("span", { class: "tip", "data-tip": text }, button);
}

/** Sets a text only when it changes, so a render that repeats does not touch the page. */
export function setText(node: HTMLElement, text: string): void {
  if (node.textContent !== text) node.textContent = text;
}

export function setAttribute(node: HTMLElement, name: string, value: string): void {
  if (node.getAttribute(name) !== value) node.setAttribute(name, value);
}

/** Turns a control on or off, touching the page only when its state changes. */
export function setDisabled(control: HTMLButtonElement | HTMLInputElement | HTMLSelectElement, disabled: boolean): void {
  if (control.disabled !== disabled) control.disabled = disabled;
}

export { fill } from "./fill";

/**
 * The words of one module or window. `bind` sets a text or an attribute from a message now, and `retranslate` sets
 * every one again when the language changes. `track` keeps any other function that sets words.
 */
export function labels(translate: (key: Message) => string) {
  const applies: (() => void)[] = [];
  /** `now` false waits for the first change of language, for a function that needs what is built after it. */
  const track = (apply: () => void, now = true): void => {
    if (now) apply();
    applies.push(apply);
  };
  return {
    track,
    bind<T extends HTMLElement>(node: T, key: Message, attribute?: string): T {
      track(() => {
        if (attribute) setAttribute(node, attribute, translate(key));
        else setText(node, translate(key));
      });
      return node;
    },
    retranslate(): void {
      for (const apply of applies) apply();
    },
  };
}

/** Opens or closes a `.collapse`. A closed one takes no focus. */
export function setCollapse(node: HTMLElement, open: boolean): void {
  node.toggleAttribute("data-open", open);
  node.inert = !open;
}

/** Content that opens and closes over a short time (`.collapse`), and cannot be reached while closed. */
export function collapse(...children: Child[]) {
  const root = h("div", { class: "collapse", inert: true }, h("div", {}, ...children));
  return { root, set: (open: boolean) => setCollapse(root, open) };
}

/** A note that opens with a text and closes when the text is empty. The last text stays while it closes. */
export function note(warning = false) {
  const text = h("p", { class: "setting-note", "data-warning": warning });
  const box = collapse(text);
  return {
    root: box.root,
    text,
    set(message: string): void {
      if (message !== "") fadeText(text, message);
      box.set(message !== "");
    },
  };
}

/** A trigger and the `.collapse` it opens. `set` opens or closes it, as a render does from the state it keeps. */
export type Disclosure = { trigger: HTMLButtonElement; root: HTMLElement; readonly open: boolean; set(open: boolean): void };

let disclosures = 0;

/**
 * Ties a trigger to the `.collapse` it opens: `aria-expanded`, `aria-controls`, and `inert` while closed. The chevron
 * of the trigger (`.disclosure-chevron`) turns with `aria-expanded`. A click opens or closes it and then calls `onChange`.
 */
export function mountDisclosure(trigger: HTMLButtonElement, panel: HTMLElement, onChange?: (open: boolean) => void): Disclosure {
  if (!panel.id) panel.id = `disclosure-${++disclosures}`;
  trigger.classList.add("disclosure");
  trigger.setAttribute("aria-controls", panel.id);
  const set = (open: boolean): void => {
    setAttribute(trigger, "aria-expanded", String(open));
    setCollapse(panel, open);
  };
  set(panel.hasAttribute("data-open"));
  trigger.addEventListener("click", () => {
    const open = trigger.getAttribute("aria-expanded") !== "true";
    set(open);
    onChange?.(open);
  });
  return { trigger, root: panel, get open() { return trigger.getAttribute("aria-expanded") === "true"; }, set };
}

/** Opens every fold above a node through the trigger of each, from the outside in. */
export function unfold(node: Element): void {
  const outer = node.parentElement?.closest(".collapse:not([data-open])");
  if (!outer) return;
  unfold(outer);
  document.querySelector<HTMLElement>(`[aria-controls="${outer.id}"][aria-expanded="false"]`)?.click();
}

/** The chevron of a disclosure trigger. */
export function disclosureChevron(): HTMLElement {
  const node = icon("chevron-right");
  node.classList.add("disclosure-chevron");
  return node;
}

/**
 * A disclosure whose trigger shows its chevron and then `label`. The trigger is a `.disclosure-row` (a setting line with
 * a label and a note) unless `class` names another look, such as `.disclosure-link` for a link inside a heading.
 * `chevron: "end"` puts the chevron last, for a list row that leads with its own icon.
 */
export function disclosure(
  options: { label: Child[]; look?: "row" | "link"; class?: string; chevron?: "start" | "end"; onChange?: (open: boolean) => void },
  ...children: Child[]
): Disclosure {
  return mountDisclosure(disclosureTrigger(options.label, options), collapse(...children).root, options.onChange);
}

/**
 * The trigger of a disclosure, the only place that writes `.disclosure-row` and `.disclosure-link`. `look` is `row` (a
 * setting line, the default) or `link` (a link inside a heading); a `class` of its own takes the place of `row`'s look
 * and is added to `link`'s. `attributes` are the ones a page gives it (`aria-expanded`, `aria-controls`).
 */
export function disclosureTrigger(
  label: Child[],
  options: { look?: "row" | "link"; class?: string; chevron?: "start" | "end"; attributes?: Record<string, string | boolean | undefined> } = {},
): HTMLButtonElement {
  const chevron = disclosureChevron();
  const look = options.look === "link" ? "text-link disclosure-link" : options.class ? undefined : "disclosure-row";
  return h("button", { type: "button", class: [look, options.class].filter(Boolean).join(" "), ...options.attributes },
    ...(options.chevron === "end" ? [...label, chevron] : [chevron, ...label]));
}
