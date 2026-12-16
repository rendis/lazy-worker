import assert from "node:assert/strict";
import { test } from "node:test";
import { indicatorOf, summaryButtonOf, type Work } from "./float-state.ts";

const none: Work = { failed: false, summarizing: false, correcting: false, queued: false };

test("the bar shows one indicator: a failure, then the summary, then the correction, then the wait", () => {
  assert.equal(indicatorOf(none), null);
  assert.equal(indicatorOf({ ...none, queued: true }), "queued");
  assert.equal(indicatorOf({ ...none, queued: true, correcting: true }), "fixing");
  assert.equal(indicatorOf({ ...none, queued: true, correcting: true, summarizing: true }), "working");
  assert.equal(indicatorOf({ failed: true, summarizing: false, correcting: false, queued: true }), "failed");
});

test("a failure stays on top until the work that retries it clears it", () => {
  assert.equal(indicatorOf({ ...none, failed: true, summarizing: true }), "failed");
  assert.equal(indicatorOf({ ...none, failed: true, correcting: true }), "failed");
  assert.equal(indicatorOf({ ...none, summarizing: true }), "working");
});

test("the summary button has five states and the work that runs wins", () => {
  const idle = { summarizing: false, queued: false, failed: false, current: false };
  assert.equal(summaryButtonOf(idle), "idle");
  assert.equal(summaryButtonOf({ ...idle, current: true }), "current");
  assert.equal(summaryButtonOf({ ...idle, failed: true, current: true }), "failed");
  assert.equal(summaryButtonOf({ ...idle, queued: true, failed: true }), "queued");
  assert.equal(summaryButtonOf({ ...idle, summarizing: true, queued: true, failed: true }), "working");
});
