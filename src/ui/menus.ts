import { drawIcons, h, icon, setAttribute, setText } from "./dom";
import { confirmCard, iconButton, setTip } from "./ui";

/**
 * A popover that opens under its trigger (the `.popover` of the app) and closes on a press outside, on Escape, and on
 * `close`. The panel is made by the caller, inside the element that holds the trigger, which is `position: relative`.
 * Escape closes only this popover. A close while the focus is inside gives it back to the trigger.
 */
export type Popover = { open(): void; close(): void; toggle(): void; isOpen(): boolean };

export function mountPopover(trigger: HTMLElement, panel: HTMLElement, options: { onOpen?: () => void; onClose?: () => void } = {}): Popover {
  panel.classList.add("popover");
  panel.inert = true;
  const api: Popover = {
    isOpen: () => panel.hasAttribute("data-open"),
    open() {
      if (api.isOpen()) return;
      options.onOpen?.();
      panel.setAttribute("data-open", "");
      panel.inert = false;
      setAttribute(trigger, "aria-expanded", "true");
      document.addEventListener("pointerdown", outside, true);
    },
    close() {
      if (!api.isOpen()) return;
      const inside = panel.contains(document.activeElement);
      panel.removeAttribute("data-open");
      panel.inert = true;
      if (inside) trigger.focus({ preventScroll: true });
      setAttribute(trigger, "aria-expanded", "false");
      document.removeEventListener("pointerdown", outside, true);
      options.onClose?.();
    },
    toggle() {
      if (api.isOpen()) api.close();
      else api.open();
    },
  };
  const outside = (event: PointerEvent) => {
    const target = event.target as Node;
    // A question that a row of the panel asked floats outside it, and answering it is no press outside.
    if (target instanceof Element && target.closest(".confirm-card")) return;
    if (!panel.contains(target) && !trigger.contains(target)) api.close();
  };
  trigger.setAttribute("aria-haspopup", "true");
  trigger.setAttribute("aria-expanded", "false");
  trigger.addEventListener("click", () => api.toggle());
  const escape = (event: KeyboardEvent) => {
    if (event.key !== "Escape" || !api.isOpen()) return;
    event.preventDefault();
    event.stopPropagation();
    api.close();
    trigger.focus({ preventScroll: true });
  };
  panel.addEventListener("keydown", escape);
  trigger.addEventListener("keydown", escape);
  return api;
}

/**
 * A row of a menu that asks before it acts. The question is a `confirmCard` at the row, so the menu keeps its size and
 * nothing of it moves; the yes is the row's own verb.
 */
export function askRow(options: {
  glyph: string; label: string; question: string; detail?: string; danger?: boolean;
  /** A tip on the row. */
  tip?: string;
  /** Asks only when it returns true. Otherwise the action runs at once. */
  needsAsk?: () => boolean;
  /** The row shows but does nothing now; its tip says why. */
  disabled?: boolean;
  run: () => void | Promise<void>;
  fail: (error: unknown) => void;
}) {
  const face = h("button", { type: "button", class: "menu-item" }, icon(options.glyph), h("span", {}, options.label));
  const run = () => {
    Promise.resolve(options.run()).catch(options.fail);
  };
  // The yes is the row's own verb ("Delete"), so the answer says what it does.
  const ask = confirmCard({
    question: options.question, detail: options.detail, yes: options.label, yesIcon: options.glyph, tone: options.danger ? "danger" : "primary",
    onYes: run,
  });
  const root = h("div", { class: "menu-row", "data-danger": String(!!options.danger) }, face);
  if (options.tip) {
    setTip(face, true);
    face.dataset.tip = options.tip;
  }
  if (options.disabled) face.setAttribute("aria-disabled", "true");
  face.addEventListener("click", () => {
    if (options.disabled) return;
    if (options.needsAsk?.() ?? true) ask.open(face);
    else run();
  });
  return { root, face, reset: () => ask.close(), text: { label: face.querySelector("span")!, question: ask.question } };
}

