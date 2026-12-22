/**
 * Unified pointer, wheel, pinch, laser/focus spotlight, and keyboard input binder.
 *
 * Production boundaries enforced here:
 * - No historic `Cmd+S` / Save / Save As shortcuts (Boards autosaves transparently).
 * - On Screen (`e.transparent`), pan, zoom, pinch, wheel-pan, Space-pan, fit (`0`),
 *   and viewport-shift on resize are strictly blocked at the input boundary.
 */
import { commandDown, lettersDown } from "../keys";
import { tr } from "../words";
import { toolSize } from "./tool-size";
import { creationCursors } from "./cursors";
import { world, zoomAt } from "./drawing";
import { distance, resizeViewport, svg } from "./geometry";
import type { Editor } from "./editor";
import type { RulerGuide } from "./extras";
import { bounds } from "./selection";
import type { Box, NoteObject, Point2, ShapeObject, TextObject } from "./types";

const gestures = ["gesturestart", "gesturechange", "gestureend"];

export type InputBindings = {
  spotlight: HTMLElement;
  menu: HTMLElement;
  collapseQuick: () => void;
  persist: () => void;
  run: (command: string, anchor?: HTMLElement | null) => void;
  shortcut: (key: string) => string | undefined;
  toast: (message: string) => void;
  close: () => void;
  write: (item: ShapeObject | TextObject | NoteObject) => void;
  snapRuler: (pt: Point2) => RulerGuide | null;
  transformSelection: (target: Partial<Box>, angle?: number, merge?: string) => void;
  openContext: (viewportPt: Point2, surfacePt?: Point2) => void;
  /** Optional Escape interceptor (e.g. cancel Screen region selection or release Draw -> Interact). Return true if handled. */
  onEscape?: () => boolean;
  registerKeyboardMode?: (toggle: () => void) => void;
};

