/**
 * Centers the open view in a wide panel without moving it while the panel changes size. During a resize the view
 * keeps its place, and only moves at once when the panel gets too narrow for it. When the resize ends, it glides to
 * the center. A change of view places the new one at once.
 */
const SETTLE_MS = 160;
/** A change of the centering margin larger than this in one step is a jump, not a drag. */
const JUMP = 60;

export function mountGlide(): void {
  const main = document.querySelector<HTMLElement>("main")!;
  const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
  let shift = 0;
  let settle: number | undefined;

  /** The margin that centers the open view now. */
  function centered(): number {
    const view = main.querySelector<HTMLElement>(":scope > [data-module-view]:not([hidden])");
    if (!view) return 0;
    const style = getComputedStyle(main);
    const room = main.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
    const max = parseFloat(getComputedStyle(view).maxWidth);
    return Number.isFinite(max) ? Math.max(0, Math.floor((room - Math.min(max, room)) / 2)) : 0;
  }

  function place(next: number, glide: boolean): void {
    main.toggleAttribute("data-gliding", glide && !reducedMotion.matches);
    shift = next;
    main.style.setProperty("--center-shift", `${next}px`);
  }

  new ResizeObserver(() => {
    // A jump in one step, such as a zoom, places the view at once with the new size. While the size changes
    // step by step, the view stays where it is unless it would run past the right edge.
    const target = centered();
    if (target < shift || Math.abs(target - shift) > JUMP) place(target, false);
    else main.toggleAttribute("data-gliding", false);
    window.clearTimeout(settle);
    settle = window.setTimeout(() => place(centered(), true), SETTLE_MS);
  }).observe(main);

  // A new view takes its place at once: it has its own width.
  for (const view of main.querySelectorAll(":scope > [data-module-view]")) {
    new MutationObserver(() => {
      if (!(view as HTMLElement).hidden) place(centered(), false);
    }).observe(view, { attributes: true, attributeFilter: ["hidden"] });
  }
  place(centered(), false);
}
