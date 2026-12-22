import type { BoardObject } from "./types";

/** Paint-only transitions. Document state, undo, and export always use the final geometry. */
const timing: KeyframeAnimationOptions = {
  duration: 205,
  easing: "cubic-bezier(.3,0,.2,1)",
  id: "geometry-change",
};

export function animateStyle(
  before: Element | undefined | null,
  after: Element | undefined | null,
  old: BoardObject,
  item: BoardObject,
): void {
  if (!before || !after || window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  if (item.type === "shape" && old.type === "shape") {
    const from = before.firstElementChild;
    const to = after.firstElementChild;
    if (!from || !to) return;
    if (old.shape !== item.shape && from.localName === "rect" && to.localName === "rect") {
      to.animate([{ rx: `${from.getAttribute("rx") ?? "0"}px` }, { rx: `${to.getAttribute("rx") ?? "0"}px` }], timing);
    }
    if (old.filled !== item.filled || old.fill !== item.fill) {
      const style = (node: Element, shape: typeof old) => ({
        fill: shape.filled ? (node.getAttribute("fill") ?? shape.fill) : item.filled ? item.fill : old.fill,
        fillOpacity: shape.filled ? (shape.fillOpacity ?? 1) : 0,
      });
      to.animate([style(from, old), style(to, item)], timing);
    }
    return;
  }
  if (item.type !== "arrow" || old.type !== "arrow") return;
  for (const key of ["headStart", "headEnd"] as const) {
    if (old[key] === item[key]) continue;
    const selector = `[data-tip="${key}"]`;
    const prev = before.querySelector<SVGElement>(selector);
    const next = after.querySelector<SVGElement>(selector);
    const grow = (tip: SVGElement, enter: boolean) => {
      const poly = tip as unknown as { points?: SVGPointList; cx?: SVGAnimatedLength; cy?: SVGAnimatedLength };
      const point = poly.points?.getItem(1);
      const x = point?.x ?? poly.cx?.baseVal.value ?? 0;
      const y = point?.y ?? poly.cy?.baseVal.value ?? 0;
      tip.style.transformOrigin = `${x}px ${y}px`;
      const frames = [
        { transform: "scale(.2)", opacity: 0 },
        { transform: "scale(1)", opacity: 1 },
      ];
      return tip.animate(enter ? frames : frames.reverse(), timing);
    };
    if (prev && after.firstElementChild) {
      prev.removeAttribute("data-tip");
      after.firstElementChild.append(prev);
      const motion = grow(prev, false);
      motion.onfinish = motion.oncancel = () => prev.remove();
    }
    if (next) grow(next, true);
  }
}
