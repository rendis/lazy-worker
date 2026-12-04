import assert from "node:assert/strict";
import { test } from "node:test";
import { compareRelease, isNews, runningBeta } from "./versions.ts";

test("a beta counts as the release it leads to", () => {
  assert.equal(compareRelease("1.1.0-beta.2", "1.1.0"), 0);
  assert.ok(compareRelease("1.1.0-beta.1", "1.0.0") > 0);
  assert.ok(compareRelease("1.0.0", "1.1.0-beta.1") < 0);
});

test("an update shows every entry after the one seen, up to the running one", () => {
  assert.ok(isNews("1.1.0", "1.0.0", "1.1.0"));
  assert.ok(!isNews("1.0.0", "1.0.0", "1.1.0"));
  assert.ok(!isNews("1.2.0", "1.0.0", "1.1.0"));
});

test("a first launch shows only the running entry", () => {
  assert.ok(isNews("1.0.0", null, "1.0.0"));
  assert.ok(!isNews("0.9.0", null, "1.0.0"));
});

test("each new beta shows the entry of its release again, and a restart of the same one does not", () => {
  assert.ok(isNews("1.1.0", "1.0.0", "1.1.0-beta.1"));
  assert.ok(isNews("1.1.0", "1.1.0-beta.1", "1.1.0-beta.2"));
  assert.ok(isNews("1.1.0", "1.1.0-beta.2", "1.1.0"));
  assert.ok(!isNews("1.1.0", "1.1.0-beta.2", "1.1.0-beta.2"));
});

test("going back to stable shows nothing old as new", () => {
  assert.ok(!isNews("1.1.0", "1.1.0-beta.2", "1.0.0"));
  assert.ok(!isNews("1.0.0", "1.1.0-beta.2", "1.0.0"));
});

test("the entry of the release a beta leads to names that beta", () => {
  assert.equal(runningBeta("1.0.0", "1.0.0-beta.2"), 2);
  assert.equal(runningBeta("0.9.0", "1.0.0-beta.2"), null);
  assert.equal(runningBeta("1.0.0", "1.0.0"), null);
  assert.equal(runningBeta("1.0.0", undefined), null);
});
