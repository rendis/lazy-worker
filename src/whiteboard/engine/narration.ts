/**
 * Stage 6 — Narration (visual playback projection, clapperboard mode).
 *
 * Pure visual projection over surviving board/screen objects in creation order
 * (`createdSeq` ascending), independent of z-order, edits, moves, or undo history.
 * Never mutates document state, never writes undo entries, and never captures media.
 */
import { boxCorners, lasso, selectionIds, type TextLineBox } from "./selection";
import type { BoardObject, Box } from "./types";

export type NarrationScope = "all" | "selection" | "areas";

export type NarrationArea = {
  id: string;
  label: string;
  box: Box;
};

export type NarrationState = {
  active: boolean;
  playing: boolean;
  loop: boolean;
  speed: number;
  scope: NarrationScope;
  /** Number of steps currently visible (`0..=steps.length`). */
  step: number;
  steps: string[];
  areas: NarrationArea[];
  activeAreaIndex: number;
};

/**
 * Computes surviving object IDs in true creation order (`createdSeq` ascending).
 * Objects deleted or undone are absent from `objects` and therefore never appear.
 * Reordering z-order does NOT alter `createdSeq` and therefore does not alter playback order.
 */
export function survivingCreationOrder(
  objects: readonly BoardObject[],
  scope: NarrationScope,
  selectedIds: readonly string[],
  areas: readonly NarrationArea[],
  visibleText?: Map<string, TextLineBox[]>,
): string[] {
  const scene = objects.slice();
  let pool = scene.filter(o => o.type !== "tape");
  if (scope !== "all") {
    const picked = scope === "selection" ? new Set(selectedIds) : new Set(
      areas.flatMap(area => selectionIds(lasso(scene, boxCorners(area.box), scene, visibleText), scene)),
    );
    pool = pool.filter(o => picked.has(o.id));
  }
  pool.sort((a, b) => a.createdSeq - b.createdSeq || a.id.localeCompare(b.id));
  return pool.map(o => o.id);
}

const STEP_MS = 700;
const END_PAUSE_MS = 1500;

type Clock = {
  ids: string[];
  /** Completed objects plus the fraction of the current reveal. */
  position: number;
  pauseMs: number;
  pending?: string[];
};

function retain(clock: Clock, keep: (id: string) => boolean): void {
  let position = 0;
  clock.ids = clock.ids.filter((id, index) => {
    if (!keep(id)) return false;
    position += Math.max(0, Math.min(1, clock.position - index));
    return true;
  });
  clock.position = position;
}

export class NarrationSession {
  private state: NarrationState = {
    active: false, playing: false, loop: true, speed: 0.75,
    scope: "areas", step: 0, steps: [], areas: [], activeAreaIndex: 0,
  };
  private clocks = new Map<string, Clock>();
  private serial = 0;
  private visibleText = new Map<string, TextLineBox[]>();
  private order = new Map<string, number>();

  // Keep line measurements even while the projection hides the original text.
  setVisibleText(lines: Map<string, TextLineBox[]>): void {
    for (const [id, boxes] of lines) this.visibleText.set(id, boxes);
  }

  snapshot(): NarrationState {
    return {
      ...this.state,
      steps: this.state.steps.slice(),
      areas: this.state.areas.map(area => ({ ...area, box: { ...area.box } })),
    };
  }

  private syncSteps(): void {
    const ids = [...this.clocks.values()].flatMap(clock => clock.ids);
    this.state.steps = ids.sort((a, b) => this.order.get(a)! - this.order.get(b)! || a.localeCompare(b));
    if (!ids.length && ![...this.clocks.values()].some(c => c.pending?.length)) this.state.playing = false;
  }

  private finish(): NarrationState {
    this.state.step = 0;
    let complete = true;
    for (const clock of this.clocks.values()) {
      this.state.step += Math.ceil(clock.position);
      if (clock.position < clock.ids.length) complete = false;
    }
    if (complete && !this.state.loop) this.state.playing = false;
    return this.snapshot();
  }

