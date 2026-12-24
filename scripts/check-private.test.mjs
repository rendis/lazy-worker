import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const root = resolve(fileURLToPath(new URL("..", import.meta.url)));

/** A repository with the hooks of this one, a remote, and one private meeting. */
function repository(t) {
  const home = mkdtempSync(join(tmpdir(), "lw-private-"));
  t.after(() => rmSync(home, { recursive: true, force: true }));
  const work = join(home, "work");
  // A hook of this repository can be the one that runs the test: its variables would point Git at the wrong repository.
  const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !name.startsWith("GIT_")));
  const run = (args, cwd = work) => spawnSync("git", args, { cwd, encoding: "utf8", env });
  const git = (...args) => { const done = run(args); assert.equal(done.status, 0, done.stderr); return done; };
  run(["init", "-q", "--bare", "remote.git"], home);
  run(["init", "-q", "-b", "main", "work"], home);
  for (const [name, value] of [["user.name", "Test"], ["user.email", "test@example.com"], ["core.hooksPath", ".githooks"], ["commit.gpgsign", "false"]]) git("config", name, value);
  git("remote", "add", "origin", join(home, "remote.git"));
  cpSync(join(root, ".githooks"), join(work, ".githooks"), { recursive: true });
  mkdirSync(join(work, "scripts"));
  cpSync(join(root, "scripts/check-private.mjs"), join(work, "scripts/check-private.mjs"));
  writeFileSync(join(work, ".gitignore"), "/private/\n");
  mkdirSync(join(work, "private/meetings"), { recursive: true });
  writeFileSync(join(work, "private/terms.txt"), "# people\nZoraida Quintanilla\n");
  writeFileSync(join(work, "private/meetings/bakery.txt"), "El horno grande se apagó anoche y la masa quedó cruda hasta el martes.");
  git("add", ".");
  git("commit", "-qm", "start");
  git("push", "-q", "origin", "main");
  return { work, run, git, write: (name, text) => writeFileSync(join(work, name), text) };
}

test("a commit with words of a private meeting is refused, in other capitals and across lines, and the message does not repeat them", t => {
  const { run, git, write } = repository(t);
  write("sample.ts", "const a = 1;\nconst line = `EL HORNO GRANDE\n  se apago, anoche`;\n");
  git("add", "sample.ts");
  const refused = run(["commit", "-qm", "sample"]);
  assert.equal(refused.status, 1);
  assert.match(refused.stderr, /sample\.ts:2 matches a private file/);
  assert.doesNotMatch(refused.stderr, /horno|apag/i);
});

test("a private name is refused, and an invented example goes in", t => {
  const { run, git, write } = repository(t);
  write("sample.ts", "hello Zoraida, Quintanilla");
  git("add", "sample.ts");
  assert.equal(run(["commit", "-qm", "sample"]).status, 1);
  write("sample.ts", "The gardener waters the roses on Friday.");
  git("add", "sample.ts");
  git("commit", "-qm", "sample");
  git("push", "-q", "origin", "main");
});

test("a push is refused when an earlier commit or a message holds it, though the last state is clean", t => {
  const { run, git, write } = repository(t);
  write("sample.ts", "zoraida quintanilla");
  git("add", "sample.ts");
  git("commit", "-qnm", "sample");
  write("sample.ts", "nobody");
  git("commit", "-qam", "clean it");
  const refused = run(["push", "-q", "origin", "main"]);
  assert.notEqual(refused.status, 0);
  assert.match(refused.stderr, /sample\.ts:1 matches a private term/);
  git("reset", "-q", "--hard", "origin/main");
  git("commit", "-qnm", "ask Zoraida Quintanilla", "--allow-empty");
  assert.match(run(["push", "-q", "origin", "main"]).stderr, /the commit message:1/);
});

test("a worktree reads the folder of the main checkout, and a file of private/ cannot be forced in", t => {
  const { work, run, git } = repository(t);
  git("worktree", "add", "-q", "-b", "other", "../other");
  const other = join(work, "../other");
  writeFileSync(join(other, "note.md"), "Zoraida Quintanilla");
  assert.equal(run(["add", "note.md"], other).status, 0);
  assert.equal(run(["commit", "-qm", "note"], other).status, 1);
  git("add", "-f", "private/terms.txt");
  assert.match(run(["commit", "-qm", "force"]).stderr, /private\/ is tracked/);
});
