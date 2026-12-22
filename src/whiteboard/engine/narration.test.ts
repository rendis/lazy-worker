import test from "node:test";
import assert from "node:assert/strict";
import { NarrationSession, survivingCreationOrder } from "./narration";
import type { BoardObject, ShapeObject } from "./types";

const shape = (id: string, createdSeq: number, x: number, y = 0): ShapeObject => ({
  id,
  createdSeq,
  type: "shape",
  shape: "rect",
  x,
  y,
  w: 60,
  h: 40,
  angle: 0,
  color: "#222523",
  fill: "#222523",
  width: 2,
  filled: true,
  fillOpacity: 0.1,
  radius: 8,
  dash: "solid",
});

test("narration plays surviving objects strictly in creation order independent of z-order", () => {
  // Array z-order is [c, a, b], while creation order is a(1) -> b(2) -> c(5).
  const scene: BoardObject[] = [shape("c", 5, 200), shape("a", 1, 0), shape("b", 2, 100)];
  assert.deepEqual(survivingCreationOrder(scene, "all", [], []), ["a", "b", "c"]);

  const session = new NarrationSession();
  session.enter(scene, []);
  session.setScope("all", scene, []);
  session.advance(1);
  assert.deepEqual(session.project(scene).map(o => o.id), ["a"]);

  session.advance(1);
  assert.deepEqual(session.project(scene).map(o => o.id), ["a", "b"]);

  session.advance(1);
  // Original array stacking order is preserved for rendering while visibility follows createdSeq!
  assert.deepEqual(session.project(scene).map(o => o.id), ["c", "a", "b"]);
});

test("narration respects selection scope, loop boundaries, multi-area stepping, and live edits", () => {
  const scene: BoardObject[] = [shape("a", 1, 0), shape("b", 2, 100), shape("c", 3, 400)];
  const session = new NarrationSession();

  // Selection scope limits playback to selected objects in creation order.
  session.enter(scene, ["c", "a"]);
  assert.deepEqual(session.snapshot().steps, ["a", "c"]);

  // Without loop, advancing past the end stops at the boundary.
  session.setLoop(false);
  session.setPlaying(true);
  session.advance(1);
  session.advance(1); // step 2
  session.advance(1); // past end -> clamps to 2 and stops
  assert.equal(session.snapshot().step, 2);
  assert.equal(session.snapshot().playing, false);

  // With loop + areas, playback cycles across defined areas cleanly.
  session.addArea({ x: -10, y: -10, w: 180, h: 80 }, scene, []);
  session.addArea({ x: 380, y: -10, w: 100, h: 80 }, scene, []);
  session.setLoop(true);
  session.seek(3);
  session.advance(1);
  assert.equal(session.snapshot().step, 1);
  assert.equal(session.snapshot().activeAreaIndex, 1);

  // Live erasure removes deleted item without breaking step bounds.
  const afterErase = scene.filter(o => o.id !== "b");
  session.reconcile(afterErase, []);
  assert.deepEqual(session.snapshot().steps, ["a", "c"]);
  assert.ok(session.snapshot().step <= 2);
});

const area = (x: number, w = 90) => ({ x: x - 10, y: -10, w, h: 70 });

test("empty areas and selections leave the scene intact, tape never animates", () => {
  const scene: BoardObject[] = [shape("a", 1, 0), shape("b", 2, 60),
    { id: "t", type: "tape", createdSeq: 3, points: [[1, 1], [2, 2]], width: 1, color: "red" }];
  const session = new NarrationSession();
  const initial = session.enter(scene, []);
  assert.equal(initial.scope, "areas");
  assert.equal(initial.speed, 0.75);
  assert.equal(initial.loop, true);
  assert.deepEqual(session.project(scene), scene);
  assert.deepEqual(session.setScope("selection", scene, []).steps, []);
  assert.deepEqual(session.addArea(area(0), scene).steps, ["a"]);
  assert.deepEqual(session.project(scene), scene.slice(1));
  assert.deepEqual(session.setScope("all", scene, []).steps, ["a", "b"]);
  assert.equal(session.project(scene)[0], scene[2]);
  session.exit();
  assert.deepEqual(session.project(scene), scene);
});