  private rebuild(objects: readonly BoardObject[], selectedIds: readonly string[], preserve = false): NarrationState {
    this.order = new Map(objects.map(o => [o.id, o.createdSeq]));
    const { scope, areas } = this.state;
    const next = new Map<string, Clock>();
    const assigned = new Set<string>();
    // A group can span disjoint areas. Keep one owner for each reveal.
    for (const area of scope === "areas" ? areas : [null]) {
      const key = area?.id ?? scope;
      const ids = survivingCreationOrder(objects, scope, selectedIds, area ? [area] : [], this.visibleText)
        .filter(id => !assigned.has(id));
      for (const id of ids) assigned.add(id);
      const old = preserve && this.clocks.get(key);
      if (old) {
        // Drop erasures now without advancing the next object. Defer additions
        // and geometry-driven changes until this particular clock wraps.
        retain(old, id => this.order.has(id));
        old.pending = ids;
        next.set(key, old);
      } else {
        next.set(key, { ids, position: 0, pauseMs: 0 });
      }
    }
    // A newly placed area can claim an object moved out of an older one.
    const claimed = new Set([...next.values()].filter(c => !c.pending).flatMap(c => c.ids));
    if (claimed.size) {
      for (const clock of next.values()) {
        if (clock.pending) retain(clock, id => !claimed.has(id));
      }
    }
    this.clocks = next;
    this.syncSteps();
    return this.finish();
  }

  enter(objects: readonly BoardObject[], selectedIds: readonly string[]): NarrationState {
    this.state.active = true;
    this.state.areas = [];
    this.state.activeAreaIndex = 0;
    return this.setScope(selectedIds.length ? "selection" : "areas", objects, selectedIds);
  }

  exit(): NarrationState {
    this.visibleText.clear();
    this.state.active = false;
    return this.clearAreas([], []);
  }

  setScope(scope: NarrationScope, objects: readonly BoardObject[], selectedIds: readonly string[]): NarrationState {
    this.state.scope = scope;
    this.state.playing = this.state.active;
    return this.rebuild(objects, selectedIds);
  }

  addArea(box: Box, objects: readonly BoardObject[], _selectedIds: readonly string[] = []): NarrationState {
    return this.placeArea(`area-${++this.serial}`, box, objects);
  }

  updateArea(id: string, box: Box, objects: readonly BoardObject[]): NarrationState {
    if (!this.state.areas.some(area => area.id === id)) return this.snapshot();
    return this.placeArea(id, box, objects);
  }

  private placeArea(id: string, box: Box, objects: readonly BoardObject[]): NarrationState {
    const areas = this.state.areas.filter(area => area.id !== id);
    let { x, y, w, h } = box;
    // A larger bounding rectangle can reach areas skipped on an earlier pass.
    for (;;) {
      const index = areas.findIndex(({ box: b }) =>
        x < b.x + b.w && x + w > b.x && y < b.y + b.h && y + h > b.y);
      if (index < 0) break;
      const b = areas.splice(index, 1)[0].box;
      w = Math.max(x + w, b.x + b.w) - Math.min(x, b.x);
      h = Math.max(y + h, b.y + b.h) - Math.min(y, b.y);
      x = Math.min(x, b.x);
      y = Math.min(y, b.y);
    }
    this.clocks.delete(id);
    this.state.activeAreaIndex = areas.length;
    areas.push({ id, label: "", box: { x, y, w, h } });
    this.state.areas = areas.map((area, i) => ({ ...area, label: String(i + 1) }));
    this.state.scope = "areas";
    this.state.playing = this.state.active;
    return this.rebuild(objects, [], true);
  }

  removeArea(id: string, objects: readonly BoardObject[]): NarrationState {
    this.state.areas = this.state.areas.filter(area => area.id !== id)
      .map((area, i) => ({ ...area, label: String(i + 1) }));
    this.state.activeAreaIndex = Math.max(0, this.state.areas.length - 1);
    return this.state.scope === "areas" ? this.rebuild(objects, [], true) : this.snapshot();
  }

