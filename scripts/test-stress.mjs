#!/usr/bin/env node
// Runs the Rust test suite as a loaded Mac does: several copies of it at once, for several rounds. Every test is
// deterministic (AGENTS.md), so every copy of every round passes; a failure or a hang names its test.
//
//   npm run test:stress                 3 copies, 8 rounds
//   npm run test:stress -- 4 10         4 copies, 10 rounds

import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "..");
const [copies = 3, rounds = 8] = process.argv.slice(2).map(Number);
/** A copy past this is a hang. A suite takes about 2 minutes with three at once. */
const HANG = 6 * 60 * 1000;

const built = execFileSync("cargo", ["test", "--locked", "--no-run", "--message-format=json", "--manifest-path", "src-tauri/Cargo.toml"],
  { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"], maxBuffer: 256 * 1024 * 1024 });
const found = built.split("\n").filter(Boolean).map(line => JSON.parse(line))
  .find(message => message.reason === "compiler-artifact" && message.profile?.test && message.target?.name === "lazy-worker")?.executable;
if (!found) {
  console.error("test-stress: the test binary was not found.");
  process.exit(2);
}
// A copy, so a build during the run (cargo writes the same path) never changes the binary between rounds.
const binary = path.join(fs.mkdtempSync(path.join(os.tmpdir(), "lw-stress-")), "suite");
fs.copyFileSync(found, binary);
fs.chmodSync(binary, 0o755);
process.on("exit", () => fs.rmSync(path.dirname(binary), { recursive: true, force: true }));

/** One copy of the suite: its result line, and the tests that failed or still ran when it was stopped. */
function suite() {
  return new Promise(resolve => {
    // A shell leads the new session and stays, so the suite runs as it does under cargo: never the leader of its session.
    const child = spawn("/bin/sh", ["-c", '"$0" --quiet; exit $?', binary],
      { cwd: path.join(root, "src-tauri"), stdio: ["ignore", "pipe", "pipe"], detached: true });
    let output = "";
    child.stdout.on("data", chunk => { output += chunk; });
    child.stderr.on("data", chunk => { output += chunk; });
    const hang = setTimeout(() => {
      try { process.kill(-child.pid, "SIGKILL"); } catch { /* It ended already. */ }
      const slow = [...output.matchAll(/test (\S+) has been running for over 60 seconds/g)].map(match => match[1]);
      resolve({ ok: false, line: "HANG", tests: slow });
    }, HANG);
    child.on("exit", code => {
      clearTimeout(hang);
      const line = output.split("\n").filter(text => text.startsWith("test result")).at(-1) ?? `exit ${code}`;
      // Each failure with the first lines of what it said, so the cause shows without running it again.
      const tests = [...output.matchAll(/^---- (\S+) stdout ----\n([\s\S]*?)(?=\n---- |\nfailures:)/gm)]
        .map(([, name, said]) => `${name}\n      ${said.trim().split("\n").slice(0, 4).join("\n      ")}`);
      if (!tests.length) tests.push(...[...output.matchAll(/^(\S+) --- FAILED$/gm)].map(match => match[1]));
      resolve({ ok: code === 0, line, tests });
    });
  });
}

let failed = 0;
for (let round = 1; round <= rounds; round++) {
  const results = await Promise.all(Array.from({ length: copies }, () => suite()));
  results.forEach(({ ok, line, tests }, copy) => {
    if (!ok) failed++;
    console.log(`round ${round} copy ${copy + 1}: ${line}${tests.length ? `\n  ${tests.join("\n  ")}` : ""}`);
  });
}
console.log(failed ? `\ntest-stress: ${failed} of ${copies * rounds} suites failed.` : `\ntest-stress: all ${copies * rounds} suites passed.`);
process.exit(failed ? 1 : 0);
