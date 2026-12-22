import { toolSize } from "./tool-size";
import test from "node:test";
import { defaultBoardPaper, mergeControlChanges } from "./preferences";
import assert from "node:assert/strict";
import { inkOutline, recognize } from "./brush";
import { codeLanguage, codeLines, detectLanguage, formatJSON, shiftMarks, toggleLines } from "./code";
import { contextActions } from "./context-menu";
import { contrast, displayStyle } from "./contrast";
import { CURATED_EMOJIS, emojis } from "./emoji";
import { anchor, arrowHeads, elbowVertices, resizeViewport, route } from "./geometry";
import { openSpot, position } from "./placement";
import { bounds, canErase, erase, fitDisplayMarks, groupCommand, hit, lasso, selectionIds, transform } from "./selection";
import { BUILTIN_STICKERS, STICKER_PREFIX, lookupSticker } from "./stickers";
import type { ArrowObject, BoardObject, InkObject, ShapeObject } from "./types";

test("floating boards reopen centered at the saved zoom, including legacy documents", () => {
  const v = { x: 60, y: -40, zoom: 1.75 };
  const expanded = resizeViewport(v, [1534, 588], [2560, 1050]);
  assert.deepEqual(expanded, { x: 573, y: 191, zoom: 1.75 });
  assert.deepEqual(resizeViewport(expanded, [2560, 1050], [1534, 588]), v);
  assert.equal(resizeViewport(v, undefined, [2560, 1050]), v);
  assert.equal(resizeViewport(v, [0, 588], [2560, 1050]), v);
});

const rectShape = (id: string, seq: number, x: number, y: number, w = 120, h = 80): ShapeObject => ({
  id,
  createdSeq: seq,
  type: "shape",
  shape: "rect",
  x,
  y,
  w,
  h,
  angle: 0,
  color: "#222523",
  fill: "#222523",
  width: 2,
  filled: true,
  fillOpacity: 0.1,
  radius: 9,
  dash: "solid",
});

const penStroke = (id: string, seq: number, points: [number, number][]): InkObject => ({
  id,
  createdSeq: seq,
  type: "pen",
  points,
  color: "#d52e36",
  width: 3,
});

test("geometry: orthogonal and curved connectors stay anchored and avoid entering shapes", () => {
  const a = rectShape("a", 1, 0, 0, 120, 80);
  const b = rectShape("b", 2, -200, 180, 120, 80);
  const start = anchor([120, 40], [a, b], 10);
  const end = anchor([-80, 220], [a, b], 10);
  assert.ok(start && end);
  assert.equal(start.id, "a");
  assert.equal(end.id, "b");

  for (const path of ["elbow", "curve", "straight"] as const) {
    const arrow: ArrowObject = {
      id: "arr",
      createdSeq: 3,
      type: "arrow",
      path,
      points: [[120, 40], [-80, 220]],
      color: "#222523",
      width: 2,
      headStart: "filled",
      headEnd: "open",
      radius: 12,
      dash: "solid",
      start,
      end,
    };
    const pts = route(arrow, [a, b, arrow]);
    assert.ok(pts.length >= 2);
    // A playback frame can reveal the connector before either moved target.
    const moved = [{ ...a, y: 360 }, { ...b, y: 540 }, arrow];
    const startAfterMove = route(arrow, moved)[0];
    assert.equal(hit([arrow], startAfterMove, 1), null);
    assert.equal(hit([arrow], startAfterMove, 1, moved), arrow);
    assert.equal(hit([arrow], [60, 400], 1, moved), null);
    const heads = arrowHeads(arrow, [a, b, arrow], pts);
    assert.equal(heads.length, 2);
    if (path === "elbow") {
      const verts = elbowVertices(arrow, [a, b, arrow]);
      assert.ok(verts.length >= 2);
    }
  }
});

test("brush: graphite pencil keeps full tail on sparse samples and recognizes closed shapes", () => {
  const sparse: [number, number, number, number][] = [
    [0, 0, 0, 0],
    [200, 0, 0, 16],
    [400, 0, 0, 32],
  ];
  const d = inkOutline(sparse, 2, { type: "pencil" });
  assert.ok(d.startsWith("M") && d.endsWith("Z"));
  // Verify the outline reaches near the final x = 400 coordinate.
  const xs = [...d.matchAll(/(\d+(?:\.\d+)?)\s+-?\d+(?:\.\d+)?/g)].map(m => Number(m[1]));
  assert.ok(Math.max(...xs) >= 398, `expected pencil tail near 400, got ${Math.max(...xs)}`);

  const square: [number, number][] = [];
  for (let i = 0; i <= 16; i++) square.push([i * 10, 0]);
  for (let i = 1; i <= 16; i++) square.push([160, i * 10]);
  for (let i = 1; i <= 16; i++) square.push([160 - i * 10, 160]);
  for (let i = 1; i <= 16; i++) square.push([0, 160 - i * 10]);
  assert.equal(recognize(square), "rect");
});

