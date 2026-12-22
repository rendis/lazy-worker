import assert from "node:assert/strict";
import { test } from "node:test";
import type { MeetingsSettings } from "../bridge/desktop";
import { repeatWhile, workingRoles } from "./meeting-roles.ts";

const model = { engine: { kind: "plan", plan: "chatgpt", model: null }, effort: null };
const none = { engine: { kind: "unset" }, effort: null };
const settings = (over: object) =>
  ({ formatEnabled: true, summariesEnabled: true, sharedScreens: false, format: model, summary: model, slides: none, ...over }) as unknown as MeetingsSettings;

test("only a job that is on and has a model is tested", () => {
  assert.deepEqual(workingRoles(settings({})), ["summary", "format"]);
  assert.deepEqual(workingRoles(settings({ summariesEnabled: false })), ["format"]);
  assert.deepEqual(workingRoles(settings({ summary: none })), ["format"]);
  assert.deepEqual(workingRoles(settings({ sharedScreens: true, slides: model, formatEnabled: false })), ["summary", "slides"]);
  assert.deepEqual(workingRoles(settings({ summary: none, format: none, sharedScreens: true })), []);
});

test("a look repeats only while it is wanted, and at once after a long pause", context => {
  context.mock.timers.enable({ apis: ["setTimeout", "Date"] });
  let wanted = false;
  let looks = 0;
  const update = repeatWhile(() => wanted, 30_000, () => { looks += 1; });
  update();
  context.mock.timers.tick(120_000);
  assert.equal(looks, 0, "hidden, nothing is read");

  wanted = true;
  update();
  context.mock.timers.tick(0);
  assert.equal(looks, 1, "what was read long ago is read again at once");
  update();
  update();
  context.mock.timers.tick(29_999);
  assert.equal(looks, 1);
  context.mock.timers.tick(1);
  assert.equal(looks, 2, "many draws start one wait");

  wanted = false;
  update();
  context.mock.timers.tick(120_000);
  assert.equal(looks, 2);
});
