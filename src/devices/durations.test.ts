import assert from "node:assert/strict";
import { test } from "node:test";
import { durationKinds, kindOf, minutesFor } from "./durations.ts";

const at = (hours: number, minutes = 0): Date => new Date(2026, 11, 17, hours, minutes, 0, 0);
const seconds = (date: Date): number => Math.floor(date.getTime() / 1000);

test("each duration grants the minutes up to its end, and no limit grants none", () => {
  assert.equal(minutesFor("hour", at(10, 42)), 60);
  assert.equal(minutesFor("off", at(10, 42)), null);
  // For today ends at 23:59 of the same day.
  assert.equal(minutesFor("today", at(10, 42)), 13 * 60 + 17);
  assert.equal(minutesFor("today", at(23, 59)), 1);
  // Until a full hour: 18:00 while it is at least 90 minutes away, then two hours on, never past 22:00.
  assert.equal(minutesFor("at", at(10, 42)), 7 * 60 + 18);
  assert.equal(minutesFor("at", at(17, 10)), 2 * 60 - 10);
  assert.equal(minutesFor("at", at(20, 59)), 61);
  assert.equal(minutesFor("at", at(21, 30)), undefined);
});

test("the menu leaves out a full hour that today no longer has", () => {
  assert.deepEqual(durationKinds(at(10, 42)), ["hour", "today", "at", "off"]);
  assert.deepEqual(durationKinds(at(22, 15)), ["hour", "today", "off"]);
});

test("an end reads as the duration that gave it", () => {
  assert.equal(kindOf("untilOff"), "off");
  const now = new Date();
  const endOfDay = new Date(now);
  endOfDay.setHours(23, 59, 20, 0);
  assert.equal(kindOf(seconds(endOfDay)), "today");
  const evening = new Date(now);
  evening.setHours(23, 0, 0, 0);
  assert.equal(kindOf(seconds(evening)), "at");
});
