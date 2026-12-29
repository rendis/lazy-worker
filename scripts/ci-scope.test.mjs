import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { needsNative } from "./ci-scope.mjs";

test("only documentation, Help pictures and changes to existing message values can take the web path", t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "lazy-worker-scope-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !name.startsWith("GIT_")));
  const git = (...args) => execFileSync("git", args, { cwd: root, env, encoding: "utf8" }).trim();
  git("init", "--quiet");
  const write = (name, value) => {
    const file = path.join(root, name);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, value);
  };
  const messages = "src/i18n/messages.ts";
  const tree = value => {
    write(messages, value);
    git("add", "--all");
    return git("write-tree");
  };
  const base = tree('    title: "One",');
  write("docs/guide.md", "Guide");
  write("src/assets/help/guide.webp", "picture");
  const text = '    title: "Say \\"hello\\"",';
  assert.equal(needsNative(root, base, tree(text)), false);
  assert.equal(needsNative(root, base, tree('    name: "One",')), true);
  assert.equal(needsNative(root, base, tree('    title: "One" + "Two",')), true);
  assert.equal(needsNative(root, base, tree(text + '\n    added: "Two",')), true);
  assert.equal(needsNative(root, "missing", tree(text)), true);
  write("src-tauri/src/tray.rs", "native");
  assert.equal(needsNative(root, base, tree(text)), true);
});
