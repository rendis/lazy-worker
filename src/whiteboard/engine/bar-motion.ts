/**
 * Glass toolbar/popover motion helpers.
 * Uses `hideNow` from `src/ui/motion` so visibility writes comply with `check:ui`.
 */
import { hideNow } from "../../ui/motion";
import type { Box } from "./types";

const prefersReduced = () =>
  typeof window !== "undefined" && window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;

function finishExit(panel: HTMLElement): void {
  panel.classList.remove("leaving");
  panel.inert = false;
}

function cancelExit(panel: HTMLElement): void {
  if (!panel.inert) return;
  for (const motion of panel.getAnimations()) {
    if (motion.id === "panel-out") {
      motion.onfinish = null;
      motion.cancel();
    }
  }
  finishExit(panel);
}

export function hidePanel(panel: HTMLElement, immediate = false): void {
  if (immediate) {
    cancelExit(panel);
    hideNow(panel, true);
    return;
  }
  if (panel.hidden) return;
  if (panel.getClientRects().length && !prefersReduced()) {
    const opacity = getComputedStyle(panel).opacity;
    for (const motion of panel.getAnimations()) if (motion.id === "options-in") motion.cancel();
    panel.classList.add("leaving");
    panel.inert = true;
    const out = panel.animate(
      [
        { opacity, scale: "1" },
        { opacity: 0, scale: ".94" },
      ],
      { duration: 145, id: "panel-out", easing: "ease-out" },
    );
    out.onfinish = () => finishExit(panel);
  }
  hideNow(panel, true);
}

export function revealOptions(node: HTMLElement, fadeOnly = false): void {
  for (const motion of node.getAnimations()) if (motion.id === "options-in") motion.cancel();
  if (!prefersReduced()) {
    node.animate(
      fadeOnly
        ? [{ opacity: 0 }, { opacity: 1 }]
        : [
            { opacity: 0.32, translate: "0 3px" },
            { opacity: 1, translate: "0 0" },
          ],
      { id: "options-in", duration: fadeOnly ? 180 : 140, easing: "ease-out" },
    );
  }
}

export function showPanel(panel: HTMLElement): void {
  cancelExit(panel);
  hideNow(panel, false);
}

export function panelMotion(panel: HTMLElement): (() => void) | undefined {
  if (panel.hidden) return;
  const old = panel.getBoundingClientRect();
  for (const a of panel.getAnimations()) if (a.id === "panel-size") a.cancel();
  if (!old.width || !old.height || prefersReduced()) return;
  return () => {
    const next = panel.getBoundingClientRect();
    if (
      !next.width ||
      !next.height ||
      (Math.abs(old.width - next.width) < 1 && Math.abs(old.height - next.height) < 1)
    ) {
      return;
    }
    const x = old.left - next.left + (old.width - next.width) / 2;
    const y = old.top - next.top + (old.height - next.height) / 2;
    const near = Math.abs(x) < 150 && Math.abs(y) < 120;
    const dx = Math.max(
      -next.x + (old.width - next.width) / 2,
      Math.min(window.innerWidth - next.right - (old.width - next.width) / 2, near ? x : 0),
    );
    const dy = Math.max(
      -next.y + (old.height - next.height) / 2,
      Math.min(window.innerHeight - next.bottom - (old.height - next.height) / 2, near ? y : 0),
    );
    const start = `translate(${dx}px,${dy}px) scale(${old.width / next.width},${old.height / next.height})`;
    panel.animate([{ transform: start }, { transform: "none" }], {
      id: "panel-size",
      duration: 205,
      easing: "cubic-bezier(.22,.72,.28,1)",
    });
  };
}

export function barMotion(bar: HTMLElement): (() => void) | undefined {
  if (bar.hidden || !bar.getClientRects().length || prefersReduced()) return;
  const controls = () =>
    new Map(
      [...bar.querySelectorAll<HTMLButtonElement | HTMLSelectElement>("button,select")]
        .filter(b => b.getClientRects().length)
        .map(b => [b.dataset.command || b.dataset.role || b.getAttribute("aria-label") || b.title, b] as const),
    );
  const resize = bar.id !== "tools" ? panelMotion(bar) : undefined;
  const before = controls();
  const rects = new Map([...before].map(([key, b]) => [key, b.getBoundingClientRect()] as const));
  const base = bar.getBoundingClientRect();
  return () => {
    const after = controls();
    if (resize) resize();
    const color = before.get("color")?.style.getPropertyValue("--pigment");
    const next = after.get("color");
    if (color && next && color !== next.style.getPropertyValue("--pigment")) {
      next
        .querySelector("i")
        ?.animate([{ backgroundColor: color }, { backgroundColor: next.style.getPropertyValue("--pigment") }], {
          duration: 180,
          easing: "ease-out",
        });
    }
    if (before.size === after.size && [...before.keys()].every(key => after.has(key))) return;
    const now = bar.getBoundingClientRect();
    const nearby = Math.abs(now.y - base.y) < 20 && Math.abs(now.x - base.x) < 90;
    if (nearby) {
      for (const [key, b] of before) {
        if (after.has(key)) continue;
        const r = rects.get(key)!;
        const ghost = document.createElement("span");
        ghost.className = "wb-bar-departure";
        ghost.inert = true;
        const icon = b.querySelector("svg");
        if (icon) ghost.append(icon.cloneNode(true));
        else if (b.style.getPropertyValue("--pigment")) ghost.style.background = b.style.getPropertyValue("--pigment");
        else ghost.textContent = b instanceof HTMLSelectElement ? (b.selectedOptions[0]?.textContent ?? "") : b.textContent;
        Object.assign(ghost.style, {
          left: `${r.x}px`,
          top: `${r.y}px`,
          width: `${r.width}px`,
          height: `${r.height}px`,
          color: getComputedStyle(bar).color,
        });
        document.body.append(ghost);
        const out = ghost.animate([{ opacity: 1 }, { opacity: 0, scale: ".85" }], {
          duration: 110,
          fill: "forwards",
          easing: "ease-out",
        });
        out.onfinish = out.oncancel = () => ghost.remove();
      }
    }
    for (const [key, b] of after) {
      const old = rects.get(key);
      if (!old || !nearby) {
        b.animate(
          [
            { opacity: 0, scale: ".88" },
            { opacity: 1, scale: "1" },
          ],
          { id: "control-in", duration: 145, delay: 45, fill: "backwards", easing: "ease-out" },
        );
      } else {
        const r = b.getBoundingClientRect();
        const dx = old.x - r.x;
        const dy = old.y - r.y;
        if (
          Math.abs(dx) > 1 &&
          Math.abs(dx) < 60 &&
          Math.abs(dy) < 3 &&
          old.left >= now.left &&
          old.right <= now.right
        ) {
          b.querySelector("svg,i")?.animate([{ translate: `${dx}px ${dy}px` }, { translate: "0 0" }], {
            duration: 180,
            easing: "ease-out",
          });
        }
      }
    }
  };
}

