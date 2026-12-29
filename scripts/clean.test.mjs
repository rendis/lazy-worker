import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { cleanBuilds } from "./clean.mjs";

const app = "src-tauri/target";
const incremental = app + "/debug/incremental";
const models = "src-tauri/src/platform/unix/helpers/models/target";
const swift = "src-tauri/src/platform/macos/speakers/helper/.build";
const idle = () => false;

// Exercise deletion only in throwaway checkouts with the project's real ignore rules.
function checkout(t) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "lazy-worker-clean-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const env = process.env;
  process.env = Object.fromEntries(Object.entries(env).filter(([name]) =>
    !name.startsWith("GIT_") && !["CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR", "CARGO_BUILD_BUILD_DIR"].includes(name)));
  t.after(() => { process.env = env; });
  const git = (...args) => execFileSync("git", args, { cwd: root });
  git("init", "--quiet");
  fs.copyFileSync(path.resolve(import.meta.dirname, "../.gitignore"), path.join(root, ".gitignore"));
  const file = name => path.join(root, name);
  const exists = name => fs.existsSync(file(name));
  const write = name => {
    fs.mkdirSync(path.dirname(file(name)), { recursive: true });
    fs.writeFileSync(file(name), "x".repeat(8192));
  };
  const clean = options => cleanBuilds(root, { busy: idle, ...options });
  return { file, exists, write, clean, git };
}

test("verification keeps recent builds and trims only incremental data over budget", t => {
  const { exists, write, clean } = checkout(t);
  const cross = app + "/aarch64-apple-darwin/debug/incremental";
  write(incremental + "/state");
  write(cross + "/state");
  write(app + "/debug/deps/library");
  write(models + "/release/helper");
  assert.deepEqual(clean({ mode: "verify" }), []);
  assert.deepEqual(clean({ mode: "verify", limit: 1 }).sort(), [cross, incremental]);
  assert(!exists(incremental));
  assert(exists(app + "/debug/deps/library"));
  assert(exists(models));
});

test("age uses the newest nested output, even under an old target folder", t => {
  const { file, write, clean } = checkout(t);
  write(app + "/debug/deps/library");
  write(swift + "/release/helper");
  for (const name of [app, app + "/debug", app + "/debug/deps", swift, swift + "/release", swift + "/release/helper"]) {
    fs.utimesSync(file(name), 1, 1);
  }
  assert.deepEqual(clean({ mode: "verify" }), [swift]);
});

test("a completed release clears only helper caches and keeps the packages", t => {
  const { exists, write, clean } = checkout(t);
  for (const name of [app, models, swift, "release-target/release-candidate", "private", "node_modules/a"]) write(name + "/data");
  assert.deepEqual(clean({ mode: "release" }), [models, swift]);
  assert(exists(app));
  assert(!exists(swift) && !exists(models));
  for (const name of ["release-target/release-candidate", "private", "node_modules/a"]) assert(exists(name + "/data"));
});

test("preview and busy builds leave everything intact, and cleanup stays inside the checkout", t => {
  const { file, exists, write, clean } = checkout(t);
  write("dist/site");
  write("private/data");
  write("elsewhere/target/cache");
  fs.symlinkSync(file("elsewhere"), file("src-tauri"), "dir");
  assert.deepEqual(clean({ dryRun: true }), ["dist"]);
  assert(exists("dist/site"));
  assert.throws(() => clean({ busy: () => true }), /running/);
  assert(exists("dist/site"));
  assert.deepEqual(clean(), ["dist"]);
  assert(!exists("dist"));
  assert(exists("private/data") && exists("elsewhere/target/cache"));
});

test("never remove a tracked file, a shared target or signed candidates", t => {
  const { exists, write, clean, git } = checkout(t);
  write(app + "/kept");
  git("add", "-f", app + "/kept");
  assert.throws(() => clean(), /tracked/);
  process.env.CARGO_TARGET_DIR = app;
  assert.throws(() => clean(), /custom/);
  delete process.env.CARGO_TARGET_DIR;
  write(app + "/release-candidate/signed");
  assert.throws(() => clean(), /release candidates/);
  assert(exists(app + "/kept") && exists(app + "/release-candidate/signed"));
});
