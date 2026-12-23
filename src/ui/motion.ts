// The motion of the whole interface: one easing, one set of durations, and one reduced-motion query. The same values
// are the `--motion-*` properties in style.css, which also holds the CSS-only `--motion-fast` and `--motion-glide`.
// Every animation in TypeScript takes its timing from here.
// The helpers below fade a text that changes and content that swaps with other content. They apply at once when the
// user prefers reduced motion or the node is not on screen.

export const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
export const easing = "cubic-bezier(.22, .7, .36, 1)";
/** Milliseconds. `fadeOut` and `fadeIn` swap content, and `move` slides or opens it. */
export const durations = { fadeOut: 100, fadeIn: 180, move: 220 } as const;
export const outTiming = { duration: durations.fadeOut, easing: "ease-in" };
export const inTiming = { duration: durations.fadeIn, easing };
export const moveTiming = { duration: durations.move, easing };

/** Milliseconds of a change of the whole page, such as its language: slow enough to read as one calm dissolve. */
export const swapDuration = 280;

/**
 * Applies a change that rewrites the whole page, such as a new language, as one crossfade: the old words dissolve
 * into the new ones while the lines that wrap differently settle, so nothing jumps. WebKit with view transitions
 * (macOS 15 and later) blends a snapshot of the page before with the page after. An older WebKit fades the page out
 * and back in. Reduced motion applies it at once.
 */
export function swapPage(apply: () => void): void {
  const doc = document as Document & { startViewTransition?: (update: () => void) => unknown };
  if (reducedMotion.matches) { apply(); return; }
  if (doc.startViewTransition) { doc.startViewTransition(apply); return; }
  const page = document.body;
  const half = { duration: swapDuration / 2, easing };
  const out = page.animate([{ opacity: 1 }, { opacity: 0 }], { ...half, easing: "ease-in", fill: "forwards" });
  let done = false;
  const finish = (): void => {
    if (done) return;
    done = true;
    apply();
    page.animate([{ opacity: 0 }, { opacity: 1 }], half);
    out.cancel();
  };
  void out.finished.then(finish, finish);
  // A hidden window can pause animations; the change must still happen.
  window.setTimeout(finish, swapDuration);
}

/** A node that is not shown cannot animate: it is out of the document, or inside something that is hidden. */
export function still(node: HTMLElement): boolean {
  return reducedMotion.matches || !node.animate || !node.isConnected || node.closest("[hidden]") !== null;
}

/** Fades `node` out and then calls `done`. A timer also ends it, because a hidden window can pause animations. */
function fadeOut(node: HTMLElement, done: () => void): void {
  const animation = node.animate([{ opacity: 1 }, { opacity: 0 }], { ...outTiming, fill: "forwards" });
  let finished = false;
  const end = (): void => {
    if (finished) return;
    finished = true;
    done();
    animation.cancel();
  };
  void animation.finished.then(end, end);
  window.setTimeout(end, outTiming.duration + 60);
}

function fadeIn(node: HTMLElement): void {
  node.animate([{ opacity: 0 }, { opacity: 1 }], inTiming);
}

const replacements = new WeakMap<HTMLElement, () => void>();

/** Replace a visible list in place. Repeated choices during the exit only draw the last one. */
export function fadeThrough(node: HTMLElement, apply: () => void): void {
  if (still(node)) {
    replacements.delete(node);
    apply();
    return;
  }
  const leaving = replacements.has(node);
  replacements.set(node, apply);
  if (leaving) return;
  fadeOut(node, () => {
    const latest = replacements.get(node);
    replacements.delete(node);
    if (!latest) return;
    latest();
    if (!still(node)) fadeIn(node);
  });
}

/** Refresh visible text in place. Counters and timers never pulse or fade through a blank frame. */
export function fadeText(node: HTMLElement, text: string): void {
  const before = node.textContent ?? "";
  if (before === text) return;
  node.textContent = text;
  if (!before || !text || before.replace(/\d+/g, "#") === text.replace(/\d+/g, "#") || still(node)) return;
  node.animate([{ opacity: .88 }, { opacity: 1 }], inTiming);
}

