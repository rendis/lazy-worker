import { drawIcons, h, icon, setAttribute, setText } from "./dom";
import { confirmInline, iconButton } from "./ui";

/**
 * A popover that opens under its trigger (the `.popover` of the app) and closes on a press outside, on Escape, and on
 * `close`. The panel is made by the caller, inside the element that holds the trigger, which is `position: relative`.
 * Escape closes only this popover.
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
      panel.removeAttribute("data-open");
      panel.inert = true;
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
 * A row of a menu that asks before it acts, in the place where the person pressed it. The question takes the place of the
 * row's words, its text wraps inside the row, and two icon buttons answer it. Nothing else of the menu moves.
 */
export function askRow(options: {
  glyph: string; label: string; question: string; danger?: boolean;
  /** Asks only when it returns true. Otherwise the action runs at once. */
  needsAsk?: () => boolean;
  run: () => void | Promise<void>;
  fail: (error: unknown) => void;
}) {
  const face = h("button", { type: "button", class: "menu-item" }, icon(options.glyph), h("span", {}, options.label));
  // The yes is the row's own verb ("Delete"), so the answer says what it does.
  const confirm = confirmInline({ question: options.question, yes: options.label, tone: options.danger ? "danger" : "primary", class: "menu-ask" });
  const { yes, no, question, root: ask } = confirm;
  ask.inert = true;
  const root = h("div", { class: "menu-row", "data-danger": String(!!options.danger) }, face, ask);
  const set = (asking: boolean, focus = true) => {
    root.toggleAttribute("data-asking", asking);
    ask.inert = !asking;
    face.inert = asking;
    if (!focus) return;
    if (asking) yes.focus({ preventScroll: true });
    else face.focus({ preventScroll: true });
  };
  const run = () => {
    Promise.resolve(options.run()).catch(options.fail);
  };
  face.addEventListener("click", () => (options.needsAsk?.() ?? true) ? set(true) : run());
  no.addEventListener("click", () => set(false));
  yes.addEventListener("click", () => {
    set(false);
    run();
  });
  ask.addEventListener("keydown", event => {
    if (event.key === "Escape") {
      event.stopPropagation();
      set(false);
    }
  });
  return { root, face, reset: () => set(false, false), text: { label: face.querySelector("span")!, question } };
}

/** One choice of a `moreMenu`: its icon and verb, and the question it asks first when it cannot be undone. */
export type MenuChoice = {
  glyph: string;
  label: string;
  run: () => void | Promise<void>;
  /** Asks this in the row before it runs, with `label` as the yes. */
  question?: string;
  danger?: boolean;
  /** A hairline above this choice, to part the choices that read or copy from the ones that remove. */
  rule?: boolean;
  /** Answers a finished run in the row itself (its icon and words change) and closes the menu a moment later, as "Copied" does. */
  done?: { glyph: string; label: string };
};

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
  /** Draws the icons of the choices after the menu is built (they are made when it opens). */
  refreshIcons?: () => void;
}): { root: HTMLElement; button: HTMLButtonElement; close(): void; setLabel(text: string): void; disable(reason: string | undefined): void } {
  const trigger = iconButton({ icon: options.icon ?? "ellipsis", label: options.label, class: options.class });
  const panel = h("div", { class: "menu more-menu-panel" });
  const root = h("span", { class: "more-menu" }, trigger.root, panel);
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
    panel.replaceChildren(...options.choices().flatMap(choice => [...(choice.rule ? [h("hr", { class: "menu-rule" })] : []), choiceRow(choice)]));
    options.refreshIcons?.();
  }
  function choiceRow(choice: MenuChoice): HTMLElement {
    if (choice.question) {
      const row = askRow({
        glyph: choice.glyph, label: choice.label, question: choice.question, danger: choice.danger, fail: options.fail,
        run: async () => {
          popover.close();
          await choice.run();
        },
      });
      rows.push(row);
      return row.root;
    }
    const words = h("span", {}, choice.label);
    const item = h("button", { type: "button", class: "menu-item" }, icon(choice.glyph), words);
    item.addEventListener("click", () => {
      const { done } = choice;
      if (!done) {
        popover.close();
        Promise.resolve(choice.run()).catch(options.fail);
        return;
      }
      Promise.resolve(choice.run()).then(() => {
        setText(words, done.label);
        item.querySelector("svg, i")?.setAttribute("data-lucide", done.glyph);
        options.refreshIcons?.();
        window.setTimeout(popover.close, 700);
      }).catch(options.fail);
    });
    return item;
  }
  /** Below the button, its end on the button's end (it grows to the start), above it when the window has no room under it. */
  function place(): void {
    const at = trigger.button.getBoundingClientRect();
    const height = panel.offsetHeight;
    const above = at.bottom + 6 + height > window.innerHeight - 8 && at.top - 6 - height > 8;
    panel.toggleAttribute("data-above", above);
    panel.style.setProperty("top", `${above ? at.top - 6 - height : at.bottom + 6}px`);
    panel.style.setProperty("right", `${Math.max(8, window.innerWidth - at.right)}px`);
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
