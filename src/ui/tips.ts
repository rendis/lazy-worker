/**
 * A tip (`data-tip`, drawn by `::after` in `layout.css`) is for hover and keyboard focus. A press or an Enter or Space on its
 * control hides it, and it stays hidden until the pointer leaves or the focus moves on, so a tip never covers the menu or
 * panel that the click opened. `style.css` also hides a tip while its control (or one inside it) is `aria-expanded="true"`.
 */
const OFF = "data-tip-off";
const FIT = "data-tip-fit";
/** What carries a tip: any `data-tip`, and the switch whose Quick start hint is drawn the same way. */
const CARRIER = "[data-tip], .switch[data-quick-start-hint]";
/** The room a tip keeps from the edge of the window or of the pane that clips it, and from its own control. */
const EDGE = 6;
const GAP = 8;

type Box = { left: number; top: number; right: number; bottom: number };

const tipOf = (target: EventTarget | null): Element | null => (target instanceof Element ? target.closest("[data-tip]") : null);

/**
 * The box a tip would take, read from its pseudo-element (a hidden tip still has a box). Its `left` and `top` count from the
 * padding box of the carrier, and a `transform` (a centered tip) is added on top.
 */
function tipBox(carrier: Element): Box | undefined {
  const style = getComputedStyle(carrier, "::after");
  if (style.position !== "absolute") return undefined;
  let width = parseFloat(style.width);
  let height = parseFloat(style.height);
  const left = parseFloat(style.left);
  const top = parseFloat(style.top);
  if ([width, height, left, top].some(Number.isNaN)) return undefined;
  if (style.boxSizing !== "border-box") {
    width += parseFloat(style.paddingLeft) + parseFloat(style.paddingRight) + parseFloat(style.borderLeftWidth) + parseFloat(style.borderRightWidth);
    height += parseFloat(style.paddingTop) + parseFloat(style.paddingBottom) + parseFloat(style.borderTopWidth) + parseFloat(style.borderBottomWidth);
  }
  const move = style.transform === "none" ? new DOMMatrix() : new DOMMatrix(style.transform);
  const origin = carrier.getBoundingClientRect();
  const x = origin.left + carrier.clientLeft + left + move.m41;
  const y = origin.top + carrier.clientTop + top + move.m42;
  return { left: x, top: y, right: x + width, bottom: y + height };
}

/** The room a tip may use: the window, narrowed by every ancestor that clips (a scroll pane, a closing disclosure). */
function roomOf(carrier: Element): Box {
  const room = { left: EDGE, top: EDGE, right: window.innerWidth - EDGE, bottom: window.innerHeight - EDGE };
  for (let node = carrier.parentElement; node && node !== document.documentElement; node = node.parentElement) {
    const style = getComputedStyle(node);
    const clipsX = style.overflowX !== "visible";
    const clipsY = style.overflowY !== "visible";
    if (!clipsX && !clipsY) continue;
    const rect = node.getBoundingClientRect();
    if (clipsX) {
      room.left = Math.max(room.left, rect.left + node.clientLeft + EDGE);
      room.right = Math.min(room.right, rect.left + node.clientLeft + node.clientWidth - EDGE);
    }
    if (clipsY) {
      room.top = Math.max(room.top, rect.top + node.clientTop + EDGE);
      room.bottom = Math.min(room.bottom, rect.top + node.clientTop + node.clientHeight - EDGE);
    }
  }
  return room;
}

/**
 * Keeps one tip whole. A tip is drawn inside its carrier, so a scroll pane or the window edge would cut it. This measures the
 * tip as the styles lay it out, then sets `--tip-dx` / `--tip-dy` (`translate` in `layout.css`) to slide it back inside the
 * room, flips it to the other side of its control when the side it chose has no room, and narrows it (`--tip-max`) when it is
 * wider than the room. Styles keep choosing the side and the alignment; this only corrects what would be cut.
 */
export function fitTip(carrier: HTMLElement): void {
  carrier.style.removeProperty("--tip-dx");
  carrier.style.removeProperty("--tip-dy");
  carrier.style.removeProperty("--tip-max");
  carrier.removeAttribute(FIT);
  let box = tipBox(carrier);
  if (!box) return;
  const room = roomOf(carrier);
  const available = room.right - room.left;
  if (box.right - box.left > available) {
    carrier.style.setProperty("--tip-max", `${Math.floor(available)}px`);
    carrier.setAttribute(FIT, "");
    box = tipBox(carrier) ?? box;
  }
  const height = box.bottom - box.top;
  let dx = 0;
  if (box.left < room.left) dx = room.left - box.left;
  else if (box.right > room.right) dx = room.right - box.right;
  let dy = 0;
  const control = carrier.getBoundingClientRect();
  if (box.bottom > room.bottom) {
    const above = control.top - GAP - height;
    // A tip under its control goes above it when there is room; one beside it slides up.
    dy = box.top >= control.bottom - 1 && above >= room.top ? above - box.top : Math.max(room.top - box.top, room.bottom - box.bottom);
  } else if (box.top < room.top) {
    const below = control.bottom + GAP;
    dy = box.bottom <= control.top + 1 && below + height <= room.bottom ? below - box.top : room.top - box.top;
  }
  if (dx) carrier.style.setProperty("--tip-dx", `${Math.round(dx)}px`);
  if (dy) carrier.style.setProperty("--tip-dy", `${Math.round(dy)}px`);
}

/** A tip is placed when the pointer or the focus arrives, before its delay ends. */
function place(event: FocusEvent | PointerEvent): void {
  if (event instanceof PointerEvent && event.pointerType === "touch") return;
  const carrier = event.target instanceof Element ? event.target.closest<HTMLElement>(CARRIER) : null;
  if (carrier) fitTip(carrier);
}

function hide(event: Event): void {
  tipOf(event.target)?.setAttribute(OFF, "");
}

function show(event: FocusEvent | PointerEvent): void {
  const tip = tipOf(event.target);
  if (tip?.hasAttribute(OFF) && !tip.contains(event.relatedTarget as Node | null)) tip.removeAttribute(OFF);
}

document.addEventListener("pointerover", place, true);
document.addEventListener("focusin", place, true);
document.addEventListener("pointerdown", hide, true);
document.addEventListener("keydown", event => {
  if (event.key === "Enter" || event.key === " ") hide(event);
}, true);
// The tip comes back when the pointer leaves the element, or the focus leaves it.
document.addEventListener("pointerout", show, true);
document.addEventListener("focusout", show, true);
