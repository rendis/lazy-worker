import { h, icon, setAttribute, tipped } from "./dom";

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
  glyph: string; label: string; question: string; yes: string; no: string; danger?: boolean;
  /** Asks only when it returns true. Otherwise the action runs at once. */
  needsAsk?: () => boolean;
  run: () => void | Promise<void>;
  fail: (error: unknown) => void;
}) {
  const face = h("button", { type: "button", class: "menu-item" }, icon(options.glyph), h("span", {}, options.label));
  const question = h("span", { class: "menu-question", role: "alert" }, options.question);
  const yes = h("button", { type: "button", class: "icon-button menu-yes", "aria-label": options.yes }, icon("check"));
  const no = h("button", { type: "button", class: "icon-button menu-no", "aria-label": options.no }, icon("x"));
  const ask = h("div", { class: "menu-ask", inert: true }, question, h("span", { class: "menu-ask-buttons" }, tipped(yes, options.yes), tipped(no, options.no)));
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
