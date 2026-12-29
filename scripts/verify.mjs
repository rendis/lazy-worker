#!/usr/bin/env node
// Single local verification command for Lazy Worker.
// Runs the standard fast checks by default; pass --ui for WebKit UI tests, --macos for macOS contracts, or --full for all.
//
// Run: npm run verify [-- --ui] [-- --macos] [-- --full]

import { spawnSync } from "node:child_process";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { maintainBuilds } from "./clean.mjs";
import { remember, sourceKey, workingTree } from "./source-state.mjs";

const root = resolve(fileURLToPath(new URL("..", import.meta.url)));
const flags = new Set(process.argv.slice(2));
const full = flags.has("--full");
const withUi = full || flags.has("--ui");
const withMacos = full || flags.has("--macos");

const steps = [
  { name: "typecheck", cmd: "./node_modules/.bin/tsc", args: ["--noEmit"] },
  { name: "ui guard", cmd: "node", args: ["scripts/check-ui.mjs"] },
  { name: "layer guard", cmd: "node", args: ["scripts/check-layers.mjs"] },
  { name: "private guard", cmd: "node", args: ["scripts/check-private.mjs"] },
  { name: "platform guard", cmd: "sh", args: ["scripts/check-platform-leaks.sh"] },
  { name: "web tests", cmd: "npm", args: ["run", "test:web"] },
  { name: "frontend build", cmd: "./node_modules/.bin/vite", args: ["build"] },
  { name: "rust clippy", cmd: "cargo", args: ["clippy", "--locked", "--manifest-path", "src-tauri/Cargo.toml", "--all-targets", "--", "-D", "warnings"] },
  { name: "rust tests", cmd: "cargo", args: ["test", "--locked", "--manifest-path", "src-tauri/Cargo.toml"] },
];

if (withUi) steps.push({ name: "webkit ui smoke", cmd: "node", args: ["scripts/test-ui.mjs"] });
if (withMacos) steps.push({ name: "macos contracts", cmd: "node", args: ["scripts/test-macos.mjs"] });

maintainBuilds(root, "verify");
const sources = sourceKey(root, workingTree(root));
const summary = [];
for (const step of steps) {
  console.log(`\n==> ${step.name}`);
  const start = Date.now();
  const res = spawnSync(step.cmd, step.args, { cwd: root, stdio: "inherit" });
  const sec = ((Date.now() - start) / 1000).toFixed(1);
  const ok = res.status === 0;
  summary.push({ name: step.name, ok, sec });
  if (!ok) {
    console.error(`\nverify: FAILED at "${step.name}" (${sec}s)`);
    process.exit(res.status ?? 1);
  }
}

console.log("\n=== Local verify summary ===");
for (const row of summary) console.log(`  ok  ${row.name.padEnd(18)} ${row.sec}s`);
// A release of these same sources does not test them again.
if (sourceKey(root, workingTree(root)) === sources) remember("tests", sources);
console.log("verify: ok");
