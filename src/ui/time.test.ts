import assert from "node:assert/strict";
import { test } from "node:test";
import {
  DURATION_WIDTH,
  MEETING_LENGTH_WIDTH,
  SESSION_WIDTH,
  age,
  formatClock,
  formatCountdown,
  formatDuration,
  formatLimit,
  formatMeetingLength,
  formatModified,
  formatLogMoment,
  formatMoment,
  formatRecent,
  formatSession,
  isToday,
} from "./time.ts";

test("formatSession handles zero, hours, days, weeks, and 100+ days within SESSION_WIDTH", () => {
  assert.equal(formatSession(0), "00:00:00");
  assert.equal(formatSession(-5), "00:00:00");
  assert.equal(formatSession(Number.NaN), "00:00:00");
  assert.equal(formatSession(14 * 60 + 43), "00:14:43");
  assert.equal(formatSession(86_400), "1d 00:00");
  assert.equal(formatSession(35 * 86_400 + 2 * 3_600), "35d 02:00");
  assert.equal(formatSession(99 * 86_400 + 23 * 3_600 + 59 * 60), "99d 23:59");
  assert.equal(formatSession(99 * 86_400 + 23 * 3_600 + 59 * 60).length, SESSION_WIDTH);
  assert.equal(formatSession(100 * 86_400), "100d");
  assert.equal(formatSession(412 * 86_400 + 500), "412d");
});

test("formatCountdown rounds up and clamps negatives to zero", () => {
  assert.equal(formatCountdown(-10), "00:00");
  assert.equal(formatCountdown(0), "00:00");
  assert.equal(formatCountdown(0.1), "00:01");
  assert.equal(formatCountdown(522), "08:42");
  assert.equal(formatCountdown(600), "10:00");
});

test("age selects the largest whole unit", () => {
  assert.deepEqual(age(0), { value: 0, unit: "seconds" });
  assert.deepEqual(age(59), { value: 59, unit: "seconds" });
  assert.deepEqual(age(60), { value: 1, unit: "minutes" });
  assert.deepEqual(age(3_600), { value: 1, unit: "hours" });
  assert.deepEqual(age(90_000), { value: 1, unit: "days" });
});

test("formatDuration, formatLimit, and formatMeetingLength stay bounded and accurate", () => {
  assert.equal(formatDuration(12), "12 s");
  assert.equal(formatDuration(245), "4 min 05 s");
  assert.equal(formatDuration(3_599), "59 min 59 s");
  assert.ok(formatDuration(3_599).length <= DURATION_WIDTH);
  assert.equal(formatDuration(3_900), "1 h 05 min");
  assert.equal(formatDuration(100 * 3_600 + 600), "100 h");

  assert.equal(formatLimit(30), "30 s");
  assert.equal(formatLimit(300), "5 min");
  assert.equal(formatLimit(3_600), "1 h");
  assert.equal(formatLimit(90), "90 s");

  assert.equal(formatMeetingLength(0), "1 min");
  assert.equal(formatMeetingLength(2_700), "45 min");
  assert.equal(formatMeetingLength(3_900), "1 h 05 min");
  assert.ok(formatMeetingLength(23 * 3_600 + 59 * 60).length <= MEETING_LENGTH_WIDTH);
});

test("calendar helpers distinguish today, yesterday, and older dates deterministically", () => {
  const now = new Date(2026, 10, 15, 14, 30, 0);
  const todayEpoch = Math.floor(new Date(2026, 10, 15, 9, 15, 0).getTime() / 1000);
  const yesterdayEpoch = Math.floor(new Date(2026, 10, 14, 9, 15, 0).getTime() / 1000);
  const lastYearEpoch = Math.floor(new Date(2025, 10, 14, 9, 15, 0).getTime() / 1000);

  assert.equal(isToday(todayEpoch, now), true);
  assert.equal(isToday(yesterdayEpoch, now), false);

  const words = { today: "Today · {time}", yesterday: "Yesterday · {time}" };
  assert.ok(formatRecent(todayEpoch, "en-GB", words, now).startsWith("Today · "));
  assert.ok(formatRecent(yesterdayEpoch, "en-GB", words, now).startsWith("Yesterday · "));
  assert.ok(!formatRecent(lastYearEpoch, "en-GB", words, now).startsWith("Yesterday"));

  assert.ok(!formatMoment(todayEpoch, "en-GB", now).includes("/"));
  assert.ok(formatMoment(yesterdayEpoch, "en-GB", now).includes("/"));
  assert.equal(formatLogMoment(todayEpoch, "en-GB", now), "09:15:00");
  assert.ok(formatLogMoment(yesterdayEpoch, "en-GB", now).includes("/"));
  assert.ok(!formatClock(todayEpoch, "en-GB", now).includes("/"));
  assert.ok(formatClock(yesterdayEpoch, "en-GB", now).includes("/"));
  assert.ok(formatModified(lastYearEpoch, "en-GB", now).includes("2025"));
});