test("independent area clocks pause for 1500 ms, merge transitively and restore objects on removal", () => {
  const scene = [shape("a", 1, 0), shape("b", 2, 100), shape("c", 3, 200), shape("d", 4, 400)];
  const session = new NarrationSession();
  session.setSpeed(1);
  session.enter(scene, []);
  session.addArea(area(0, 190), scene);
  const second = session.addArea(area(400), scene).areas[1];
  session.tick(2200);
  assert.deepEqual(session.project(scene).map(o => o.id), ["a", "b", "c"]);
  session.tick(350);
  assert.equal(session.project(scene)[3].narrationProgress, 0.5);
  session.addArea(area(200), scene);
  const merged = session.addArea(area(175, 40), scene);
  assert.equal(merged.areas.length, 2);
  assert.deepEqual(merged.areas[1].box, area(0, 290));
  assert.deepEqual(session.project(scene).map(o => o.id), ["d"]);
  assert.equal(session.project(scene)[0].narrationProgress, 0.5);
  session.removeArea(merged.areas[1].id, scene);
  assert.deepEqual(session.project(scene).slice(0, 3), scene.slice(0, 3));
  session.updateArea(second.id, area(0), scene);
  assert.deepEqual(session.project(scene), scene.slice(1));
  session.clearAreas(scene, []);
  assert.deepEqual(session.project(scene), scene);
});

test("edits persist, new strokes join next cycle, pause freezes and disabling loop finishes", () => {
  const scene = [shape("a", 1, 0), shape("b", 2, 100)];
  const session = new NarrationSession();
  session.setSpeed(1);
  session.enter(scene, []);
  session.setScope("all", scene, []);
  session.tick(350);
  const edited = [shape("a", 1, 55), shape("c", 3, 200)];
  session.reconcile(edited, []);
  assert.deepEqual(session.project(edited), [{ ...edited[0], narrationProgress: 0.5 }, edited[1]]);
  session.setPlaying(false);
  session.tick(5000);
  assert.deepEqual(session.snapshot().steps, ["a"]);
  session.setPlaying(true);
  assert.deepEqual(session.tick(1850).steps, ["a", "c"]);
  assert.deepEqual(session.project(edited), []);
  session.setLoop(false);
  assert.equal(session.tick(1399).playing, true);
  assert.equal(session.tick(1).playing, false);
  assert.deepEqual(session.project(edited), edited);
  session.restart();
  assert.deepEqual(session.project(edited), []);
  session.exit();
  assert.deepEqual(session.project(edited), edited);
});

test("five survivors of twenty retain their order after duplication, restacking and reopen", () => {
  const scene = Array.from({ length: 20 }, (_, i) => shape(String(i), i, i * 100));
  const survivors = scene.filter(o => o.createdSeq % 4 === 0).reverse();
  survivors.unshift({ ...survivors[0], id: "copy", createdSeq: 20 });
  const reopened = JSON.parse(JSON.stringify(survivors));
  assert.deepEqual(survivingCreationOrder(reopened, "all", [], []), ["0", "4", "8", "12", "16", "copy"]);
});

test("a newly drawn object survives deletion of the last participant and joins on wrap", () => {
  const session = new NarrationSession();
  const scene = [shape("a", 1, 0)];
  session.enter(scene, []);
  session.addArea(area(0), scene);
  const drawn = [shape("b", 2, 0)];
  session.reconcile(drawn, []);
  assert.deepEqual(session.project(drawn), drawn);
  assert.deepEqual(session.tick(1500).steps, ["b"]);
  assert.deepEqual(session.project(drawn), []);
});

test("changing areas on the next cycle keeps one owner per object", () => {
  const session = new NarrationSession();
  const scene = [shape("a", 1, 0), shape("b", 2, 100), shape("c", 3, 300)];
  session.setSpeed(1);
  session.enter(scene, []);
  session.addArea(area(0, 190), scene);
  session.addArea(area(300, 190), scene);
  session.reconcile([shape("a", 1, 400), ...scene.slice(1)], []);
  assert.deepEqual(session.tick(2200).steps, ["a", "b", "c"]);
  assert.deepEqual(session.project(scene), [scene[1]]);
});

test("a bounding rectangle merges an area missed by the first intersection pass", () => {
  const session = new NarrationSession();
  session.enter([], []);
  session.addArea({ x: 0, y: 0, w: 20, h: 20 }, []);
  session.addArea({ x: 0, y: 50, w: 100, h: 20 }, []);
  const state = session.addArea({ x: 80, y: 0, w: 20, h: 60 }, []);
  assert.deepEqual(state.areas.map(a => a.box), [{ x: 0, y: 0, w: 100, h: 70 }]);
});
