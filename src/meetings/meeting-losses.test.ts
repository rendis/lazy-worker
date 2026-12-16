import assert from "node:assert/strict";
import test from "node:test";
import { gapsOf, lostMs, worthNote } from "./meeting-losses.ts";

const loss = (startMs: number, endMs: number, reason = "capture") => ({ startMs, endMs, reason }) as never;

test("a span of zero length is no gap and the same time is counted once", () => {
  assert.deepEqual(gapsOf([loss(5, 5)]), []);
  assert.equal(lostMs([loss(0, 10_000), loss(5_000, 12_000), loss(40_000, 41_000)]), 13_000);
});

test("the note shows for more than 30 seconds or 5 percent, or for a failure of unknown extent", () => {
  assert.equal(worthNote([loss(0, 0)], 3600), false);
  assert.equal(worthNote([loss(0, 20_000)], 3600), false);
  assert.equal(worthNote([loss(0, 31_000)], 3600), true);
  assert.equal(worthNote([loss(0, 20_000)], 200), true);
  assert.equal(worthNote([loss(0, 0, "model")], 3600), true);
});
