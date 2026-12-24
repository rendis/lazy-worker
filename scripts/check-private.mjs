#!/usr/bin/env node
// Refuses content of a real meeting in the repository.
//
// Real material (a transcript, a summary, notes, audio, a screenshot) lives in private/ at the root of the main checkout,
// which Git ignores. Every worktree reads that one folder. This check compares what is about to enter the repository with it:
//
//   private/terms.txt   one name, company or project a line: none may appear
//   private/**          text files: no run of WORDS words may appear, whatever its capitals, accents or punctuation
//
// Without the folder, as in CI, it only refuses a tracked file inside private/.
//
//   node scripts/check-private.mjs            every tracked file
//   node scripts/check-private.mjs --staged   what the next commit adds (.githooks/pre-commit)
//   node scripts/check-private.mjs --push     each commit of a push, with its message (.githooks/pre-push)
//
// It names the file and the line, never the private text: a log can be public too.
import { spawnSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, extname, join, relative } from "node:path";

const WORDS = 6;
/** Pictures and sound cannot be compared. The rule in AGENTS.md covers them. */
const TEXT = new Set([".txt", ".md", ".json", ".jsonl", ".vtt", ".srt", ".csv", ".log", ".html", ""]);

function git(args) {
  const run = spawnSync("git", args, { encoding: "utf8", maxBuffer: 1 << 30 });
  if (run.status !== 0) {
    console.error(`check-private: git ${args[0]} failed.\n${run.stderr}`);
    process.exit(2);
  }
  return run.stdout;
}

const words = text => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? [];

function* filesIn(folder) {
  for (const entry of readdirSync(folder, { withFileTypes: true })) {
    const path = join(folder, entry.name);
    if (entry.isDirectory()) yield* filesIn(path);
    else if (entry.isFile() && !entry.name.startsWith(".")) yield path;
  }
}

/** The phrases to refuse, by length in words, each with where it comes from. */
function readPrivate(folder) {
  const phrases = new Map();
  const add = (list, from) => {
    if (!list.length) return;
    if (!phrases.has(list.length)) phrases.set(list.length, new Map());
    const known = phrases.get(list.length);
    if (!known.has(list.join(" "))) known.set(list.join(" "), from);
  };
  if (!existsSync(folder)) return phrases;
  for (const path of filesIn(folder)) {
    if (!TEXT.has(extname(path).toLowerCase())) continue;
    const text = readFileSync(path, "utf8");
    if (relative(folder, path) === "terms.txt") {
      for (const line of text.split("\n")) if (!line.startsWith("#")) add(words(line), "a private term");
      continue;
    }
    const all = words(text);
    for (let at = 0; at + WORDS <= all.length; at++) add(all.slice(at, at + WORDS), "a private file");
  }
  return phrases;
}

/** Where each private phrase starts in a list of `{ line, text }`. A phrase can go on from one line to the next. */
function findIn(lines, phrases) {
  const all = lines.flatMap(({ line, text }) => words(text).map(word => ({ word, line })));
  const found = new Map();
  for (const [length, known] of phrases) {
    for (let at = 0; at + length <= all.length; at++) {
      const from = known.get(all.slice(at, at + length).map(item => item.word).join(" "));
      if (from) found.set(all[at].line, from);
    }
  }
  return [...found].sort(([a], [b]) => a - b);
}

/** The added lines of each file of a diff with no context. */
function* added(diff) {
  let file, line = 0, lines = [], header = false;
  for (const text of diff.split("\n")) {
    if (text.startsWith("diff --git ")) {
      if (file && lines.length) yield { file, lines };
      [file, lines, header] = [undefined, [], true];
    } else if (header && text.startsWith("+++ ")) file = text.slice(4).replace(/^"?b\//, "").replace(/["\t]+$/, "");
    else if (text.startsWith("@@ ")) [header, line] = [false, Number(/\+(\d+)/.exec(text)[1])];
    else if (!header && text.startsWith("+")) lines.push({ line: line++, text: text.slice(1) });
  }
  if (file && lines.length) yield { file, lines };
}

const numbered = text => text.split("\n").map((line, at) => ({ line: at + 1, text: line }));
const DIFF = ["-U0", "--no-color", "--no-ext-diff", "--no-renames", "--diff-filter=AM"];
const NEVER = /^0+$/;

/** What enters the repository: `{ file, lines, commit }`. */
function* entering(mode) {
  if (mode === "--staged") {
    yield* added(git(["diff", "--cached", ...DIFF]));
    return;
  }
  if (mode === "--push") {
    const remote = process.argv[3] ?? "origin";
    const tips = readFileSync(0, "utf8").split("\n").map(line => line.split(" ")[1]).filter(sha => sha && !NEVER.test(sha));
    if (!tips.length) return;
    for (const sha of git(["rev-list", ...tips, "--not", `--remotes=${remote}`]).split("\n").filter(Boolean)) {
      const commit = sha.slice(0, 8);
      yield { file: "the commit message", lines: numbered(git(["show", "-s", "--format=%B", sha])), commit };
      for (const part of added(git(["show", "--format=", "-m", "--first-parent", ...DIFF, sha]))) yield { ...part, commit };
    }
    return;
  }
  for (const file of git(["ls-files", "-z"]).split("\0").filter(Boolean)) {
    if (!existsSync(file)) continue;
    const bytes = readFileSync(file);
    if (!bytes.subarray(0, 8000).includes(0)) yield { file, lines: numbered(bytes.toString("utf8")) };
  }
}

// A copy of the sources that is no repository, such as a downloaded archive, has nowhere to commit or push from.
const where = spawnSync("git", ["rev-parse", "--git-dir"], { encoding: "utf8", env: { ...process.env, LC_ALL: "C" } });
if (!process.argv[2] && where.stderr?.includes("not a git repository")) process.exit(0);
process.chdir(git(["rev-parse", "--show-toplevel"]).trim());
const main = dirname(git(["rev-parse", "--path-format=absolute", "--git-common-dir"]).trim());
const phrases = readPrivate(join(main, "private"));
const problems = [];
if (git(["ls-files", "private"])) problems.push("private/ is tracked: it must stay out of Git");
if (phrases.size) {
  for (const { file, lines, commit } of entering(process.argv[2])) {
    for (const [line, from] of findIn(lines, phrases)) problems.push(`${commit ? `${commit} ` : ""}${file}:${line} matches ${from}`);
  }
}
if (problems.length) {
  console.error(`check-private: ${problems.length} place(s) hold content of a real meeting:\n  ${problems.slice(0, 40).join("\n  ")}`);
  console.error("Invent the whole example: other people, another trade, other words. Changing the names is not enough (AGENTS.md, Real meetings).");
  if (process.argv[2] === "--push") console.error("A later commit does not take it out of an earlier one: rewrite the commits before you push them.");
  process.exit(1);
}
