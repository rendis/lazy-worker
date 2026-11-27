/** The pieces that the cards of AI share: elements, icons, brand marks, and the motion of a card grid. */

// Brand marks from Simple Icons 16.38.1 (CC0). The marks belong to their owners.
const brandFiles = import.meta.glob<string>("./assets/brands/*.svg", { eager: true, import: "default", query: "?url" });
export const brandMarks: Record<string, string> = Object.fromEntries(Object.entries(brandFiles)
  .map(([path, url]) => [path.slice(path.lastIndexOf("/") + 1, -".svg".length), url]));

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

/** A brand mark when the name is one, and a line icon otherwise. */
export function anyIcon(name: string): HTMLElement {
  const mark = brandMarks[name];
  if (!mark) return icon(name);
  const node = h("span", { class: "brand-icon", "aria-hidden": "true" });
  node.style.setProperty("--brand", `url("${mark}")`);
  return node;
}

/** A sign-in of a brand: its mark with a small person badge at the bottom right. */
export function loginMark(brand: string): HTMLElement {
  return h("span", { class: "login-mark", "aria-hidden": "true" }, anyIcon(brand), h("span", { class: "login-badge" }, icon("user-round")));
}

export const rowMotion = { duration: 240, easing: "cubic-bezier(.22, .7, .36, 1)" };
export const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");

/** Opens a new card from nothing. */
export function enter(root: HTMLElement): void {
  if (reducedMotion.matches || !root.animate) return;
  root.animate([{ opacity: 0, transform: "scale(.96)" }, { opacity: 1, transform: "none" }], rowMotion);
}

/** A hidden window can pause animations, so a timer also ends the change. */
export function settle(animation: Animation, done: () => void): void {
  void animation.finished.catch(() => {}).then(done);
  window.setTimeout(() => {
    animation.cancel();
    done();
  }, rowMotion.duration + 80);
}

/** Where each card of a grid stands now, so `glide` can move it from there. */
export function places(container: HTMLElement): Map<Element, DOMRect> {
  return new Map([...container.children].map(child => [child, child.getBoundingClientRect()]));
}

/** Moves the cards that changed place from where they stood, so the grid slides instead of jumping. */
export function glide(before: Map<Element, DOMRect>): void {
  if (reducedMotion.matches) return;
  for (const [child, from] of before) {
    if (!child.isConnected || child.hasAttribute("data-leaving") || !(child instanceof HTMLElement)) continue;
    const to = child.getBoundingClientRect();
    const x = from.left - to.left;
    const y = from.top - to.top;
    if (x || y) child.animate([{ transform: `translate(${x}px, ${y}px)` }, { transform: "none" }], rowMotion);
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
  settle(root.animate([{ opacity: 1, transform: "none" }, { opacity: 0, transform: "scale(.96)" }],
    { ...rowMotion, fill: "forwards" }), () => {
    const container = root.parentElement;
    if (!container) return;
    const before = places(container);
    before.delete(root);
    root.remove();
    glide(before);
  });
}