test("selection: partial erase splits stroke with fresh seq on tail; whole stroke removes cleanly; protected items survive", () => {
  let seq = 10;
  const stroke = penStroke("s1", 1, [[0, 0], [100, 0], [200, 0]]);
  const shape = rectShape("box", 2, 50, -30, 60, 60);
  assert.equal(canErase(stroke), true);
  assert.equal(canErase(shape), false);

  const partial = erase([stroke, shape], [[100, -20], [100, 20]], 12, true, () => ++seq);
  assert.equal(partial.length, 3); // 2 stroke halves + protected shape
  assert.equal(partial[0].id, "s1");
  assert.equal(partial[0].createdSeq, 1);
  assert.notEqual(partial[1].id, "s1");
  assert.equal(partial[1].createdSeq, 11);
  assert.equal(partial[2].id, "box");

  const whole = erase([stroke, shape], [[100, -20], [100, 20]], 12, false);
  assert.deepEqual(whole.map(o => o.id), ["box"]);
});

test("selection: rectangular and freeform lasso enclose selectively, flat groups preserve createdSeq across transforms", () => {
  const s1 = penStroke("s1", 1, [[10, 10], [40, 10]]);
  const s2 = penStroke("s2", 2, [[10, 50], [40, 50]]);
  const picked = lasso([s1, s2], [[0, 0], [50, 0], [50, 25], [0, 25]]);
  assert.deepEqual(picked.map(o => o.id), ["s1"]);

  const grouped: BoardObject[] = [
    { ...s1, groupId: "g1" },
    { ...s2, groupId: "g1" },
  ];
  assert.equal(groupCommand(grouped), "ungroup");
  assert.deepEqual(selectionIds([grouped[0]], grouped), ["s1", "s2"]);

  const b = bounds(grouped)!;
  const moved = transform(grouped, b, { ...b, x: b.x + 100, y: b.y + 50 });
  assert.equal(moved[0].createdSeq, 1);
  assert.equal(moved[1].createdSeq, 2);
  assert.ok(hit(moved, [120, 60], 5));
});

test("code: detects Go/Python/Java/JS/TS/Shell/JSON, formats JSON preserving marks, ignores plain prose", () => {
  assert.equal(detectLanguage('{"b":1,"a":[2,3]}'), "JSON");
  assert.equal(detectLanguage("package main\nfunc main() { fmt.Println(1) }"), "Go");
  assert.equal(detectLanguage("def greet(name):\n    print(name)"), "Python");
  assert.equal(detectLanguage("public class App { System.out.println(1); }"), "Java");
  assert.equal(detectLanguage("const x = () => console.log(1)"), "JavaScript");
  assert.equal(detectLanguage("#!/usr/bin/env bash\necho hi"), "Shell");
  assert.equal(detectLanguage("Just an ordinary sentence about lunch."), "");
  assert.equal(codeLanguage({ language: "auto", text: '{"k":1}' }), "JSON");
  assert.ok(codeLines('{"k":1}', "JSON")[0].length >= 3);

  const formatted = formatJSON('{"a":1,"b":2}', [0]);
  assert.ok(formatted.text.includes("\n"));
  assert.ok(formatted.marks.length > 0);
  assert.deepEqual(toggleLines("a\nb\nc", [], 2, 3), [1]);
  assert.deepEqual(shiftMarks("a\nb", "a\nx\nb", [1]), [2]);
});

