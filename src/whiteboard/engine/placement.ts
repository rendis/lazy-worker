/**
 * Scores a bounded set of client-space positions for floating bars and repeated
 * insertions: keeps bars off the current selection first, minimizes covered
 * content, then prefers nearby space.
 */
import type { Point2 } from "./types";

export type RectLike = { x: number; y: number; width: number; height: number; right?: number; bottom?: number };

export function position(
  frame: RectLike,
  width: number,
  height: number,
  obstaclesList: readonly RectLike[],
  target?: RectLike | null,
): Point2 {
  const left = frame.x + 8;
  const top = frame.y + 8;
  const right = frame.x + frame.width - width - 8;
  const bottom = frame.y + frame.height - height - 8;
  const origin = target || frame;
  const cx = origin.x + (origin.width - width) / 2;
  const cy = origin.y + (origin.height - height) / 2;
  const xs = [cx];
  const ys = [cy];
  if (target) {
    xs.push(target.x - width - 14, target.x + target.width + 14);
    ys.push(target.y - height - 36, target.y + target.height + 14);
  }
  for (let i = 0; i <= 8; i++) {
    xs.push(left + ((right - left) * i) / 8);
    ys.push(top + ((bottom - top) * i) / 8);
  }
  let best: Point2 = [left, top];
  let score = Infinity;
  const clamp = (n: number, min: number, max: number) => (max < min ? (min + max) / 2 : Math.min(max, Math.max(min, n)));
  for (const dx of xs) {
    for (const dy of ys) {
      const x = clamp(dx, left, right);
      const y = clamp(dy, top, bottom);
      const overlap = (rect: RectLike, above = 10) => {
        const w = Math.min(x + width, rect.x + rect.width + 10) - Math.max(x, rect.x - 10);
        const h = Math.min(y + height, rect.y + rect.height + 10) - Math.max(y, rect.y - above);
        return Math.max(0, w) * Math.max(0, h);
      };
      const covered = obstaclesList.reduce((area, rect) => area + overlap(rect), 0);
      const dist = Math.hypot(x - cx, y - cy) + (target && y > cy ? 15 : 0);
      const cost = (target ? overlap(target, 34) * 1000 : 0) + covered + dist / (frame.width + frame.height);
      if (cost < score) {
        score = cost;
        best = [x, y];
      }
    }
  }
  return best;
}

export function obstacles(): DOMRect[] {
  const nodes = document.querySelectorAll<HTMLElement>(
    "#tools,#quick,#zoom,#document,#history,#wb-narration,.wb-pill-doc,.wb-pill-surface,.wb-surface-group,.wx-ruler,[data-object]",
  );
  return Array.from(nodes)
    .filter(node => !node.hidden)
    .map(node => node.getBoundingClientRect())
    .filter(rect => rect.width || rect.height);
}

const manual = new WeakMap<HTMLElement, Point2>();

export function resetPanel(bar: HTMLElement): void {
  manual.delete(bar);
}

function movePanel(bar: HTMLElement, x: number, y: number): void {
  const left = Math.max(8, Math.min(window.innerWidth - bar.offsetWidth - 8, x));
  const top = Math.max(8, Math.min(window.innerHeight - bar.offsetHeight - 8, y));
  manual.set(bar, [left, top]);
  bar.style.left = `${left}px`;
  bar.style.top = `${top}px`;
}

export function placeBar(bar: HTMLElement, target: RectLike): void {
  const saved = manual.get(bar);
  if (saved) {
    movePanel(bar, saved[0], saved[1]);
    return;
  }
  if (bar.id === "context") {
    const x = Math.max(
      8,
      Math.min(window.innerWidth - bar.offsetWidth - 8, target.x + (target.width - bar.offsetWidth) / 2),
    );
    const y = target.y - bar.offsetHeight - 36;
    if (
      y >= 8 &&
      !obstacles().some(
        r => r.x < x + bar.offsetWidth && r.right > x && r.y < y + bar.offsetHeight && r.bottom > y,
      )
    ) {
      bar.style.left = `${x}px`;
      bar.style.top = `${y}px`;
      return;
    }
  }
  const [x, y] = position(
    { x: 0, y: 0, width: window.innerWidth, height: window.innerHeight },
    bar.offsetWidth,
    bar.offsetHeight,
    obstacles(),
    target,
  );
  bar.style.left = `${x}px`;
  bar.style.top = `${y}px`;
}

export function addPanelGrip(bar: HTMLElement, label: string, onStart?: () => void): void {
  const grip = document.createElement("button");
  grip.type = "button";
  grip.className = "wb-panel-grip";
  grip.title = label;
  grip.setAttribute("aria-label", label);
  grip.onpointerdown = event => {
    if (event.button !== 0) return;
    event.preventDefault();
    onStart?.();
    const x = bar.offsetLeft - event.clientX;
    const y = bar.offsetTop - event.clientY;
    grip.setPointerCapture(event.pointerId);
    grip.onpointermove = move => movePanel(bar, x + move.clientX, y + move.clientY);
    grip.onlostpointercapture = () => {
      grip.onpointermove = null;
    };
  };
  grip.onkeydown = event => {
    const dx = Number(event.key === "ArrowRight") - Number(event.key === "ArrowLeft");
    const dy = Number(event.key === "ArrowDown") - Number(event.key === "ArrowUp");
    if (!dx && !dy) return;
    event.preventDefault();
    event.stopPropagation();
    onStart?.();
    movePanel(bar, bar.offsetLeft + dx * 12, bar.offsetTop + dy * 12);
  };
  bar.append(grip);
}
