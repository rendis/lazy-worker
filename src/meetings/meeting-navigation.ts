import { durations, setHidden } from "../ui/motion";

/** Effects that need the destination run after its tab or sheet has finished leaving the previous one. */
export function afterReveal(element: HTMLElement, run: () => void): void {
  const ancestorHidden = () => element.closest("[hidden], [inert]") !== null;
  const apply = () => {
    if (element.isConnected && !ancestorHidden()) run();
  };
  if (!ancestorHidden()) {
    requestAnimationFrame(apply);
    return;
  }
  const observer = new MutationObserver(() => {
    if (ancestorHidden()) return;
    observer.disconnect();
    window.clearTimeout(expire);
    requestAnimationFrame(apply);
  });
  const expire = window.setTimeout(() => observer.disconnect(), 2 * (durations.fadeOut + durations.fadeIn));
  for (let parent: HTMLElement | null = element; parent !== null; parent = parent.parentElement) {
    observer.observe(parent, { attributes: true, attributeFilter: ["hidden", "inert"] });
  }
}


/** Let an unlocked document finish fading before its content is cleared and the next sheet opens. */
export function conceal(element: HTMLElement): Promise<void> {
  if (element.hidden) return Promise.resolve();
  return new Promise(resolve => {
    const observer = new MutationObserver(() => { if (element.hidden) finish(); });
    const finish = () => {
      observer.disconnect();
      window.clearTimeout(expire);
      resolve();
    };
    const expire = window.setTimeout(finish, durations.fadeOut + 100);
    observer.observe(element, { attributes: true, attributeFilter: ["hidden"] });
    setHidden(element, true);
    if (element.hidden) finish();
  });
}
