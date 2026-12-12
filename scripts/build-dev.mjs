#!/usr/bin/env node
// Builds Lazy Worker Dev for this Mac: its own identifier, name, data folder and Keychain names, signed with the release's
// Developer ID so macOS keeps its permissions (microphone, screen, Keychain access) from one build to the next.
//
//   npm run build:dev               builds and signs it
//   npm run build:dev -- --preview  isolated from both the installed app and Dev, never installs
//   npm run build:dev -- --install  also quits a running copy, puts it in /Applications and opens it
//
// It is not notarized: it runs on this Mac only. The signing identity comes from `.release.local.json`. A copy with
// this identifier is never a release, whatever its signature (`released` in `platform/macos/secrets.rs`,
// `signMeetingHelpers`), so it never takes the Keychain items or the helper folders of the installed app.

import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { releaseIdentifier, signMeetingHelpers } from "./sign-helpers.mjs";

const root = path.resolve(import.meta.dirname, "..");
const preview = process.argv.includes("--preview");
const suffix = preview ? ".preview" : ".dev";
const identifier = releaseIdentifier + suffix;
const name = preview ? "Lazy Worker Preview" : "Lazy Worker Dev";
const install = process.argv.includes("--install");

function fail(message) {
  console.error(`build:dev: ${message}`);
  process.exit(1);
}

if (preview && install) fail("--preview only builds a local app. It never installs it.");
const localFile = path.join(root, ".release.local.json");
if (!fs.existsSync(localFile)) fail("`.release.local.json` is missing. Copy `scripts/release.local.example.json` and fill in your local names.");
const identity = JSON.parse(fs.readFileSync(localFile, "utf8")).signingIdentity;
if (!identity) fail("`.release.local.json` has no `signingIdentity`.");
const identities = execFileSync("security", ["find-identity", "-v", "-p", "codesigning"], { encoding: "utf8" });
if (!identities.includes(identity)) fail("the signing identity in `.release.local.json` is not in the keychain.");

const target = process.arch === "arm64" ? "aarch64-apple-darwin" : "x86_64-apple-darwin";
execFileSync("npm", ["run", "tauri", "--", "build", "--target", target, "--bundles", "app",
  ...(preview ? ["--features", "local-preview"] : []), "--config", JSON.stringify({ identifier, productName: name })],
  { cwd: root, stdio: "inherit", env: { ...process.env, APPLE_SIGNING_IDENTITY: identity } });

const app = path.join(root, "src-tauri/target", target, "release/bundle/macos", `${name}.app`);
signMeetingHelpers(app, identity);

// The checks: a valid signature, and every Meetings helper under a name of its own.
execFileSync("codesign", ["--verify", "--deep", "--strict", app], { stdio: "inherit" });
for (const helper of ["meeting-capture-helper", "meetings-models", "meetings-llm", "meetings-speakers"]) {
  // `codesign -dv` writes its details to the error stream.
  const { stderr } = spawnSync("codesign", ["-dv", path.join(app, "Contents/MacOS", helper)], { encoding: "utf8" });
  if (!stderr.match(/^Identifier=(\S+)$/m)?.[1].endsWith(suffix)) fail(`${helper} is not signed under a name of its own.`);
}
console.log(`Built and signed ${app}`);

if (install) {
  const installed = path.join("/Applications", `${name}.app`);
  const running = () => {
    try {
      execFileSync("pgrep", ["-f", `${installed}/Contents/MacOS/`], { stdio: "ignore" });
      return true;
    } catch {
      return false;
    }
  };
  if (running()) {
    execFileSync("osascript", ["-e", `quit app "${name}"`], { stdio: "ignore" });
    for (let tries = 0; tries < 50 && running(); tries++) execFileSync("sleep", ["0.2"]);
    if (running()) fail(`${name} is still running. Quit it and run this again.`);
  }
  fs.rmSync(installed, { recursive: true, force: true });
  execFileSync("ditto", [app, installed]);
  execFileSync("open", [installed]);
  console.log(`Installed and opened ${installed}`);
}
