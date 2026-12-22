/** The narration of a board on the screen: its bar, the areas a person marks, and the clock that plays the steps. */
import { Gauge, Lasso, Layers2, Pause, Play, Plus, RefreshCcw, Repeat, Scan, SkipBack, SkipForward, Trash2, X } from "lucide";
import { tr } from "../words";
import { barMotion, hidePanel, revealOptions, segment, showPanel } from "./bar-motion";
import { world } from "./drawing";
import type { Editor } from "./editor";
import { clamp } from "./geometry";
import type { NarrationSession } from "./narration";
import { narrationAreas } from "./narration-areas";
import { button, divider, el } from "./panel-parts";
import { addPanelGrip, resetPanel } from "./placement";
import { readPreferences, type SavedControlPreferences } from "./preferences";
import type { Point2 } from "./types";

export type NarrationBarHost = {
  e: Editor;
  narration: NarrationSession;
  bar: HTMLElement;
  surface: SVGSVGElement;
  container: HTMLElement;
  /** The bars of the board are hidden. */
  hidden: () => boolean;
  hint: (control: HTMLElement) => void;
  place: (node: HTMLElement, x: number, y: number) => void;
  persist: (extra: SavedControlPreferences) => void;
  selectionBar: () => void;
  exit: () => void;
};

