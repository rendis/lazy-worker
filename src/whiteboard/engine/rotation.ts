import type { Point2 } from "./types";

/** Signed angles are easier to read than jumps between 0 and 359 while dragging. */
export const signedDegrees = (angle: number): number => (((angle % 360) + 540) % 360) - 180;

export function showDegrees(drag: { badge?: HTMLOutputElement }, degrees: number, [x, y]: Point2): void {
  if (!drag.badge) {
    drag.badge = document.createElement("output");
    drag.badge.className = "wb-angle-badge";
    document.body.append(drag.badge);
  }
  drag.badge.textContent = `${Math.round(signedDegrees(degrees))}°`;
  drag.badge.style.left = `${Math.max(6, Math.min(window.innerWidth - 70, x + 16))}px`;
  drag.badge.style.top = `${Math.max(6, Math.min(window.innerHeight - 38, y - 38))}px`;
}
