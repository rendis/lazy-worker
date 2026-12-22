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
      const dist = Math.hypot(x - cx, y - cy) + (target && y > cy ? 15 : 0);
      let cost = (target ? overlap(target, 34) * 1000 : 0) + dist / (frame.width + frame.height);
      for (let i = 0; i < obstaclesList.length && cost < score; i++) cost += overlap(obstaclesList[i]);
      if (cost < score) {
        score = cost;
        best = [x, y];
      }
    }
  }
  return best;
}

let screenBar: () => RectLike | null = () => null;

/** The Screen bar is another window, over this page: only its host knows where it is. */
export function setScreenBar(read: () => RectLike | null): void {
  screenBar = read;
}

function inView(selector: string): RectLike[] {
  const rects: RectLike[] = Array.from(document.querySelectorAll<HTMLElement>(selector))
    .filter(node => !node.hidden)
    .map(node => node.getBoundingClientRect());
  const outer = screenBar();
  if (outer) rects.push(outer);
  return rects.filter(rect => rect.width || rect.height);
}

export function obstacles(): RectLike[] {
  return inView(
    "#tools,#quick,#zoom,#document,#history,#wb-narration,.wb-pill-doc,.wb-pill-surface,.wb-surface-group,.wx-ruler,[data-object]",
  );
}

/** The bars that open panels. No panel opens over them. */
export function bars(except?: HTMLElement): RectLike[] {
  return inView(["tools", "quick", "context", "wb-narration"].filter(id => id !== except?.id).map(id => `#${id}`).join());
}

const GAP = 8;
const EDGE = 7;
/** A panel this tall is worth scrolling. */
const ENOUGH = 200;
/** Farther than this from its bar, a panel jumped over another one. */
const NEXT_TO = 24;

/**
 * Where a panel opens from `strip`, above or below it: the nearest room that no other bar takes, and of two as near the
 * larger. `down` keeps it below while it fits there. It never opens over what is `behind` the strip (the selection)
 * while there is room beside the strip itself. Returns null when no room is enough.
 */
export function openSpot(
  strip: RectLike,
  panel: { x: number; width: number; height: number },
  viewHeight: number,
  taken: readonly RectLike[],
  { behind, down = false }: { behind?: RectLike | null; down?: boolean } = {},
): { y: number; room: number } | null {
  const rooms = (others: readonly RectLike[]) => {
    const inWay = others.filter(r => r.x < panel.x + panel.width && r.x + r.width > panel.x);
    const edges = [strip, ...inWay].sort((a, b) => a.y - b.y);
    const found: { y: number; room: number; far: number; below: boolean }[] = [];
    let from = EDGE - GAP;
    for (const next of [...edges, { y: viewHeight - EDGE + GAP, height: 0 }]) {
      const room = next.y - from - 2 * GAP;
      if (room >= Math.min(panel.height, ENOUGH)) {
        const below = from >= strip.y + strip.height;
        const far = below ? from - strip.y - strip.height : strip.y - next.y;
        found.push({ y: below ? from + GAP : next.y - GAP - Math.min(panel.height, room), room, far: far > NEXT_TO ? far : 0, below });
      }
      from = Math.max(from, next.y + next.height);
    }
    const first = (r: { room: number; below: boolean }) => Number(down && r.below && r.room >= panel.height);
    return found.sort((a, b) => a.far - b.far || first(b) - first(a) || b.room - a.room);
  };
  return (behind && rooms([...taken, behind]).find(r => !r.far)) || rooms(taken)[0] || null;
}

/** Lifts what sits at the foot of the page over the bars that are there. A strip that the person moved stays where it is. */
export function clearOfBars(node: HTMLElement): void {
  if (node.style.top) return;
  node.style.bottom = "";
  if (node.hidden) return;
  const rect = node.getBoundingClientRect();
  let bottom = rect.bottom;
  for (const bar of bars(node).sort((a, b) => b.y - a.y)) {
    if (bar.x < rect.right && bar.x + bar.width > rect.left && bar.y < bottom && bar.y + bar.height > bottom - rect.height) bottom = bar.y - GAP;
  }
  if (bottom < rect.bottom && bottom - rect.height >= EDGE) node.style.bottom = `${window.innerHeight - bottom}px`;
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
  const width = bar.offsetWidth;
  const height = bar.offsetHeight;
  const taken = obstacles();
  if (bar.id === "context") {
    const x = Math.max(8, Math.min(window.innerWidth - width - 8, target.x + (target.width - width) / 2));
    const y = target.y - height - 36;
    if (y >= 8 && !taken.some(r => r.x < x + width && r.x + r.width > x && r.y < y + height && r.y + r.height > y)) {
      bar.style.left = `${x}px`;
      bar.style.top = `${y}px`;
      return;
    }
  }
  const [x, y] = position(
    { x: 0, y: 0, width: window.innerWidth, height: window.innerHeight },
    width,
    height,
    taken,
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