/** One choice of a `moreMenu`: its icon and verb, and the question it asks first when it cannot be undone. */
export type MenuChoice = {
  glyph: string;
  label: string;
  run: () => void | Promise<void>;
  /** Asks this in the row before it runs, with `label` as the yes. */
  question?: string;
  /** A plain line under the question that says what the answer does and keeps. */
  detail?: string;
  danger?: boolean;
  /** Says what the choice does and keeps, as a tip on its row. */
  tip?: string;
  /** Shown but not available now (only for a choice that asks); `tip` says why. */
  disabled?: boolean;
  /** A hairline above this choice, to part the choices that read or copy from the ones that remove. */
  rule?: boolean;
  /** How deep the choice sits in a tree, such as a folder inside another: its row starts further in. */
  depth?: number;
  /** Answers a finished run in the row itself (its icon and words change) and closes the menu a moment later, as "Copied" does. */
  done?: { glyph: string; label: string };
};

/** The choices of every More menu on the page, by its root, so the search finds what a menu holds. */
const menuChoices = new WeakMap<Element, () => MenuChoice[]>();

/** What a More menu would offer now: the icon and the words of each choice. Empty for an element that is no menu. */
export function choicesOf(root: Element): { glyph: string; label: string }[] {
  try {
    return (menuChoices.get(root)?.() ?? []).map(({ glyph, label }) => ({ glyph, label }));
  } catch {
    return [];
  }
}

/**
 * The one "More" button of a row (`ellipsis`, its name as a tip) and its menu: the secondary actions of the row, so a row
 * shows its main action and this button, never a line of icons. The menu is built from `choices` each time it opens, sits
 * over everything (`position: fixed`, below the button or above it when there is no room) so no scroll area cuts it, and
 * closes on a choice, a press outside, Escape, and a scroll.
 */
export function moreMenu(options: {
  label: string;
  choices: () => MenuChoice[];
  fail: (error: unknown) => void;
  class?: string;
  /** The icon of the button. The three dots by default. */
  icon?: string;
  /** The button sits at the start of its tile, so the menu grows to the end instead of over what comes before the tile. */
  fromStart?: boolean;
  /** Draws the icons of the choices after the menu is built (they are made when it opens). */
  refreshIcons?: () => void;
}): { root: HTMLElement; button: HTMLButtonElement; close(): void; setLabel(text: string): void; disable(reason: string | undefined): void } {
  const trigger = iconButton({ icon: options.icon ?? "ellipsis", label: options.label, class: options.class });
  const panel = h("div", { class: "menu more-menu-panel" });
  const root = h("span", { class: "more-menu" }, trigger.root, panel);
  panel.addEventListener("keydown", event => { menuArrows(event, panel); });
  menuChoices.set(root, options.choices);
  let rows: { reset(): void }[] = [];
  const popover = mountPopover(trigger.button, panel, {
    onOpen: build,
    onClose: () => {
      rows.forEach(row => row.reset());
      window.removeEventListener("scroll", onScroll, true);
    },
  });
  function onScroll(event: Event): void {
    if (!panel.contains(event.target as Node)) popover.close();
  }
  function build(): void {
    rows = [];
    queueMicrotask(drawIcons);
    panel.replaceChildren(...menuRows(options.choices(), { close: popover.close, fail: options.fail, refreshIcons: options.refreshIcons, rows }));
    options.refreshIcons?.();
  }
  /** Below the button, its end on the button's end (it grows to the start, or to the end with `fromStart`), above it when the window has no room under it. */
  function place(): void {
    const at = trigger.button.getBoundingClientRect();
    const height = panel.offsetHeight;
    const above = at.bottom + 6 + height > window.innerHeight - 8 && at.top - 6 - height > 8;
    panel.toggleAttribute("data-above", above);
    // Never past the window: a menu with no room above or below slides up until it fits.
    const top = Math.max(8, Math.min(above ? at.top - 6 - height : at.bottom + 6, window.innerHeight - height - 8));
    const end = Math.max(8, window.innerWidth - (options.fromStart ? at.left + panel.offsetWidth : at.right));
    panel.style.setProperty("top", `${top}px`);
    panel.style.setProperty("right", `${end}px`);
    // A parent with `container-type` is the box a fixed panel is placed in, not the window: the panel is moved by what it is off.
    const motion = panel.style.transform;
    panel.style.setProperty("transform", "none");
    const got = panel.getBoundingClientRect();
    panel.style.transform = motion;
    const offTop = got.top - top;
    const offEnd = got.right - (window.innerWidth - end);
    if (Math.abs(offTop) > 0.5) panel.style.setProperty("top", `${top - offTop}px`);
    if (Math.abs(offEnd) > 0.5) panel.style.setProperty("right", `${end + offEnd}px`);
  }
  // `mountPopover` toggles on the same click first, so the panel already has its size here.
  trigger.button.addEventListener("click", () => {
    if (!popover.isOpen()) return;
    place();
    window.addEventListener("scroll", onScroll, true);
    panel.querySelector<HTMLElement>("button")?.focus({ preventScroll: true });
  });
  return {
    root, button: trigger.button, close: popover.close, setLabel: trigger.setLabel,
    /** Turns the button off with the reason as its tip, for a menu with nothing to offer now, or back on. */
    disable: (reason: string | undefined) => trigger.disable(reason, options.label),
  };
}