/** A note may also change height. Keep the words visible while the following rows move. */
export function flowText(node: HTMLElement, text: string, apply?: () => void): void {
  if (node.textContent === text) {
    apply?.();
    return;
  }
  const before = still(node) ? undefined : node.getBoundingClientRect().height;
  fadeText(node, text);
  apply?.();
  if (before === undefined) return;
  const after = node.getBoundingClientRect().height;
  if (Math.abs(after - before) > 0.5) {
    node.animate(
      [{ height: `${before}px`, overflow: "hidden" }, { height: `${after}px`, overflow: "hidden" }],
      moveTiming,
    );
  }
}

const hiddenTarget = new WeakMap<HTMLElement, boolean>();
const targetOf = (node: HTMLElement): boolean => hiddenTarget.get(node) ?? node.hidden;

let waiting: HTMLElement | undefined;

/** Gives the keyboard to a node that may still wait for `swap` to show it: a hidden node cannot take it. */
export function focusShown(node: HTMLElement): void {
  node.focus();
  waiting = document.activeElement === node ? undefined : node;
}

/** Hides the nodes in `hide` and then shows the nodes in `show`, each with a fade. A node that is already so stays as it is. */
export function swap(show: readonly HTMLElement[], hide: readonly HTMLElement[], onShow?: () => void): void {
  const leaving = hide.filter(node => !targetOf(node));
  const entering = show.filter(node => targetOf(node));
  for (const node of leaving) hiddenTarget.set(node, true);
  for (const node of entering) hiddenTarget.set(node, false);
  const enter = (): void => {
    for (const node of entering) {
      if (hiddenTarget.get(node) !== false) continue;
      const wasHidden = node.hidden;
      node.hidden = false;
      if (wasHidden && !still(node)) fadeIn(node);
    }
    if (waiting && entering.some(node => node.contains(waiting!))) focusShown(waiting);
    if (onShow && show.every(node => !node.hidden && !targetOf(node))) onShow();
  };
  const leavingNow = leaving.filter(node => !still(node));
  for (const node of leaving) if (still(node)) node.hidden = true;
  if (leavingNow.length === 0) {
    enter();
    return;
  }
  let remaining = leavingNow.length;
  for (const node of leavingNow) {
    fadeOut(node, () => {
      if (hiddenTarget.get(node) === true) node.hidden = true;
      remaining -= 1;
      if (remaining === 0) enter();
    });
  }
}

/** Shows the nodes in `visible` and hides the others of `all`, each with a fade. */
export function only(all: readonly HTMLElement[], visible: readonly HTMLElement[]): void {
  swap(visible, all.filter(node => !visible.includes(node)));
}

/** Shows or hides one node with a fade. */
export function setHidden(node: HTMLElement, hide: boolean): void {
  if (hide) swap([], [node]);
  else swap([node], []);
}

/** A node that enters after the first drawing of its list: it fades in and slides a little. */
export function enterNode(node: HTMLElement): void {
  if (still(node)) return;
  node.animate([{ opacity: 0, transform: "translateY(-4px)" }, { opacity: 1, transform: "none" }], inTiming);
}

/**
 * The one way to show or hide a node at once, for a place that has already faded the content itself (a view change
 * fades the old view out and runs the entrance of the new one) or that reads the state of the layout right after.
 * Anything the person can see appear or go uses `setHidden`, `swap` or `only` instead.
 */
export function hideNow(node: HTMLElement, hide: boolean): void {
  // The target of `swap` follows, so a later `setHidden` compares with the real state.
  hiddenTarget.set(node, hide);
  node.hidden = hide;
}

/**
 * Leads the eye to what a link opened: scrolls it into view inside its pane, then lights it with a tint that fades
 * (`[data-spotlight]` in style.css). Reduced motion only scrolls, at once, and keeps a still tint for the same time.
 */
export function spotlight(...targets: HTMLElement[]): void {
  const shown = targets.filter(target => target.isConnected && target.getClientRects().length > 0);
  if (!shown.length) return;
  shown[0].scrollIntoView({ block: "nearest", behavior: reducedMotion.matches ? "auto" : "smooth" });
  for (const target of shown) {
    target.removeAttribute("data-spotlight");
    void target.offsetWidth;
    target.setAttribute("data-spotlight", "");
    window.setTimeout(() => target.removeAttribute("data-spotlight"), 2400);
  }
}
