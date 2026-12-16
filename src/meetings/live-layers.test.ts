import assert from "node:assert/strict";
import { test } from "node:test";

// The model sits in a file that draws with the DOM; its modules only need a window to load.
Object.assign(globalThis, { window: { matchMedia: () => ({ matches: false, addEventListener() {}, removeEventListener() {} }) } });
const { LiveModel } = await import("./meeting-live.ts");

const line = (id: number, startMs: number, text: string, speaker: string | null = "v1") => ({ id, startMs, endMs: startMs + 4000, speaker, text });

test("the final text of a chunk takes the place of its provisional text, and the rest of the chunk fades in", () => {
  const model = new LiveModel();
  model.meeting = "m";
  model.transcript({ kind: "segments", meeting: "m", segments: [line(1, 0, "Hola a todos.")] });
  model.transcript({ kind: "partial", meeting: "m", channel: "others", speaker: "v1", text: "empezamos con el plan el lanzamiento es el quince", sinceMs: 12_000 });
  const before = model.lines();
  const provisional = before.find(segment => segment.layer === "partial")!;
  assert.ok(provisional.slot !== undefined && provisional.slot < 0);
  // The chunk ends: three final lines, the first near where the provisional text started.
  model.transcript({ kind: "segments", meeting: "m", segments: [line(2, 12_300, "Empezamos con el plan."), line(3, 17_000, "El lanzamiento es el quince."), line(4, 22_000, "De enero.")] });
  const after = model.lines();
  assert.equal(after.filter(segment => segment.layer === "partial").length, 0, "no provisional text is left");
  const heir = after.find(segment => segment.id === 2)!;
  assert.equal(heir.slot, provisional.slot, "the first final line keeps the place on screen of the provisional text");
  assert.deepEqual(after.filter(segment => segment.fade).map(segment => segment.id), [3, 4]);
  assert.equal(after.find(segment => segment.id === 1)!.fade, undefined, "a line from before the chunk does not fade");
});

test("the end-of-meeting pass replaces every line, drops what went, and keeps formatting only for unchanged words", () => {
  const model = new LiveModel();
  model.meeting = "m";
  model.transcript({ kind: "segments", meeting: "m", segments: [line(1, 0, "hola a todos"), line(2, 5000, "el lanzamiento"), line(3, 9000, "es el quince")] });
  model.transcript({ kind: "formatted", meeting: "m", lines: [{ id: 1, text: "Hola a todos." }, { id: 2, text: "El lanzamiento" }] });
  model.markLine(3, true);
  model.transcript({ kind: "partial", meeting: "m", channel: "you", speaker: "you", text: "y yo", sinceMs: 14_000 });
  model.transcript({ kind: "replaced", meeting: "m", segments: [line(1, 0, "hola a todos"), line(2, 5000, "el lanzamiento es el quince de enero")] });
  const lines = model.lines();
  assert.deepEqual(lines.map(segment => [segment.id, segment.text, segment.layer]), [
    [1, "Hola a todos.", "formatted"],
    [2, "el lanzamiento es el quince de enero", "final"],
  ]);
  assert.equal(model.marked.has(3), false, "a mark on a line that went does not stay on screen");
});
