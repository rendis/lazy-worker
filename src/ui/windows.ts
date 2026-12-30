/**
 * A window over the view: a `.log-overlay` shell with its `.log-window` inside. Every window of the app opens and closes
 * here, so each one keeps the same rules: the close button, a press outside the window, and Escape close it, focus goes
 * back to what opened it, and Escape closes only the window on top.
 */
export type AppWindow = {
  isOpen(): boolean;
  /** Opens the window and moves the focus into it. Closing it later gives the focus back to `from`. */
  open(from?: HTMLElement, focus?: HTMLElement): void;
  close(restoreFocus?: boolean): void;
};

type Options = {
  /** Runs after the window closes, to stop what it watched and drop what was typed in it. */
  onClose?: () => void;
  /** Runs before the window closes on Escape. It returns true when it closed something inside the window instead. */
  escape?: () => boolean;
  /**
   * What the close button, a press outside, Escape, and a change of view do. By default it closes the window. A module
   * whose window is part of its own state passes the function that changes that state, which then calls `close`.
   */
  dismiss?: () => void;
  /** What a change of view does, when it differs from `dismiss`: a window whose `dismiss` keeps it open must still go. */
  leave?: () => void;
};

type Entry = { shell: HTMLElement; escape?: () => boolean; dismiss: () => void; leave: () => void; trigger: () => HTMLElement | undefined };

/** The open windows, the last one on top. */
const stack: Entry[] = [];

/** The attributes that name an element and stay while it renders again: its data keys, what it controls, its name. */
function namingAttributes(node: Element): Attr[] {
  return [...node.attributes].filter(attribute => (attribute.name.startsWith("data-") && attribute.name !== "data-tip")
    || attribute.name === "aria-controls" || attribute.name === "aria-label");
}

/** Its id; else its tag with all its naming attributes, then with each one alone, from the most to the least exact. */
function selectors(node: Element): string[] {
  if (node.id) return [`#${CSS.escape(node.id)}`];
  const tag = node.tagName.toLowerCase();
  const parts = namingAttributes(node).map(attribute => `[${attribute.name}="${CSS.escape(attribute.value)}"]`);
  return parts.length === 0 ? [] : [`${tag}${parts.join("")}`, ...parts.map(part => `${tag}${part}`)];
}

/**
 * How to find the element that opened a window again when a render has replaced it, or changed its words while the
 * window was open: itself, else the same kind of control in its nearest ancestor that can be found again.
 */
function locator(node: HTMLElement): () => HTMLElement | null {
  const own = selectors(node);
  const kind = [...node.classList].map(name => `.${CSS.escape(name)}`).join("") || node.tagName.toLowerCase();
  let scope: string[] = [];
  for (let parent = node.parentElement; parent && scope.length === 0; parent = parent.parentElement) scope = selectors(parent);
  const first = (list: string[], within: ParentNode = document): HTMLElement | null => {
    for (const selector of list) {
      // Only a shown one: a measuring copy of a row (`.row-probe`) carries the same attributes but is never on screen.
      const found = [...within.querySelectorAll<HTMLElement>(selector)].find(element => !element.closest("[inert]") && element.getClientRects().length > 0);
      if (found) return found;
    }
    return null;
  };
  return () => first(own) ?? (() => { const box = first(scope); return box ? first([kind], box) : null; })();
}

const FOCUSABLE = "button:not(:disabled), a[href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex=\"-1\"])";

/**
 * The element itself when it can take the focus; else, when it is off (a running action disables its own button), the
 * nearest control around it that can, looking a few levels up, so the focus stays in its row.
 */
function nearestFocusable(node: HTMLElement | null): HTMLElement | null {
  if (!node) return null;
  if (node.matches(FOCUSABLE) && !node.closest("[inert]")) return node;
  let around = node.parentElement;
  for (let level = 0; around && level < 4; level++, around = around.parentElement) {
    const found = [...around.querySelectorAll<HTMLElement>(FOCUSABLE)].find(element => !element.closest("[inert]"));
    if (found) return found;
  }
  return null;
}

