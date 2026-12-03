/**
 * A tip (`data-tip`, drawn by `::after` in `style.css`) is for hover and keyboard focus. A press or an Enter or Space on its
 * control hides it, and it stays hidden until the pointer leaves or the focus moves on, so a tip never covers the menu or
 * panel that the click opened. `style.css` also hides a tip while its control (or one inside it) is `aria-expanded="true"`.
 */
const OFF = "data-tip-off";

const tipOf = (target: EventTarget | null): Element | null => (target instanceof Element ? target.closest("[data-tip]") : null);

function hide(event: Event): void {
  tipOf(event.target)?.setAttribute(OFF, "");
}

function show(event: FocusEvent | PointerEvent): void {
  const tip = tipOf(event.target);
  if (tip?.hasAttribute(OFF) && !tip.contains(event.relatedTarget as Node | null)) tip.removeAttribute(OFF);
}

document.addEventListener("pointerdown", hide, true);
document.addEventListener("keydown", event => {
  if (event.key === "Enter" || event.key === " ") hide(event);
}, true);
// The tip comes back when the pointer leaves the element, or the focus leaves it.
document.addEventListener("pointerout", show, true);
document.addEventListener("focusout", show, true);