export function bindInput(e: Editor, bindings: InputBindings): () => void {
  const {
    spotlight: spot,
    menu,
    collapseQuick,
    persist,
    run,
    shortcut,
    toast,
    close,
    write,
    snapRuler,
    transformSelection,
    openContext,
    onEscape,
  } = bindings;
  const root = e.root;
  const pointers = new Map<number, Point2>();
  let space = false;
  let pinched: { scale: number } | null = null;
  let pinch: { center: Point2; dist: number; v: typeof e.v } | null = null;
  let cross: Point2 | null = null;
  let previous: Point2 | null = null;
  let active: number | null = null;
  let lastTap: { id: string; time: number; pt: Point2 } | null = null;
  let guide: RulerGuide | null = null;

  const at = (ev: { clientX: number; clientY: number }): Point2 => {
    const r = root.getBoundingClientRect();
    return [ev.clientX - r.left, ev.clientY - r.top];
  };
  const guideAt = (pt: Point2): RulerGuide | null =>
    ["pen", "pencil", "highlight", "tape", "arrow"].includes(e.tool) ? snapRuler(pt) : null;
  const guided = (pt: Point2): Point2 => (guide ? guide(pt) : pt);
  const point = (ev: { clientX: number; clientY: number }): Point2 => guided(at(ev));

  let focusPoint: Point2 | null = null;
  function clearSpotlight(): void {
    focusPoint = null;
    spot.style.background = "";
    previous = null;
  }

  function light(pt: Point2, ev?: PointerEvent): void {
    if (e.contentHidden) return;
    const [x, y] = pt;
    if (e.tool === "laser" || e.tool === "focus") {
      const f = e.styles.focus;
      const l = e.styles.laser;
      const dot =
        e.tool === "laser" || f.laser
          ? `radial-gradient(circle at ${x}px ${y}px, white 1px,${l.color} 4px,transparent 12px)`
          : "";
      const shade =
        e.tool === "focus"
          ? `radial-gradient(circle at ${x}px ${y}px,transparent ${f.radius}px,rgba(0,0,0,${f.dim}) ${f.radius + 30}px)`
          : "";
      spot.style.background = [dot, shade].filter(Boolean).join(",");
      focusPoint = e.tool === "focus" ? pt : null;
      if (!ev) return;
      if (e.tool === "laser" && l.fixed) {
        const marking = !space && !e.drag && (active === ev.pointerId || Boolean(ev.buttons & 1));
        if (e.laserEraser) {
          spot.style.background = `radial-gradient(circle at ${x}px ${y}px, #ffffff55 8px, #263844 9px, white 10px, transparent 11px)`;
        }
        if (marking) e.traceLaser(pt, previous);
        previous = marking ? pt : null;
        return;
      }
      const trail =
        e.tool === "laser" &&
        l.line &&
        (!l.onPress || Boolean(ev.buttons & 1) || (active === ev.pointerId && !e.drag)) &&
        !space;
      if (trail && previous && !window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) {
        const a = world(previous, e.v);
        const b = world(pt, e.v);
        const line = svg("line", {
          x1: a[0],
          y1: a[1],
          x2: b[0],
          y2: b[1],
          stroke: l.color,
          "stroke-width": 4 / e.v.zoom,
          "stroke-linecap": "round",
        });
        e.transient.append(line);
        line.animate([{ opacity: 0.9 }, { opacity: 0.9, offset: 0.55 }, { opacity: 0 }], {
          duration: l.duration * 1000,
        }).onfinish = () => line.remove();
      }
      previous = trail ? pt : null;
    } else {
      clearSpotlight();
    }
  }

  function gesture(): { center: Point2; dist: number } {
    const [a, b] = [...pointers.values()];
    return { center: [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2], dist: Math.max(1, distance(a, b)) };
  }

  function abort(): void {
    e.cancel();
    pointers.clear();
    active = null;
    if (pinch) e.flushViewport();
    pinch = null;
    clearSpotlight();
    e.paint();
  }

  function selectedArrowAt(ev: PointerEvent): boolean {
    if (!e.ids.length) return false;
    const target = e.hitAt(world(at(ev), e.v));
    return target?.type === "arrow" && e.ids.includes(target.id);
  }

  function updateCursor(ev: PointerEvent): boolean {
    if (!e.contentHidden && (e.tool === "note" || e.tool === "text")) {
      const p = world(at(ev), e.v);
      const over = e.drag ? e.drag.tool === "move" : Boolean(e.editTarget(p, e.hitAt(p)));
      root.style.cursor = over ? "move" : creationCursors[e.tool];
      return false;
    }
    if (e.tool === "arrow" && !e.contentHidden) {
      const over = e.drag ? e.drag.tool === "move" : selectedArrowAt(ev);
      root.style.cursor = over ? "move" : creationCursors.arrow;
      return over;
    }
    if (e.tool !== "pan" || e.contentHidden || e.transparent) return false;
    const p = world(at(ev), e.v);
    const over = e.ids.length > 0 && e.styles.pan.clickSelect && e.overSelection(p, e.hitAt(p));
    root.style.cursor = e.drag?.tool === "pan" ? "grabbing" : over ? "move" : "grab";
    return false;
  }

  function hover(ev: PointerEvent): void {
    const overArrow = updateCursor(ev);
    if (e.drag) return;
    const pt = at(ev);
    e.updateEraser(pt);
    if (e.tool === "arrow") {
      const handle = (ev.target as HTMLElement | SVGElement | null)?.dataset?.handle;
      const blocked = space || Boolean(ev.buttons) || Boolean(pinch) || Boolean(handle) || overArrow;
      e.hoverArrow(blocked ? null : (guideAt(pt)?.(pt) ?? pt));
    }
  }

  const onPointerDown = (ev: PointerEvent) => {
    if ((ev.button !== 0 && ev.button !== 1) || (ev.ctrlKey && ev.button === 0)) return;
    ev.preventDefault();
    root.focus({ preventScroll: true });
    if (!menu.hidden) {
      close();
      lastTap = null;
      return;
    }
    collapseQuick();
    root.setPointerCapture(ev.pointerId);
    pointers.set(ev.pointerId, at(ev));
    if (pointers.size === 2) {
      if (!e.transparent) {
        e.cancel();
        pinch = { ...gesture(), v: e.v };
        e.paint();
      }
      return;
    }
    if (pointers.size > 1) return;
    const wantPan = !e.transparent && (space || ev.button === 1);
    guide = !wantPan && ev.button === 0 ? guideAt(at(ev)) : null;
    active = ev.pointerId;
    const handle = (ev.target as HTMLElement | SVGElement | null)?.dataset?.handle;
    const target = e.hitAt(world(at(ev), e.v), 4);
    if (
      !e.contentHidden &&
      target &&
      ev.button === 0 &&
      !handle &&
      !ev.shiftKey &&
      lastTap?.id === target.id &&
      performance.now() - lastTap.time < 370 &&
      distance(at(ev), lastTap.pt) < 5 &&
      (target.type === "shape" || target.type === "text" || target.type === "note") &&
      !wantPan &&
      (e.tool === "select" || e.tool === "shape" || e.tool === "text" || e.tool === "note")
    ) {
      lastTap = null;
      e.down(at(ev), null, false, false, target);
      return;
    }
    if (wantPan || (e.tool !== "focus" && e.tool !== "laser")) {
      e.down(point(ev), handle, wantPan, ev.shiftKey);
    }
    if (e.styles.laser.fixed || e.styles.laser.onPress) previous = null;
    light(at(ev), ev);
  };

  const onPointerMove = (ev: PointerEvent) => {
    hover(ev);
    if (pointers.has(ev.pointerId)) pointers.set(ev.pointerId, at(ev));
    if (pinch && pointers.size >= 2 && !e.transparent) {
      const g = gesture();
      const v = zoomAt(pinch.v, pinch.center, (pinch.v.zoom * g.dist) / pinch.dist);
      e.setViewport({ ...v, x: v.x + g.center[0] - pinch.center[0], y: v.y + g.center[1] - pinch.center[1] }, true);
      return;
    }
    light(at(ev), ev);
    if (!e.drag || active !== ev.pointerId) return;
    // Only drawing follows every sample. The rest need the latest position.
    const every = ["pen", "pencil", "highlight", "tape", "arrow", "eraser", "select"].includes(e.drag.tool);
    const samples = (every && ev.getCoalescedEvents?.()) || [];
    for (const s of samples.length ? samples : [ev]) {
      e.move(point(s), ev.shiftKey, s.pointerType === "pen" ? s.pressure : 0, s.timeStamp);
    }
  };

  const onPointerUp = (ev: PointerEvent) => {
    if (
      e.tool === "laser" &&
      e.styles.laser.fixed &&
      active === ev.pointerId &&
      previous &&
      !e.contentHidden &&
      !e.drag &&
      !pinch &&
      distance(previous, at(ev)) > 0
    ) {
      e.traceLaser(at(ev), previous);
    }
    if (e.styles.laser.fixed || e.styles.laser.onPress) previous = null;
    pointers.delete(ev.pointerId);
    if (pinch) {
      if (!pointers.size) {
        pinch = null;
        e.flushViewport();
      }
      active = null;
      return;
    }
    if (active !== ev.pointerId) return;
    active = null;
    const tap =
      Boolean(e.drag) &&
      Math.max(e.drag!.travel, distance(e.drag!.origin, at(ev))) < 4 &&
      !(e.drag!.tool === "pencil" && e.drag!.points.length > 1);
    if (tap) {
      const obj = e.hitAt(world(at(ev), e.v));
      lastTap = obj ? { id: obj.id, time: performance.now(), pt: at(ev) } : null;
    } else {
      lastTap = null;
    }
    if (e.drag && !tap) e.move(point(ev), ev.shiftKey, 0, ev.timeStamp);
    e.up();
    updateCursor(ev);
  };

  const onPointerLeave = () => {
    clearSpotlight();
    e.updateEraser(null);
    e.hoverArrow(null);
  };

  const onContextMenu = (ev: MouseEvent) => {
    ev.preventDefault();
    if (e.drag || e.editing) return;
    const o = !e.contentHidden ? e.hitAt(world(at(ev), e.v)) : null;
    if (o) {
      if (e.tool !== "pan") e.tool = "select";
      if (!e.ids.includes(o.id)) e.select([o]);
    } else {
      e.select();
    }
    clearSpotlight();
    e.paint();
    openContext([ev.clientX, ev.clientY], at(ev));
  };

  // WebKit reports a trackpad pinch through its own gesture events.
  type GestureEvent = UIEvent & { scale: number; clientX: number; clientY: number };
  const onGesture = (event: Event) => {
    event.preventDefault();
    const ev = event as GestureEvent;
    if (ev.type === "gesturestart") pinched = { scale: 1 };
    if (!pinched || !(ev.scale > 0)) return;
    if (!e.transparent && !e.drag && !e.editing && ev.scale !== pinched.scale) {
      close();
      collapseQuick();
      e.zoom((e.v.zoom * ev.scale) / pinched.scale, at(ev));
    }
    pinched.scale = ev.scale;
    if (ev.type === "gestureend") pinched = null;
  };

  const onWheel = (ev: WheelEvent) => {
    ev.preventDefault();
    // Some versions report the same pinch as a wheel turn too.
    if (e.transparent || e.drag || e.editing || (pinched && ev.ctrlKey)) return;
    if (ev.deltaX || ev.deltaY) {
      close();
      collapseQuick();
    }
    const mode = ev.deltaMode;
    const dx = ev.deltaX * (mode === 1 ? 16 : mode === 2 ? e.frameRect.w : 1);
    const dy = ev.deltaY * (mode === 1 ? 16 : mode === 2 ? e.frameRect.h : 1);
    if (ev.ctrlKey || ev.metaKey) {
      if (dy) e.zoom(e.v.zoom * Math.exp(-Math.sign(dy) * Math.min(0.35, Math.abs(dy) * 0.006)), at(ev));
    } else {
      e.panBy(-(ev.shiftKey && !dx ? dy : dx), -(ev.shiftKey ? 0 : dy));
    }
  };

  const onBlur = () => {
    space = false;
    pinched = null;
    e.updateEraser(null);
    e.hoverArrow(null);
    if (e.drag || active !== null) abort();
    clearSpotlight();
  };

  // The floating header takes space inside the window and can change after a native resize.
  // Track the drawable surface so switching modes keeps the same world point centered.
  const onResize = () => {
    const size = e.surfaceSize;
    const width = root.clientWidth;
    const height = root.clientHeight;
    if (!width || !height || (width === size[0] && height === size[1])) return;
    e.surfaceSize = [width, height];
    if (!e.transparent && !e.frame) {
      e.setViewport(resizeViewport(e.v, size, e.surfaceSize));
    } else e.paint();
    const t = document.getElementById("tools");
    if (t && t.style.transform === "none") {
      const left = Math.max(8, Math.min(window.innerWidth - t.offsetWidth - 8, t.offsetLeft));
      const top = Math.max(8, Math.min(window.innerHeight - t.offsetHeight - 8, t.offsetTop));
      t.style.left = `${left}px`;
      t.style.top = `${top}px`;
    }
    close();
  };

  function drawCross(): void {
    if (!cross) return;
    const [x, y] = cross;
    e.handles.querySelector("[data-crosshair]")?.remove();
    e.handles.append(
      svg("path", {
        d: `M${x - 12},${y}h24M${x},${y - 12}v24`,
        "data-crosshair": "",
        stroke: "#167c75",
        "stroke-width": 2,
        "pointer-events": "none",
      }),
    );
  }

  const onKeyUp = (ev: KeyboardEvent) => {
    if (ev.key === " ") space = false;
  };

  function toggleKeyboardMode(): void {
    if (e.editing || e.drag) return;
    root.focus();
    cross = cross ? null : e.center;
    e.paint();
    if (cross) {
      drawCross();
      toast(tr("wbKeyboardHint"));
    }
  }
  bindings.registerKeyboardMode?.(toggleKeyboardMode);

  const onKeyDown = (ev: KeyboardEvent) => {
    if (ev.defaultPrevented || e.editing || ev.isComposing || document.querySelector("dialog[open]")) return;
    if (lettersDown(ev)) return;
    const k = ev.key.toLowerCase();
    const mod = commandDown(ev);
    const targetEl = ev.target as HTMLElement | null;

    if (k === "escape") {
      ev.preventDefault();
      if (!menu.hidden) close();
      else if (e.drag || cross) {
        cross = null;
        // Escape rejects the Draw and Hold suggestion, preserving the ink.
        if (e.drag?.converted) {
          e.drag.converted = null;
          e.up();
        }
        abort();
      } else if (onEscape?.()) return;
      else {
        e.use("select");
        clearSpotlight();
      }
      root.focus();
      return;
    }
    if (targetEl?.closest("input,select,textarea,[contenteditable=true]")) return;

    if (k === "f6") {
      ev.preventDefault();
      toggleKeyboardMode();
      return;
    }

    if (k.startsWith("arrow")) {
      if (e.transparent && ev.shiftKey && !cross && !e.ids.length && !e.drag) return;
      if (targetEl?.closest("button") && !cross && !e.ids.length) return;
      ev.preventDefault();
      const step = ev.shiftKey ? 10 : 1;
      const dx = step * (Number(k === "arrowright") - Number(k === "arrowleft"));
      const dy = step * (Number(k === "arrowdown") - Number(k === "arrowup"));
      if (cross) {
        cross = [cross[0] + dx, cross[1] + dy];
        if (e.drag) {
          e.move(guided(cross));
          e.flushPaint();
        } else e.handles.replaceChildren();
        drawCross();
        return;
      }
      if (e.ids.length && !ev.altKey) {
        const b = bounds(e.selected, e.objects);
        // A held key reads as one movement, so it is one undo step.
        if (b) transformSelection({ x: b.x + dx, y: b.y + dy }, 0, `nudge ${e.ids.join(" ")}`);
      } else if (!e.transparent) {
        collapseQuick();
        e.panBy(-dx * 30, -dy * 30);
      }
      return;
    }

    if (cross && (k === " " || k === "enter")) {
      ev.preventDefault();
      if (ev.repeat) return;
      if (e.drag) e.up();
      else {
        collapseQuick();
        guide = guideAt(cross);
        e.down(guided(cross));
      }
      if (e.editing) cross = null;
      else drawCross();
      return;
    }

    if (k === " " && !targetEl?.closest("button")) {
      if (!e.transparent) {
        ev.preventDefault();
        space = true;
        e.hoverArrow(null);
      }
      return;
    }

    if (
      !ev.shiftKey &&
      k === "enter" &&
      e.selected.length === 1 &&
      (e.selected[0].type === "text" || e.selected[0].type === "shape" || e.selected[0].type === "note") &&
      ev.target === root
    ) {
      write(e.selected[0]);
      return;
    }

    if (e.drag) return;

    // Production shortcut map: NO `Cmd+S` (Save/Save As removed — autosave is automatic).
    const modMap: Record<string, string> = {
      z: ev.shiftKey ? "redo" : "undo",
      c: "copy",
      x: "cut",
      d: "duplicate",
      g: ev.shiftKey ? "ungroup" : "group",
      k: "keys",
      ...(e.transparent ? {} : { o: "import" }),
      e: "export",
      w: "finish",
    };
    const plainMap: Record<string, string> = {
      s: "select",
      "?": "keys",
      ...(e.transparent ? {} : { "0": "fit" }),
      delete: "delete",
      backspace: "delete",
    };

    const id = mod
      ? modMap[k]
      : ev.shiftKey && k === "enter"
        ? "float"
        : ev.shiftKey && k === "b"
          ? "bar"
          : shortcut(k) || plainMap[k];

    if (id) {
      if (e.transparent && (id === "pan" || id === "paper" || id === "fit" || id === "origin")) return;
      ev.preventDefault();
      clearSpotlight();
      const selector = `${id in e.styles ? "#tools " : ""}[data-command="${id}"]`;
      run(id, document.querySelector<HTMLElement>(selector) || document.getElementById("tools"));
      if (cross) drawCross();
    } else if (!e.transparent && (k === "+" || k === "=" || k === "-")) {
      ev.preventDefault();
      e.zoom(e.v.zoom * (k === "-" ? 0.8 : 1.25));
    } else if (k === "[" || k === "]") {
      const s = e.styles[e.tool] as Record<string, unknown>;
      const key = e.tool === "focus" ? "radius" : e.tool === "eraser" ? "size" : "width";
      if (typeof s?.[key] === "number") {
        const size = toolSize(e.tool, s[key], k);
        s[key] = size.pixels;
        if (e.tool === "focus" && focusPoint) light(focusPoint);
        if (e.tool === "eraser") {
          e.styles.eraser.sizes[e.styles.eraser.slot] = e.styles.eraser.size;
          e.updateEraser();
        }
        persist();
        e.hooks.changed();
        toast(size.label);
      }
    }
  };

  root.addEventListener("pointerdown", onPointerDown);
  root.addEventListener("pointermove", onPointerMove);
  root.addEventListener("pointerup", onPointerUp);
  root.addEventListener("pointercancel", abort);
  root.addEventListener("pointerenter", hover);
  root.addEventListener("pointerleave", onPointerLeave);
  root.addEventListener("contextmenu", onContextMenu);
  root.addEventListener("wheel", onWheel, { passive: false });
  for (const type of gestures) root.addEventListener(type, onGesture);
  window.addEventListener("blur", onBlur);
  const surfaceSize = new ResizeObserver(onResize);
  surfaceSize.observe(root);
  document.addEventListener("keyup", onKeyUp);
  document.addEventListener("keydown", onKeyDown);

  return () => {
    root.removeEventListener("pointerdown", onPointerDown);
    root.removeEventListener("pointermove", onPointerMove);
    root.removeEventListener("pointerup", onPointerUp);
    root.removeEventListener("pointercancel", abort);
    root.removeEventListener("pointerenter", hover);
    root.removeEventListener("pointerleave", onPointerLeave);
    root.removeEventListener("contextmenu", onContextMenu);
    root.removeEventListener("wheel", onWheel);
    for (const type of gestures) root.removeEventListener(type, onGesture);
    window.removeEventListener("blur", onBlur);
    surfaceSize.disconnect();
    document.removeEventListener("keyup", onKeyUp);
    document.removeEventListener("keydown", onKeyDown);
  };
}