export function glideFit<T extends Box>(
  bar: HTMLElement,
  from: T,
  to: T,
  commit: () => void,
  preview: (frame: T) => void,
): (() => void) | undefined {
  const origin = bar.getBoundingClientRect();
  commit();
  if (prefersReduced()) return;
  const dest = bar.getBoundingClientRect();
  const dx = origin.left - dest.left;
  const dy = origin.top - dest.top;
  const start = performance.now();
  let frame = 0;
  function step(now: number): void {
    const t = Math.max(0, Math.min(1, (now - start) / 230));
    const remaining = (1 - t) ** 3;
    const current: T = {
      ...to,
      x: to.x + (from.x - to.x) * remaining,
      y: to.y + (from.y - to.y) * remaining,
      w: to.w + (from.w - to.w) * remaining,
      h: to.h + (from.h - to.h) * remaining,
    };
    bar.style.translate = t === 1 ? "" : `${dx * remaining}px ${dy * remaining}px`;
    preview(current);
    if (t < 1) frame = requestAnimationFrame(step);
  }
  step(start);
  return () => {
    cancelAnimationFrame(frame);
    bar.style.translate = "";
  };
}

export function selectionMotion(host: HTMLElement | null, selector: string): (() => void) | undefined {
  if (!host || host.hidden || prefersReduced()) return;
  const current = () => host.querySelector<HTMLElement>(selector);
  const old = current();
  if (!old?.offsetWidth) return;
  const previous = old.querySelector<HTMLElement>(".wb-choice-marker");
  const from = (previous || old).getBoundingClientRect();
  const identity = (b: HTMLElement) => b.dataset.command || b.dataset.value || b.getAttribute("aria-label") || b.title || b.textContent;
  const key = identity(old);
  const pressed = getComputedStyle(old).color;
  return () => {
    const next = current();
    if (!next?.offsetWidth || host.hidden || identity(next) === key) return;
    const to = next.getBoundingClientRect();
    previous?.remove();
    if (!to.width || !to.height) return;
    const marker = document.createElement("span");
    marker.className = "wb-choice-marker";
    next.append(marker);
    const start = marker.getBoundingClientRect();
    const size = next.classList.contains("eraser-size");
    const dx = ((from.x + from.width / 2 - start.x - start.width / 2) * marker.offsetWidth) / (start.width || 1);
    const dy = size
      ? 0
      : ((from.y + from.height / 2 - start.y - start.height / 2) * marker.offsetHeight) / (start.height || 1);
    const scale = size ? 1 : from.width / (start.width || 1);
    const timing: KeyframeAnimationOptions = { duration: 200, easing: "cubic-bezier(.22,.75,.25,1)" };
    if (!size && !next.classList.contains("swatch")) {
      const source = [...host.querySelectorAll<HTMLElement>("button")].find(b => identity(b) === key);
      if (source) {
        const normal = getComputedStyle(host).color;
        source.animate([{ color: pressed }, { color: normal, offset: 0.55 }, { color: normal }], timing);
        next.animate([{ color: normal }, { color: normal, offset: 0.4 }, { color: pressed }], timing);
      }
    }
    const motion = marker.animate(
      [{ transform: `translate(${dx}px,${dy}px) scaleX(${scale})` }, { transform: "none" }],
      { id: "selection-slide", ...timing },
    );
    motion.onfinish = motion.oncancel = () => marker.remove();
  };
}

export function segment(button: HTMLButtonElement, group: string): HTMLButtonElement {
  button.dataset.segment = group;
  const select = button.onclick;
  button.onclick = event => {
    const host = button.closest<HTMLElement>(".swatches, #quick, #context, #options, #wb-narration, .wb-write-dock, .wx-dialog");
    const move = selectionMotion(host, `[data-segment="${group}"]:is([aria-pressed=true],.active,.chosen)`);
    select?.call(button, event);
    move?.();
  };
  return button;
}

/** Require a fresh movement after an explicit click, even if a repaint replaces the button. */
export function onToolHover(button: HTMLButtonElement, reveal: () => void): void {
  let timer = 0;
  const cancel = () => window.clearTimeout(timer);
  button.addEventListener("pointerleave", cancel);
  button.addEventListener("pointerdown", cancel);
  button.addEventListener("pointermove", event => {
    cancel();
    if (event.buttons || event.pointerType === "touch") return;
    timer = window.setTimeout(() => {
      if (button.isConnected && button.matches(":hover")) reveal();
    }, 350);
  });
}