/**
 * Puts a window over the ones that are open. Every window has the same layer, so the page draws the last one of the
 * document on top, whichever opened last. It moves while it is still closed, and its opening then moves as always.
 */
function raise(shell: HTMLElement): void {
  const over = stack.map(open => open.shell).filter(open => open.parentElement === shell.parentElement
    && (shell.compareDocumentPosition(open) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0);
  if (over.length === 0) return;
  over.reduce((last, open) => last.compareDocumentPosition(open) & Node.DOCUMENT_POSITION_FOLLOWING ? open : last).after(shell);
  void shell.offsetWidth;
}

export function mountWindow(shell: HTMLElement, closeButton: HTMLElement | undefined, options: Options = {}): AppWindow {
  let trigger: HTMLElement | undefined;
  let findTrigger: (() => HTMLElement | null) | undefined;
  const dismiss = () => (options.dismiss ?? (() => api.close()))();
  const entry: Entry = { shell, escape: options.escape, dismiss, leave: () => (options.leave ?? dismiss)(), trigger: () => trigger };
  const api: AppWindow = {
    isOpen: () => shell.hasAttribute("data-open"),
    open(from?: HTMLElement, focus?: HTMLElement): void {
      trigger = from;
      findTrigger = from ? locator(from) : undefined;
      if (!api.isOpen()) raise(shell);
      shell.setAttribute("data-open", "");
      shell.inert = false;
      const at = stack.indexOf(entry);
      if (at >= 0) stack.splice(at, 1);
      stack.push(entry);
      focus?.focus({ preventScroll: true });
    },
    close(restoreFocus = true): void {
      if (!api.isOpen()) return;
      shell.removeAttribute("data-open");
      shell.inert = true;
      const at = stack.indexOf(entry);
      if (at >= 0) stack.splice(at, 1);
      options.onClose?.();
      if (!restoreFocus) return;
      // A render may have replaced the element that opened the window: its new copy takes the focus.
      // The element that opened it, while it is still shown; else its copy from the render that replaced it.
      const shown = (node: HTMLElement | undefined): boolean => Boolean(node?.isConnected && node.getClientRects().length > 0);
      const back = shown(trigger) ? trigger! : findTrigger?.() ?? null;
      nearestFocusable(back)?.focus({ preventScroll: true });
    },
  };
  closeButton?.addEventListener("click", () => entry.dismiss());
  shell.addEventListener("pointerdown", event => {
    if (event.target === shell) entry.dismiss();
  });
  return api;
}

/** Whether a window is open now. */
export const anyWindowOpen = (): boolean => stack.length > 0;

/** Closes every open window, the top one first, through the same path as its close button, so its cleanup runs. */
export function closeWindows(): void {
  for (const entry of [...stack].reverse()) entry.leave();
}

// A press on a control outside every window, such as one of the title bar that the dim does not cover, closes the window
// on top first, so a window never stays over what that control opens. The control that opened it decides for itself.
document.addEventListener("pointerdown", event => {
  const top = stack[stack.length - 1];
  const target = event.target instanceof Element ? event.target : null;
  if (!top || !target || target.closest(".log-overlay") || !target.closest(FOCUSABLE)) return;
  if (top.trigger()?.contains(target)) return;
  top.dismiss();
}, true);

// Escape closes the window on top only. A control inside a window that uses Escape itself, such as an open list or a
// field being renamed, stops the event first. This listener is added before any module mounts, so when it closes a
// window no other document listener sees the same key.
document.addEventListener("keydown", event => {
  if (event.key !== "Escape" || event.isComposing) return;
  const top = stack[stack.length - 1];
  if (!top) return;
  event.preventDefault();
  event.stopImmediatePropagation();
  if (!top.escape?.()) top.dismiss();
});
