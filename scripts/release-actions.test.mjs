import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { candidate, matchingRun, unpack } from "./release-actions.mjs";

test("a signer accepts only the requested workflow and version commit in the upstream repository", () => {
  const sha = "a".repeat(40);
  const run = { head_repository: { full_name: "rendis/lazy-worker" }, event: "push", head_branch: candidate(sha),
    head_sha: sha, path: ".github/workflows/packages.yml" };
  for (const change of [{ head_sha: "wrong" }, { event: "pull_request" }, { head_branch: "main" },
    { path: ".github/workflows/other.yml" }, { head_repository: { full_name: "someone/fork" } }]) {
    assert.equal(matchingRun([{ ...run, ...change }], "packages", sha), undefined);
  }
  const manual = { ...run, head_branch: "main", event: "workflow_dispatch" };
  assert.equal(matchingRun([manual], "packages", sha), undefined);
  assert.equal(matchingRun([manual], "packages", sha, true), manual);
  assert.equal(matchingRun([manual, run], "packages", sha), run);
});

test("the downloaded archive must match the digest and contain only the fixed installer path", t => {
  const cwd = fs.mkdtempSync(path.join(os.tmpdir(), "package-test-"));
  t.after(() => fs.rmSync(cwd, { recursive: true, force: true }));
  const name = "installer.deb";
  fs.writeFileSync(path.join(cwd, name), "package");
  fs.writeFileSync(path.join(cwd, "extra"), "anything");
  const zip = (...files) => execFileSync("zip", ["-q", "-", ...files], { cwd });
  const digest = data => "sha256:" + createHash("sha256").update(data).digest("hex");
  const bytes = zip(name);
  assert.equal(unpack(bytes, digest(bytes), name).toString(), "package");
  assert.throws(() => unpack(bytes, "wrong", name), /digest/);
  assert.throws(() => unpack(bytes, digest(bytes), "other.deb"), /exactly/);
  const extra = zip(name, "extra");
  assert.throws(() => unpack(extra, digest(extra), name), /exactly/);
});
