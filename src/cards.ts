/** The pieces that cards share: the card itself, brand marks, and the motion of a card grid. */
import { h, icon, type Child } from "./dom";
import { moveTiming, reducedMotion } from "./motion";

// Brand marks from Simple Icons 16.38.1 (CC0). The marks belong to their owners.
const brandFiles = import.meta.glob<string>("./assets/brands/*.svg", { eager: true, import: "default", query: "?url" });
export const brandMarks: Record<string, string> = Object.fromEntries(Object.entries(brandFiles)
  .map(([path, url]) => [path.slice(path.lastIndexOf("/") + 1, -".svg".length), url]));

/**
 * A card of a `.tool-catalog` grid, with the fixed width of `--card-width`: a link over the whole card, the icon and
 * name, the parts of its middle line, its Quick start switch, and what ends it, such as power. Every card of Tools, of
 * the servers of AI, and of its clients is one. `id` names its name `<id>-name` and the label of its switch
 * `<id>-quick`. The parts go in this order, and each one finds its place in the card through its own grid area.
 */
export function card(parts: {
  id: string;
  /** More classes, such as `proxy-card`. */
  className?: string;
  /** The attributes of the link that opens the card. Its name labels it. */
  link: Record<string, string | boolean | undefined>;
  icon: HTMLElement;
  name: string;
  /** What follows the name, such as its category. */
  afterName?: Child;
  middle: Child[];
  /** The Quick start switch. `hint` says when the tool starts. `label` is the text "Quick start" in the current language. */
  quick: { input: HTMLInputElement; hint: string; label: string };
  end: Child[];
  /** A `sessionTimer`, between Quick start and power, for how long it has been on. */
  timer?: HTMLElement;
}): { root: HTMLElement; link: HTMLButtonElement; name: HTMLElement; quick: HTMLLabelElement } {
  const nameId = `${parts.id}-name`;
  const quickId = `${parts.id}-quick`;
  const link = h("button", { type: "button", class: "tool-row-link", ...parts.link, "aria-labelledby": nameId });
  const name = h("strong", { id: nameId }, parts.name);
  parts.quick.input.removeAttribute("aria-label");
  parts.quick.input.setAttribute("aria-labelledby", `${quickId} ${nameId}`);
  const quick = h("label", { class: "switch catalog-switch", "data-quick-start-hint": parts.quick.hint },
    parts.quick.input, h("span", { "aria-hidden": "true" }));
  const root = h("div", { class: `tool-row ${parts.className ?? ""}`.trim() },
    link,
    h("span", { class: "tool-name" }, parts.icon, name, parts.afterName),
    ...parts.middle,
    quick,
    h("span", { class: "visually-hidden", id: quickId, "data-text": "quickStart" }, parts.quick.label),
    parts.timer,
    ...parts.end);
  return { root, link, name, quick };
}

/** A brand mark when the name is one, and a line icon otherwise. */
export function anyIcon(name: string): HTMLElement {
  const mark = brandMarks[name];
  if (!mark) return icon(name);
  const node = h("span", { class: "brand-icon", "aria-hidden": "true" });
  node.style.setProperty("--brand", `url("${mark}")`);
  return node;
}

// The motion of a card grid: the one engine for every grid of cards, Tools included. A card that comes opens from
// nothing, a card that goes closes, and the cards that change place slide from where they stood, across rows,
// columns, and group headings. A change that comes while one runs starts from where each card is on screen.

/** The running motion of each card, so a new change replaces it instead of stacking on it. */
const moving = new WeakMap<Element, Animation>();

function run(node: HTMLElement, keyframes: Keyframe[], timing: KeyframeAnimationOptions): Animation {
  moving.get(node)?.cancel();
  const animation = node.animate(keyframes, timing);
  moving.set(node, animation);
  return animation;
}

const shown: Keyframe = { opacity: 1, transform: "none" };
const gone: Keyframe = { opacity: 0, transform: "scale(.96)" };

/** Opens a new card from nothing. `delay` lets the cards that move go first. */
export function enter(root: HTMLElement, delay = 0): void {
  if (reducedMotion.matches || !root.animate) return;
  run(root, [gone, shown], { ...moveTiming, delay, fill: "backwards" });
}

/** A hidden window can pause animations, so a timer also ends the change. */
function settle(animation: Animation, done: () => void): void {
  void animation.finished.catch(() => {}).then(done);
  window.setTimeout(() => {
    animation.cancel();
    done();
  }, moveTiming.duration + 80);
}

/** Where each shown card of a grid stands now, so `glide` can move it from there. */
export function places(container: HTMLElement): Map<Element, DOMRect> {
  return new Map([...container.children].filter(child => child.getClientRects().length > 0)
    .map(child => [child, child.getBoundingClientRect()]));
}

/** Moves the cards that changed place from where they stood, so the grid slides instead of jumping. */
export function glide(before: Map<Element, DOMRect>): void {
  if (reducedMotion.matches) return;
  for (const [child, from] of before) {
    if (!child.isConnected || child.hasAttribute("data-leaving") || !(child instanceof HTMLElement)) continue;
    moving.get(child)?.cancel();
    if (child.getClientRects().length === 0) continue;
    const to = child.getBoundingClientRect();
    const x = from.left - to.left;
    const y = from.top - to.top;
    if (x || y) run(child, [{ transform: `translate(${x}px, ${y}px)` }, { transform: "none" }], moveTiming);
  }
}

/** Closes a removed card before it leaves. The cards after it then slide into its place. */
export function leave(root: HTMLElement): void {
  if (reducedMotion.matches || !root.animate) {
    root.remove();
    return;
  }
  root.toggleAttribute("data-leaving", true);
  root.inert = true;
  settle(run(root, [shown, gone], { ...moveTiming, fill: "forwards" }), () => {
    const container = root.parentElement;
    if (!container) return;
    const before = places(container);
    before.delete(root);
    root.remove();
    glide(before);
  });
}

/**
 * Closes a card that leaves its place at once, such as one that a filter hides or a heading that goes: a copy of it
 * closes where it stood (`from`), out of the flow, so the cards that slide into its place never wait for it.
 */
export function leaveInPlace(node: HTMLElement, from: DOMRect, container: HTMLElement): void {
  if (reducedMotion.matches || !node.animate) return;
  const origin = container.getBoundingClientRect();
  const ghost = node.cloneNode(true) as HTMLElement;
  for (const named of [ghost, ...ghost.querySelectorAll<HTMLElement>("[id]")]) named.removeAttribute("id");
  ghost.removeAttribute("hidden");
  ghost.setAttribute("aria-hidden", "true");
  ghost.inert = true;
  ghost.classList.add("card-ghost");
  ghost.toggleAttribute("data-leaving", true);
  Object.assign(ghost.style, {
    left: `${from.left - origin.left}px`, top: `${from.top - origin.top}px`, width: `${from.width}px`, height: `${from.height}px`,
  });
  container.append(ghost);
  settle(ghost.animate([shown, gone], { ...moveTiming, fill: "forwards" }), () => ghost.remove());
}
