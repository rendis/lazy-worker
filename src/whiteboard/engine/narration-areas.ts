import type { Box, Viewport } from "./types";
import type { NarrationArea } from "./narration";

// A frame never owns the interior. The canvas keeps receiving ink and selection gestures.
export function narrationAreas(
  surface: SVGSVGElement,
  change: (id: string, box: Box | null) => void,
  labels: { move: string; resize: string; remove: string },
) {
  const layer = document.createElement("div");
  layer.className = "wb-playback-frames";
  surface.after(layer);
  let dragging = false;
  let scale = 1;
  const frames = new Map<string, HTMLDivElement>();

  function place(node: HTMLElement, box: Box) {
    Object.assign(node.style, {
      left: box.x * scale + "px", top: box.y * scale + "px",
      width: box.w * scale + "px", height: box.h * scale + "px",
    });
  }

  function frame({ id, label, box }: NarrationArea) {
    const node = document.createElement("div");
    node.className = "wb-playback-frame";
    function handle(kind: "move" | "resize" | "remove", mark: string) {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "wb-area-" + kind;
      b.textContent = mark;
      b.title = labels[kind];
      b.setAttribute("aria-label", `${labels[kind]} ${label}`);
      node.append(b);
      if (kind === "remove") {
        b.onclick = () => change(id, null);
        return;
      }
      const shift = (dx: number, dy: number): Box => kind === "move"
        ? { ...box, x: box.x + dx / scale, y: box.y + dy / scale }
        : { ...box, w: Math.max(24 / scale, box.w + dx / scale), h: Math.max(24 / scale, box.h + dy / scale) };
      b.onkeydown = ev => {
        if (!ev.key.startsWith("Arrow")) return;
        ev.preventDefault();
        const step = ev.shiftKey ? 10 : 1;
        change(id, shift(step * (+(ev.key === "ArrowRight") - +(ev.key === "ArrowLeft")),
          step * (+(ev.key === "ArrowDown") - +(ev.key === "ArrowUp"))));
      };
      b.onpointerdown = start => {
        if (start.button || dragging) return;
        dragging = true;
        b.setPointerCapture(start.pointerId);
        const next = (ev: PointerEvent) => shift(ev.clientX - start.clientX, ev.clientY - start.clientY);
        b.onpointermove = ev => place(node, next(ev));
        b.onlostpointercapture = () => {
          dragging = false;
          b.onpointermove = b.onpointerup = null;
          place(node, box);
        };
        b.onpointerup = ev => {
          dragging = false;
          b.onlostpointercapture = b.onpointermove = b.onpointerup = null;
          if (start.clientX !== ev.clientX || start.clientY !== ev.clientY) change(id, next(ev));
        };
      };
    }
    handle("move", label);
    handle("resize", "↘");
    handle("remove", "×");
    return node;
  }

  let previous = "";
  return {
    render(areas: NarrationArea[], view: Viewport) {
      if (dragging) return;
      scale = view.zoom;
      layer.style.transform = `translate(${view.x}px,${view.y}px)`;
      const key = JSON.stringify(areas);
      if (key !== previous) {
        previous = key;
        const focused = document.activeElement;
        const id = [...frames].find(([, n]) => n.contains(focused))?.[0];
        frames.clear();
        for (const area of areas) frames.set(area.id, frame(area));
        layer.replaceChildren(...frames.values());
        if (id && focused) frames.get(id)?.querySelector<HTMLElement>("." + focused.className)?.focus();
      }
      for (const area of areas) place(frames.get(area.id)!, area.box);
    },
    destroy: () => layer.remove(),
  };
}