export function narrationControls({ e, narration, bar: narrationBar, surface, container, hidden, hint, place, persist, selectionBar, exit }: NarrationBarHost) {
  let narrationTimer = 0;
  let cancelPicker: (() => void) | null = null;
  let narratedSelection: string[] = [];

  // The picker owns a single gesture. Once released, keep the canvas interactive.
  const frames = narrationAreas(surface, (id, box) => {
    narration.setVisibleText(e.visibleText());
    if (box) narration.updateArea(id, box, e.objects);
    else narration.removeArea(id, e.objects);
    refreshPlayback();
  }, {
    move: tr("wbMoveArea"),
    resize: tr("wbResizeArea"),
    remove: tr("wbRemoveArea"),
  });

  function startPickingNarrationArea(): void {
    if (cancelPicker) return;
    const shade = el("div", null, "wb-narration-area-picker");
    const rect = el("div", null, "wb-region-box");
    const { left, top, width, height } = surface.getBoundingClientRect();
    let start: Point2 | null = null;
    let end: Point2 = [width / 2, height / 2];
    const cleanup = () => {
      cancelPicker = null;
      shade.remove();
    };
    cancelPicker = cleanup;
    function preview(point: Point2) {
      end = [clamp(point[0], 0, width), clamp(point[1], 0, height)];
      const [x, y] = start ?? end;
      Object.assign(rect.style, {
        left: left + Math.min(x, end[0]) + "px", top: top + Math.min(y, end[1]) + "px",
        width: Math.max(3, Math.abs(end[0] - x)) + "px", height: Math.max(3, Math.abs(end[1] - y)) + "px",
      });
      if (!rect.isConnected) shade.append(rect);
    }
    function finish() {
      cleanup();
      if (!start || Math.abs(end[0] - start[0]) < 24 || Math.abs(end[1] - start[1]) < 24) return;
      const [x, y] = world([Math.min(start[0], end[0]), Math.min(start[1], end[1])], e.v);
      narration.setVisibleText(e.visibleText());
      narration.addArea({ x, y, w: Math.abs(start[0] - end[0]) / e.v.zoom, h: Math.abs(start[1] - end[1]) / e.v.zoom }, e.objects);
      refreshPlayback();
    }
    shade.onpointerdown = ev => {
      if (ev.button !== 0) return;
      ev.preventDefault();
      start = [clamp(ev.clientX - left, 0, width), clamp(ev.clientY - top, 0, height)];
      preview(start);
      shade.setPointerCapture(ev.pointerId);
    };
    shade.onpointermove = ev => {
      if (start && shade.hasPointerCapture(ev.pointerId)) preview([ev.clientX - left, ev.clientY - top]);
    };
    shade.onpointercancel = cleanup;
    shade.onpointerup = ev => {
      if (!start || ev.button) return;
      preview([ev.clientX - left, ev.clientY - top]);
      finish();
    };
    shade.tabIndex = -1;
    shade.onkeydown = ev => {
      ev.preventDefault();
      ev.stopPropagation();
      if (ev.key === "Escape") cleanup();
      if (ev.key === "Enter" || ev.key === " ") {
        if (start) finish();
        else { start = end; preview(end); }
      }
      const step = ev.shiftKey ? 10 : 1;
      if (ev.key.startsWith("Arrow")) preview([
        end[0] + step * (+(ev.key === "ArrowRight") - +(ev.key === "ArrowLeft")),
        end[1] + step * (+(ev.key === "ArrowDown") - +(ev.key === "ArrowUp")),
      ]);
    };
    container.append(shade);
    shade.focus();
  }

  function stopNarrationTimer(): void {
    cancelAnimationFrame(narrationTimer);
    narrationTimer = 0;
  }

  function applyNarrationProjection(): void {
    if (e.ids.length) {
      const visible = new Set(e.visibleObjects.map(o => o.id));
      const ids = e.ids.filter(id => visible.has(id));
      if (ids.length !== e.ids.length) {
        e.ids = ids;
        selectionBar();
      }
    }
    e.paint(e.objects, true);
  }

  function syncNarrationTimer(): void {
    stopNarrationTimer();
    if (!narration.snapshot().playing || e.contentHidden) return;
    let previous = performance.now();
    const tick = (now: number) => {
      const elapsed = Math.min(100, now - previous);
      previous = now;
      if (!e.drag && !e.editing && !cancelPicker && !container.inert && !document.hidden && !document.querySelector("dialog[open]")) {
        const next = narration.tick(elapsed);
        applyNarrationProjection();
        const count = narrationBar.querySelector(".wb-narration-count");
        const label = next.step + " / " + next.steps.length;
        if (count && count.textContent !== label) count.textContent = label;
        if (!next.playing) {
          narrationTimer = 0;
          renderNarrationBar();
          return;
        }
      }
      narrationTimer = requestAnimationFrame(tick);
    };
    narrationTimer = requestAnimationFrame(tick);
  }

  function refreshPlayback(): void {
    applyNarrationProjection();
    renderNarrationBar();
  }

  function renderNarrationBar(): void {
    const st = narration.snapshot();
    const shown = st.active && !hidden() && !e.contentHidden;
    frames.render(shown && st.scope === "areas" ? st.areas : [], e.v);
    if (st.playing && !e.contentHidden) {
      if (!narrationTimer) syncNarrationTimer();
    } else stopNarrationTimer();
    if (!shown) {
      cancelPicker?.();
      hidePanel(narrationBar);
      return;
    }
    const entering = narrationBar.hidden;
    const resize = barMotion(narrationBar);
    const focusIndex = Array.from(narrationBar.children).indexOf(document.activeElement!);
    const step = (delta: number) => {
      narration.setPlaying(false);
      narration.advance(delta);
      refreshPlayback();
    };
    const back = button(tr("wbStepPrevious"), SkipBack, () => step(-1));
    const next = button(tr("wbStepNext"), SkipForward, () => step(1));
    const play = button(st.playing ? tr("wbPause") : tr("wbPlay"), st.playing ? Pause : Play, () => {
      narration.setPlaying(!st.playing);
      refreshPlayback();
    });
    const restart = button(tr("wbRestart"), RefreshCcw, () => {
      narration.restart();
      refreshPlayback();
    });
    const loop = button(tr("wbLoop"), Repeat, () => {
      narration.setLoop(!st.loop);
      persist({ playback: { loop: !st.loop, speed: st.speed } });
      renderNarrationBar();
    });
    loop.classList.toggle("active", st.loop);
    loop.setAttribute("aria-pressed", String(st.loop));
    const speed = button(String(st.speed).replace(".", tr("wbDecimalMark")) + "×", Gauge, () => {
      const speeds = [0.5, 0.75, 1, 1.5, 2];
      const value = speeds[(speeds.indexOf(st.speed) + 1) % speeds.length];
      narration.setSpeed(value);
      persist({ playback: { loop: st.loop, speed: value } });
      renderNarrationBar();
    }, true);
    speed.title = tr("wbSpeed");
    const choices = (["all", "selection", "areas"] as const).map(scope => {
      const label = { all: tr("wbNarrateAll"), selection: tr("wbExportSelection"), areas: tr("wbAreas") }[scope];
      const icon = { all: Layers2, selection: Lasso, areas: Scan }[scope];
      const b = button(label, icon, () => {
        if (scope === "selection" && e.ids.length) narratedSelection = e.ids.slice();
        narration.setScope(scope, e.objects, narratedSelection);
        refreshPlayback();
        if (scope === "areas" && !st.areas.length) startPickingNarrationArea();
      });
      b.disabled = scope === "selection" && !e.ids.length && !narratedSelection.length;
      b.setAttribute("aria-pressed", String(st.scope === scope));
      b.classList.toggle("active", st.scope === scope);
      return segment(b, "scope");
    });
    const areaButtons: HTMLElement[] = [];
    if (st.scope === "areas") {
      areaButtons.push(button(tr("wbAddArea"), Plus, startPickingNarrationArea));
      if (st.areas.length) areaButtons.push(button(tr("wbClearAreas"), Trash2, () => {
        narration.clearAreas(e.objects, []);
        refreshPlayback();
      }));
    }
    narrationBar.replaceChildren(
      ...choices, ...areaButtons, divider(),
      ...(st.steps.length ? [restart, back, play, next,
        el("span", st.step + " / " + st.steps.length, "wb-narration-count"), divider()] : []),
      loop, speed,
      button(tr("wbNarrationExit"), X, () => exit()),
    );
    addPanelGrip(narrationBar, tr("wbMovePanel"));
    showPanel(narrationBar);
    if (narrationBar.style.top) place(narrationBar, narrationBar.offsetLeft, narrationBar.offsetTop);
    for (const b of narrationBar.querySelectorAll("button:not(.wb-panel-grip)")) hint(b as HTMLElement);
    if (entering) revealOptions(narrationBar);
    if (focusIndex >= 0) (narrationBar.children[focusIndex] as HTMLElement)?.focus({ preventScroll: true });
    resize?.();
  }

  function start(): void {
    resetPanel(narrationBar);
    narrationBar.removeAttribute("style");
    narratedSelection = e.ids.slice();
    const saved = readPreferences().playback;
    if (typeof saved?.loop === "boolean") narration.setLoop(saved.loop);
    if (saved?.speed) narration.setSpeed(saved.speed);
    narration.setVisibleText(e.visibleText());
    narration.enter(e.objects, narratedSelection);
    applyNarrationProjection();
    syncNarrationTimer();
  }

  /** A change of the board while it is narrated keeps the steps in line with it. */
  function reconcile(): void {
    if (narration.snapshot().active) {
      narration.setVisibleText(e.visibleText());
      narration.reconcile(e.objects, narratedSelection);
      refreshPlayback();
    }
  }

  return {
    start,
    reconcile,
    render: renderNarrationBar,
    stop: stopNarrationTimer,
    destroy(): void {
      stopNarrationTimer();
      cancelPicker?.();
      frames.destroy();
    },
  };
}