test("contrast, placement, emoji, stickers, and context menu invariants", () => {
  const darkOnDark = displayStyle(rectShape("d", 1, 0, 0), "#3b3b3b");
  assert.ok(contrast(darkOnDark.color, "#3b3b3b") >= 2);
  const unchangedScreen = displayStyle(rectShape("d", 1, 0, 0), null);
  assert.equal(unchangedScreen.color, "#222523");

  const [px, py] = position({ x: 0, y: 0, width: 800, height: 600 }, 200, 44, [{ x: 300, y: 250, width: 200, height: 100 }], {
    x: 300,
    y: 250,
    width: 200,
    height: 100,
  });
  assert.ok(px >= 8 && py >= 8);

  assert.equal(new Set(CURATED_EMOJIS).size, CURATED_EMOJIS.length);
  for (const glyph of CURATED_EMOJIS) assert.deepEqual(emojis(glyph), [glyph]);
  for (const glyph of ["👩‍💻", "🧑🏽‍🚀", "💬", "📈"]) assert.ok(CURATED_EMOJIS.includes(glyph));
  assert.deepEqual(emojis("🔥 ✨"), ["🔥", "✨"]);
  assert.deepEqual(emojis("hello world"), []);
  assert.ok(BUILTIN_STICKERS.length >= 20);
  assert.ok(lookupSticker(`${STICKER_PREFIX}idea`));
  assert.deepEqual(contextActions([]), [["paste"]]);
  assert.ok(contextActions([rectShape("a", 1, 0, 0)]).flat().includes("label"));
});

test("a panel opens on the side that its own bars leave free", () => {
  const swatches = { x: 400, width: 200, height: 40 };
  const main = { x: 100, y: 51, width: 900, height: 46 };
  const options = { x: 350, y: 105, width: 300, height: 46 };
  // The options under the main bar: their panel goes down, though it would fit over the main bar.
  assert.deepEqual(openSpot(options, swatches, 640, [main, options]), { ...openSpot(options, swatches, 640, [main]), y: 159 });
  // The same at the foot of the screen goes up.
  assert.equal(openSpot({ ...options, y: 526 }, swatches, 640, [{ ...main, y: 580 }])?.y, 478);
  // A panel of the main bar jumps over the options, and a bar out of its way changes nothing.
  assert.equal(openSpot(main, { ...swatches, height: 300 }, 640, [main, options])?.y, 159);
  assert.equal(openSpot(main, swatches, 640, [{ ...options, x: 700 }])?.y, 105);
  // It leaves the selection in sight while there is room, and covers it before leaving its strip.
  const strip = { x: 350, y: 200, width: 300, height: 46 };
  const behind = { x: 300, y: 282, width: 400, height: 100 };
  assert.equal(openSpot(strip, swatches, 640, [], { behind })?.y, 152);
  assert.equal(openSpot({ ...strip, y: 8 }, swatches, 640, [], { behind: { ...behind, y: 70 } })?.y, 62);
  // The menu of a point goes down while it fits there.
  const point = { x: 390, y: 400, width: 0, height: 0 };
  assert.equal(openSpot(point, { ...swatches, height: 150 }, 640, [], { down: true })?.y, 408);
  assert.equal(openSpot({ ...point, y: 560 }, { ...swatches, height: 150 }, 640, [], { down: true })?.y, 402);
  assert.equal(openSpot({ x: 0, y: 100, width: 400, height: 46 }, { ...swatches, x: 0, height: 300 }, 240, []), null);
});

test("autosave drains new edits once when navigation and a timer overlap", async () => {
  const { Autosave } = await import("../autosave");
  const saved: string[] = [];
  let release!: () => void;
  const first = new Promise<void>(resolve => { release = resolve; });
  const queue = new Autosave<string>(async value => {
    if (value === "first") await first;
    saved.push(value);
  });
  queue.queue("first");
  const timer = queue.flush();
  queue.queue("draft");
  const close = queue.flush();
  queue.queue("final");
  release();
  await Promise.all([timer, close]);
  assert.deepEqual(saved, ["first", "final"]);
});

test("quitting drains a late canvas edit even after its queue finished before the title", async () => {
  const { Autosave } = await import("../autosave");
  const saved: string[] = [];
  const document = new Autosave<string>(async value => { saved.push(value); });
  const title = new Autosave<string>(async value => {
    saved.push(value);
    document.queue("last stroke");
  });
  title.queue("renamed");
  await Autosave.drain(document, title);
  assert.deepEqual(saved, ["renamed", "last stroke"]);
});

test("failed autosave blocks navigation and retries the newest snapshot", async () => {
  const { Autosave } = await import("../autosave");
  const saved: string[] = [];
  const queue = new Autosave<string>(async value => {
    if (value === "draft") throw new Error("disk full");
    saved.push(value);
  });
  queue.queue("draft");
  const closing = queue.flush();
  queue.queue("final");
  await assert.rejects(closing, /disk full/);
  await queue.flush();
  assert.deepEqual(saved, ["final"]);
});

