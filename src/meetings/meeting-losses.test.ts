import assert from "node:assert/strict";
import test from "node:test";
import { gapsOf } from "./meeting-losses.ts";

const loss = (startMs: number, endMs: number, reason = "capture") => ({ startMs, endMs, reason }) as never;

test("a span of zero length is no gap and the gaps come in order", () => {
  assert.deepEqual(gapsOf([loss(5, 5)]), []);
  assert.deepEqual(gapsOf([loss(40_000, 41_000), loss(0, 10_000)]).map(gap => (gap as { startMs: number }).startMs), [0, 40_000]);
});
