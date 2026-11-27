/** Small DOM pieces that every view and window builds with: elements, words that follow the language, and collapses. */
import type { Message } from "./messages";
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

/** Sets a text only when it changes, so a render that repeats does not touch the page. */
export function setText(node: HTMLElement, text: string): void {
  if (node.textContent !== text) node.textContent = text;
}

export function setAttribute(node: HTMLElement, name: string, value: string): void {
  if (node.getAttribute(name) !== value) node.setAttribute(name, value);
}

/** Puts values into the `{name}` markers of a translated text. */
export function fill(text: string, values: Record<string, string | number>): string {
  return text.replace(/\{(\w+)\}/g, (marker, key: string) => key in values ? String(values[key]) : marker);
}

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