  clearAreas(objects: readonly BoardObject[], selectedIds: readonly string[]): NarrationState {
    this.state.areas = [];
    this.state.activeAreaIndex = 0;
    return this.rebuild(objects, selectedIds, true);
  }

  reconcile(objects: readonly BoardObject[], selectedIds: readonly string[]): NarrationState {
    return this.state.active ? this.rebuild(objects, selectedIds, true) : this.snapshot();
  }

  private rewind(clock: Clock): void {
    if (clock.pending) {
      // An edited object can change owners while its old clock is mid-cycle.
      if (clock.pending.length && this.clocks.size > 1) {
        const moving = new Set(clock.pending);
        for (const other of this.clocks.values()) {
          if (other !== clock) retain(other, id => !moving.has(id));
        }
      }
      clock.ids = clock.pending;
      clock.pending = undefined;
      this.syncSteps();
    }
    clock.position = clock.pauseMs = 0;
  }

  restart(): NarrationState {
    for (const clock of this.clocks.values()) this.rewind(clock);
    this.state.playing = this.state.active && this.state.steps.length > 0;
    return this.finish();
  }

  setPlaying(playing: boolean): NarrationState {
    if (playing && [...this.clocks.values()].every(c => c.position === c.ids.length && !c.pauseMs)) {
      return this.restart();
    }
    this.state.playing = playing && this.state.active && (this.state.steps.length > 0 ||
      [...this.clocks.values()].some(c => c.pending?.length));
    return this.snapshot();
  }

  setLoop(loop: boolean): NarrationState {
    this.state.loop = loop;
    return this.finish();
  }

  setSpeed(speed: number): NarrationState {
    if ([0.5, 0.75, 1, 1.5, 2].includes(speed)) this.state.speed = speed;
    return this.snapshot();
  }

  seek(step: number): NarrationState {
    const visible = new Set(this.state.steps.slice(0, Math.max(0, Math.round(step))));
    for (const clock of this.clocks.values()) {
      clock.position = clock.ids.filter(id => visible.has(id)).length;
      clock.pauseMs = 0;
    }
    return this.finish();
  }

  advance(delta = 1): NarrationState {
    const next = this.state.step + delta;
    const total = this.state.steps.length;
    if (this.state.loop && next > total) return this.seek(1);
    if (this.state.loop && next < 0) return this.seek(total);
    return this.seek(next);
  }

  tick(deltaMs: number): NarrationState {
    if (!this.state.playing || !Number.isFinite(deltaMs) || deltaMs <= 0) return this.snapshot();
    const stepMs = STEP_MS / this.state.speed;
    for (const clock of this.clocks.values()) {
      const remaining = (clock.ids.length - clock.position) * stepMs;
      if (deltaMs < remaining) {
        clock.position = Math.min(clock.ids.length, clock.position + deltaMs / stepMs);
        continue;
      }
      clock.position = clock.ids.length;
      if (!this.state.loop) continue;
      clock.pauseMs += deltaMs - remaining;
      if (clock.pauseMs >= END_PAUSE_MS) {
        const extra = clock.pauseMs - END_PAUSE_MS;
        this.rewind(clock);
        const duration = clock.ids.length * stepMs;
        const elapsed = extra % (duration + END_PAUSE_MS);
        clock.position = Math.min(clock.ids.length, elapsed / stepMs);
        clock.pauseMs = Math.max(0, elapsed - duration);
      }
    }
    return this.finish();
  }

  project(objects: readonly BoardObject[]): BoardObject[] {
    if (!this.state.active) return objects as BoardObject[];
    const progress = new Map<string, number>();
    for (const clock of this.clocks.values()) {
      clock.ids.forEach((id, index) => progress.set(id, clock.position - index));
    }
    const projected: BoardObject[] = [];
    for (const object of objects) {
      const fraction = progress.get(object.id) ?? 1;
      if (fraction >= 1) projected.push(object);
      else if (fraction > 0) projected.push({ ...object, narrationProgress: fraction });
    }
    return projected;
  }
}
