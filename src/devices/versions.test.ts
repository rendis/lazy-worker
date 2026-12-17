import assert from "node:assert/strict";
import { test } from "node:test";
import { compareVersions } from "./versions.ts";

test("a release is newer than its betas, and betas follow their numbers", () => {
  assert.equal(compareVersions("1.0.0", "1.0.0-beta.46"), 1);
  assert.equal(compareVersions("1.0.0-beta.46", "1.0.0"), -1);
  assert.equal(compareVersions("1.0.0-beta.10", "1.0.0-beta.9"), 1);
  assert.equal(compareVersions("1.0.0-beta.46", "1.0.0-beta.46"), 0);
  assert.equal(compareVersions("1.0.1-beta.1", "1.0.0"), 1);
  assert.equal(compareVersions("0.9.2", "1.0.0-beta.1"), -1);
  assert.equal(compareVersions("1.2.0", "1.10.0"), -1);
});
