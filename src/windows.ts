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
};

type Entry = { shell: HTMLElement; escape?: () => boolean; dismiss: () => void };

/** The open windows, the last one on top. */
const stack: Entry[] = [];

export function mountWindow(shell: HTMLElement, closeButton: HTMLElement | undefined, options: Options = {}): AppWindow {
  let trigger: HTMLElement | undefined;
  const entry: Entry = { shell, escape: options.escape, dismiss: () => (options.dismiss ?? (() => api.close()))() };
  const api: AppWindow = {
    isOpen: () => shell.hasAttribute("data-open"),
    open(from?: HTMLElement, focus?: HTMLElement): void {
      trigger = from;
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
      if (restoreFocus && trigger?.isConnected) trigger.focus({ preventScroll: true });
    },
  };
  closeButton?.addEventListener("click", () => entry.dismiss());
  shell.addEventListener("pointerdown", event => {
    if (event.target === shell) entry.dismiss();
  });
  return api;
}

/** Closes every open window, the top one first, through the same path as its close button, so its cleanup runs. */
export function closeWindows(): void {
  for (const entry of [...stack].reverse()) entry.dismiss();
}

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