/** Up and Down move through the rows of a menu, around its ends. */
function menuArrows(event: KeyboardEvent, panel: HTMLElement): void {
  if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
  event.preventDefault();
  const items = [...panel.querySelectorAll<HTMLElement>(".menu-item:not([inert] *)")];
  const now = items.indexOf(document.activeElement as HTMLElement);
  const next = event.key === "ArrowDown" ? (now + 1) % items.length : (now - 1 + items.length) % items.length;
  items[next]?.focus();
}

/** The rows of a menu, each closing it with `close`: a plain choice runs, one with a `question` asks in its row first. */
function menuRows(choices: MenuChoice[], menu: { close(): void; fail: (error: unknown) => void; refreshIcons?: () => void; rows: { reset(): void }[] }): HTMLElement[] {
  return choices.flatMap(choice => [...(choice.rule ? [h("hr", { class: "menu-rule" })] : []), choiceRow(choice)]);
  function choiceRow(choice: MenuChoice): HTMLElement {
    if (choice.question) {
      const row = askRow({
        glyph: choice.glyph, label: choice.label, question: choice.question, detail: choice.detail, danger: choice.danger, tip: choice.tip, disabled: choice.disabled, fail: menu.fail,
        run: async () => {
          menu.close();
          await choice.run();
        },
      });
      menu.rows.push(row);
      return row.root;
    }
    const words = h("span", {}, choice.label);
    const item = h("button", { type: "button", class: "menu-item" }, icon(choice.glyph), words);
    if (choice.depth) item.style.setProperty("--depth", String(choice.depth));
    item.addEventListener("click", () => {
      const { done } = choice;
      if (!done) {
        menu.close();
        Promise.resolve(choice.run()).catch(menu.fail);
        return;
      }
      Promise.resolve(choice.run()).then(() => {
        setText(words, done.label);
        item.querySelector("svg, i")?.setAttribute("data-lucide", done.glyph);
        menu.refreshIcons?.();
        window.setTimeout(menu.close, 700);
      }).catch(menu.fail);
    });
    return item;
  }
}

/**
 * The menu of a secondary click (a right click, a two-finger click, the menu key or Shift+F10), as in the Finder: the
 * actions of what is under the pointer, at the pointer, over everything. One menu serves the whole page; it is built from
 * the choices each time it opens and closes on a choice, a press outside, Escape, a scroll, and the window losing focus.
 * Closing it gives the focus back to what it opened for. `openMenuAt` opens the same menu under a button with words.
 */
let shown: { panel: HTMLElement; from: HTMLElement; close(): void } | undefined;

