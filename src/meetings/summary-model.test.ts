import assert from "node:assert/strict";
import { test } from "node:test";

// The model sits in a file that draws with the DOM; its modules only need a window to load.
Object.assign(globalThis, { window: { matchMedia: () => ({ matches: false, addEventListener() {}, removeEventListener() {} }) } });
const { LiveModel } = await import("./meeting-live.ts");

const state = (pass: "format" | "running" | "final", value: "queued" | "working" | "done" | "current" | "failed", code: string | null = null) =>
  ({ kind: "state", meeting: "m", pass, state: value, code }) as const;

test("a press shows as queued at once, the pass takes over, and a failure keeps its reason with the retry", () => {
  const model = new LiveModel();
  model.meeting = "m";
  model.queue();
  assert.equal(model.queued, true);
  model.summaryEvent(state("running", "working"));
  assert.deepEqual([model.queued, model.working.running], [false, true]);
  model.summaryEvent(state("running", "failed", "meetingsLocalMissing"));
  assert.deepEqual([model.queued, model.working.running, model.summaryFailed, model.summaryCode], [false, false, true, "meetingsLocalMissing"]);
  model.queue();
  assert.deepEqual([model.queued, model.summaryFailed], [true, false], "the press clears the old failure");
  model.summaryEvent(state("running", "current"));
  assert.deepEqual([model.queued, model.upToDate, model.summaryFailed], [false, true, false]);
  model.summaryEvent(state("running", "done"));
  assert.equal(model.upToDate, false);
});

test("a press that the app never answers goes back, and the text correction that fails never stays working", () => {
  const model = new LiveModel();
  model.meeting = "m";
  model.queue();
  model.unqueue();
  assert.equal(model.queued, false);
  model.summaryEvent(state("format", "working"));
  assert.equal(model.working.format, true);
  model.summaryEvent(state("format", "failed", "meetingsLocalMissing"));
  assert.deepEqual([model.working.format, model.formatCode], [false, "meetingsLocalMissing"]);
  model.summaryEvent(state("format", "done"));
  assert.equal(model.formatCode, null);
});