test("handwriting review is only offered for editable ink with a local recognition hook", () => {
  const ink = penStroke("a", 1, [[0, 0], [25, 25]]);
  const available = (...items: BoardObject[]) => contextActions(items, true).flat().includes("transcribe");
  assert.ok(available(ink, { ...ink, id: "b", type: "pencil" }));
  assert.ok(!contextActions([ink]).flat().includes("transcribe"));
  assert.ok(!available({ ...ink, locked: true }));
  assert.ok(!available({ ...ink, points: [] }));
  assert.ok(!available(ink, rectShape("b", 2, 0, 0)));
  assert.ok(!available({ ...ink, type: "highlight" }));
});

test("moving a disconnected display preserves locked groups, layer order, creation order and pressure", () => {
  const box = { ...rectShape("shape", 8, 100, 40), locked: true, groupId: "g", size: 24 };
  const ink = { ...penStroke("pen", 3, [[0, 0], [1920, 1080]]), groupId: "g" };
  ink.points[0] = [0, 0, 0.7];
  let seq = 31;
  const [a, b] = fitDisplayMarks([box, ink], { scale: 0.5, offsetX: 20, offsetY: 40 }, () => seq++);
  assert.ok(a.type === "shape" && b.type === "pen");
  assert.deepEqual([a.x, a.y, a.w, a.h, a.size, a.width], [70, 60, 60, 40, 12, 1]);
  assert.deepEqual(b.points, [[20, 40, 0.7], [980, 580]]);
  assert.deepEqual([a.createdSeq, b.createdSeq, a.locked, a.groupId, b.groupId], [32, 31, true, "g", "g"]);
  assert.deepEqual([box.x, box.y, box.size, ink.points[0]], [100, 40, 24, [0, 0, 0.7]]);
});

test("control changes preserve independent choices from a parked board and another display", () => {
  const previous = {
    styles: { pen: { color: "#ff0000", width: 1 }, arrow: { radius: 5 } },
    recent: ["#ff0000"],
    pins: { pen: ["#ff0000"] },
    prefs: { hold: false },
  };
  const latest = {
    ...previous,
    styles: { pen: { color: "#0000ff", width: 1 }, arrow: { radius: 9 } },
    recent: ["#0000ff", "#ff0000"],
    pins: { pen: ["#0000ff"] },
    prefs: { hold: true },
  };
  const next = {
    ...previous,
    styles: { ...previous.styles, pen: { color: "#ff0000", width: 3 } },
    recent: ["#00ff00", "#ff0000"],
  };
  assert.deepEqual(mergeControlChanges(latest, previous, next), {
    ...latest,
    styles: { pen: { color: "#0000ff", width: 3 }, arrow: { radius: 9 } },
    recent: ["#00ff00", "#0000ff", "#ff0000"],
  });
});

test("new boards accept only valid saved paper defaults", () => {
  const paper = { pattern: "grid", color: "#1122ff" } as const;
  assert.deepEqual(defaultBoardPaper({ paper }), paper);
  assert.equal(defaultBoardPaper({ paper: { pattern: "dots", color: "red" } }), undefined);
  assert.equal(defaultBoardPaper({}), undefined);
});

test("size shortcuts reach both panel limits and can immediately reverse direction", () => {
  for (const [tool, min, max] of [
    ["pen", 0.2, 80], ["pencil", 0.2, 80], ["highlight", 0.2, 80], ["tape", 0.2, 80],
    ["focus", 40, 400], ["eraser", 2, 100],
    ["shape", (0.05 * 96) / 25.4, (10 * 96) / 25.4], ["arrow", (0.05 * 96) / 25.4, (10 * 96) / 25.4],
  ] as const) {
    let value = max;
    for (let i = 0; i < 40; i++) value = toolSize(tool, value, "[").pixels;
    assert.equal(value, min, tool);
    assert.ok(toolSize(tool, min, "]").pixels > min, tool);
    for (let i = 0; i < 40; i++) value = toolSize(tool, value, "]").pixels;
    assert.equal(value, max, tool);
    assert.ok(toolSize(tool, max, "[").pixels < max, tool);
  }
});

test("legacy out-of-panel control choices are clamped without changing valid presets", () => {
  assert.equal(toolSize("pen", 400).pixels, 80);
  assert.equal(toolSize("focus", 0.25).pixels, 40);
  assert.equal(toolSize("arrow", 1.7).pixels, 1.7);
  assert.equal(toolSize("shape", 400, "]").label, "10 mm");
});