export function openContextMenu(options: {
  /** Where the menu opens: the pointer, or the start of the row for the keyboard. */
  at: { x: number; y: number };
  /** What the menu is for, which takes the focus back. */
  from: HTMLElement;
  label: string;
  choices: MenuChoice[];
  fail: (error: unknown) => void;
  refreshIcons?: () => void;
  /** `from` is a button that opens and closes the menu: a press on it is no press outside. */
  toggle?: boolean;
}): void {
  const again = options.toggle && shown?.from === options.from;
  shown?.close();
  if (again || options.choices.length === 0) return;
  const focused = document.activeElement;
  const back = focused instanceof HTMLElement && options.from.contains(focused) ? focused : options.from;
  const rows: { reset(): void }[] = [];
  const panel = h("div", { class: "menu more-menu-panel context-menu popover", role: "menu", "aria-label": options.label });
  const outside = (event: Event) => {
    if (event.target instanceof Element && event.target.closest(".confirm-card")) return;
    if (options.toggle && options.from.contains(event.target as Node)) return;
    if (!panel.contains(event.target as Node)) close();
  };
  const keys = (event: KeyboardEvent) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close();
    } else {
      menuArrows(event, panel);
    }
  };
  function close(): void {
    if (shown?.panel !== panel) return;
    shown = undefined;
    rows.forEach(row => row.reset());
    document.removeEventListener("pointerdown", outside, true);
    window.removeEventListener("scroll", outside, true);
    window.removeEventListener("blur", close);
    const inside = panel.contains(document.activeElement);
    panel.removeAttribute("data-open");
    panel.inert = true;
    if (inside) back.focus({ preventScroll: true });
    window.setTimeout(() => panel.remove(), 200);
  }
  panel.replaceChildren(...menuRows(options.choices, { close, fail: options.fail, refreshIcons: options.refreshIcons, rows }));
  panel.addEventListener("keydown", keys);
  // Inside the window that opened it, as `confirmCard`: outside, a press on a choice is a press outside that window and closes it.
  (options.from.closest(".log-overlay, .workspace") ?? document.body).append(panel);
  shown = { panel, from: options.from, close };
  drawIcons();
  options.refreshIcons?.();
  // At the pointer, moved in so it stays whole in the window. A closed popover has no height, so it is measured open.
  panel.setAttribute("data-open", "");
  const width = panel.offsetWidth;
  const height = panel.offsetHeight;
  panel.removeAttribute("data-open");
  void panel.offsetHeight;
  panel.style.setProperty("left", `${Math.max(8, Math.min(options.at.x, window.innerWidth - width - 8))}px`);
  panel.style.setProperty("top", `${Math.max(8, Math.min(options.at.y, window.innerHeight - height - 8))}px`);
  requestAnimationFrame(() => {
    if (shown?.panel !== panel) return;
    panel.setAttribute("data-open", "");
    panel.querySelector<HTMLElement>(".menu-item")?.focus({ preventScroll: true });
  });
  document.addEventListener("pointerdown", outside, true);
  window.addEventListener("scroll", outside, true);
  window.addEventListener("blur", close);
}

/** Opens that menu under `button`, which closes it again: for a button whose words say the current choice, such as an order. */
export function openMenuAt(button: HTMLElement, options: { label: string; choices: MenuChoice[]; fail: (error: unknown) => void; refreshIcons?: () => void }): void {
  const at = button.getBoundingClientRect();
  openContextMenu({ ...options, at: { x: at.left, y: at.bottom + 6 }, from: button, toggle: true });
}

/**
 * Gives `node` the menu of a secondary click: a right click opens it at the pointer, and the menu key or Shift+F10 at
 * the node while it has the focus. `choices` is read when it opens.
 */
export function withContextMenu(node: HTMLElement, options: { label: () => string; choices: () => MenuChoice[]; fail: (error: unknown) => void; refreshIcons?: () => void }): void {
  const open = (at: { x: number; y: number }) =>
    openContextMenu({ at, from: node, label: options.label(), choices: options.choices(), fail: options.fail, refreshIcons: options.refreshIcons });
  node.addEventListener("contextmenu", event => {
    event.preventDefault();
    event.stopPropagation();
    open({ x: event.clientX, y: event.clientY });
  });
  node.addEventListener("keydown", event => {
    if (event.key !== "ContextMenu" && !(event.key === "F10" && event.shiftKey)) return;
    event.preventDefault();
    const box = node.getBoundingClientRect();
    open({ x: box.left + 24, y: box.bottom });
  });
}
