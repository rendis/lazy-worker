#!/usr/bin/env node
// Builds and signs a release for all three systems, rehearses the macOS update and publishes a reviewed draft.
//
//   npm run release -- <version> --summary "One line about the release" [--pages-checked]
//   npm run release -- publish <version>
//   npm run release -- --dry-run
//
// A version is stable (1.1.0) or a beta (1.1.0-beta.1). A beta is a GitHub prerelease, so the stable channel, which reads
// the latest release, never sees it. `publish` makes a reviewed draft public and moves the beta channel: the release
// `channel-beta` holds one `latest.json`, the newest of the betas and the stable releases, which the Beta choice of the
// app reads, and that version's installers under fixed names, which the README and the site link while no stable release
// exists. A dry run does every step for the current version and stops before it changes the repository or GitHub.
//
// A release builds the last commit of main in a copy of its own (`release-copy.mjs`), so the checkout stays free for other work. It
// looks at everything that it needs first, commits the version, and then builds. When it stops, the same command goes on: it keeps
// each app, installer and package that was done for the same sources.
//
// The version commit starts Check and Packages on a temporary branch. Check runs the tests of that exact commit on the three
// systems, so this Mac does not repeat them, and nothing is signed for the updater nor published until it passes. The local
// signer takes only the four expected installers from that commit. A dry run reads an existing Packages run without pushing
// anything, so it runs the tests here, unless they passed for the same sources before or in `npm run verify`.
//
// A release stops when What's new changed since the last one and the README or the site did not (`release-pages.mjs`), until
// someone reads them and runs it again with `--pages-checked`.

import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import { createServer } from "node:http";
import path from "node:path";
import { maintainBuilds } from "./clean.mjs";
import { linuxPackage, linuxTargets } from "./linux-packages.mjs";
import { candidate, collectPackages, requireChecks } from "./release-actions.mjs";
import { publish } from "./release-publish.mjs";
import { picturesAreCurrent } from "./pictures.mjs";
import { checkoutOfCopy, runInCopy, takeVersionCommit } from "./release-copy.mjs";
import { pagesToRead } from "./release-pages.mjs";
import { appEntitlements, meetingHelpers, signMeetingHelpers } from "./sign-helpers.mjs";
import { cache, passed, remember, sourceKey, versionFiles } from "./source-state.mjs";
import { windowsInstaller, windowsTargets } from "./windows-installers.mjs";

const root = path.resolve(import.meta.dirname, "..");
/**
 * Every release builds in one folder outside the checkout, so one that stopped goes on from what it had compiled, also from
 * another worktree. `CARGO_TARGET_DIR` picks another folder. A release that ends calls `dropBuild`.
 */
const buildTarget = path.resolve(process.env.CARGO_TARGET_DIR
  ?? path.join(cache, "release-target"));
const identifier = "com.rendis.lazyworker";
const repository = "rendis/lazy-worker";
const targets = [
  { arch: "arm64", triple: "aarch64-apple-darwin", platform: "darwin-aarch64" },
  { arch: "x86_64", triple: "x86_64-apple-darwin", platform: "darwin-x86_64" },
];

function fail(message) {
  console.error(`\nRelease stopped: ${message}`);
  process.exit(1);
}

/** The steps that ran and how long each took, printed when the command ends (`timings`). */
const timings = [];
let running;
const minutes = ms => { const seconds = Math.round(ms / 1000); return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`; };
function endStep() {
  if (running) timings.push([running.title, Date.now() - running.at]);
  running = undefined;
}
function step(title) {
  endStep();
  console.log(`\n== ${title}`);
  running = { title, at: Date.now() };
}
/** What still runs beside this process, and what to put back when it ends, whatever ends it. */
const children = new Set();
/** The version of this run, once it builds. */
let building;
for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(signal, () => process.exit(130));
process.on("exit", code => {
  for (const child of children) {
    try { process.kill(-child.pid, "SIGTERM"); } catch { /* It ended already. */ }
  }
  endStep();
  if (timings.length < 2) return;
  if (building) {
    const took = Object.fromEntries(timings.map(([title, ms]) => [title, Math.round(ms / 1000)]));
    fs.appendFileSync(path.join(cache, "release-times.jsonl"), `${JSON.stringify({ at: new Date().toISOString(), version: building, done: code === 0, seconds: took })}\n`);
  }
  console.log("\n== Time");
  for (const [title, ms] of timings) console.log(`${minutes(ms).padStart(6)}  ${title}`);
  console.log(`${minutes(timings.reduce((sum, [, ms]) => sum + ms, 0)).padStart(6)}  in all`);
});

/** Runs a command and returns its output. `quiet` keeps the command's own output off the terminal. */
function run(command, args, { env, quiet = false, allowFailure = false } = {}) {
  try {
    return execFileSync(command, args, {
      cwd: root,
      env: { ...process.env, ...env },
      encoding: "utf8",
      stdio: quiet ? ["ignore", "pipe", "pipe"] : ["ignore", "pipe", "inherit"],
      maxBuffer: 64 * 1024 * 1024,
    }).trim();
  } catch (error) {
    if (allowFailure) return undefined;
    fail(`\`${command} ${args.join(" ")}\` failed.\n${error.stderr || error.stdout?.slice(-4000) || error.message}`);
  }
}

/**
 * Runs the Rust tests with a limit, so a test that hangs stops the release in minutes instead of holding it forever.
 * libtest says when a test passes 60 seconds; such a test gets `HANG_GRACE` more, then the whole run ends (its process
 * group, the test binary included) and the release names it.
 */
const TEST_LIMIT = 10 * 60 * 1000;
const HANG_GRACE = 90 * 1000;
function runTests(env) {
  return new Promise(resolve => {
    const child = spawn("cargo", ["test", "--quiet", "--locked", "--manifest-path", "src-tauri/Cargo.toml"],
      { cwd: root, env: { ...process.env, ...env }, stdio: ["ignore", "pipe", "pipe"], detached: true });
    let output = "";
    const slow = new Set();
    let grace;
    const stop = reason => {
      try { process.kill(-child.pid, "SIGKILL"); } catch { /* It ended already. */ }
      const named = [...slow].map(test => `  ${test}`).join("\n");
      fail(`${reason}${named ? `\nStill running:\n${named}` : ""}\nRun the release again; if it hangs again, that test needs a fix.`);
    };
    const limit = setTimeout(() => stop(`the Rust tests ran over ${minutes(TEST_LIMIT)}.`), TEST_LIMIT);
    const hear = chunk => {
      output += chunk;
      for (const [, test] of chunk.toString().matchAll(/test (\S+) has been running for over 60 seconds/g)) {
        slow.add(test);
        grace ??= setTimeout(() => stop("a Rust test hangs."), HANG_GRACE);
      }
    };
    child.stdout.on("data", hear);
    child.stderr.on("data", hear);
    child.on("exit", code => {
      clearTimeout(limit);
      clearTimeout(grace);
      if (code === 0) return resolve();
      fail(`the Rust tests failed.\n${output.split("\n").filter(line => /FAILED|panicked|failures:|test result/.test(line)).join("\n")}`);
    });
  });
}

/**
 * Runs a command beside this process, so the work next to it goes on and one that fails stops the release at once. `quiet` keeps its
 * output for the error.
 */
function runAsync(command, args, { env, quiet = false } = {}) {
  return new Promise((resolve, reject) => {
    // A group of its own, so the end of the release also ends what the command started.
    const child = spawn(command, args, { cwd: root, env: { ...process.env, ...env }, detached: true, stdio: quiet ? ["ignore", "pipe", "pipe"] : ["ignore", "inherit", "inherit"] });
    children.add(child);
    let output = "";
    child.stdout?.on("data", chunk => { output = (output + chunk).slice(-8000); });
    child.stderr?.on("data", chunk => { output = (output + chunk).slice(-8000); });
    child.on("error", reject);
    child.on("close", code => {
      children.delete(child);
      if (code === 0) resolve();
      else reject(new Error(`\`${command} ${args.join(" ")}\` exited with ${code}.\n${output}`.trim()));
    });
  });
}

function read(file) {
  return fs.readFileSync(path.join(root, file), "utf8");
}

const versionPattern = /^\d+\.\d+\.\d+(-beta\.\d+)?$/;
/** The tag of the release that holds the manifest of the beta channel. The app reads it at this fixed name. */
const betaChannel = "channel-beta";
/** The installers every release carries under fixed names; the beta channel keeps the newest beta's copy of each. */
const installers = ["Lazy-Worker-apple-silicon.dmg", "Lazy-Worker-intel.dmg"];
const betaChannelNotes = "Holds the newest beta: the update manifest that Settings › About › Beta reads, and its installers, which the README links. Do not delete it.";

/** Compares two versions as semver does: 1.1.0-beta.1 < 1.1.0-beta.2 < 1.1.0. */
function compareVersions(a, b) {
  const parse = version => {
    const [core, pre] = version.split("-");
    return { core: core.split(".").map(Number), beta: pre === undefined ? Infinity : Number(pre.split(".")[1]) };
  };
  const [left, right] = [parse(a), parse(b)];
  return left.core[0] - right.core[0] || left.core[1] - right.core[1] || left.core[2] - right.core[2]
    || (left.beta === right.beta ? 0 : left.beta < right.beta ? -1 : 1);
}

const isBeta = version => version.includes("-");
/** The release a beta leads to, whose changelog entry it shows. */
const baseVersion = version => version.split("-")[0];

function plist(app, key) {
  return run("plutil", ["-extract", key, "raw", path.join(app, "Contents/Info.plist")], { quiet: true });
}

/** Entitlements that let another process change the app's code, so the app and its helper never carry them. */
const unsafeEntitlements = [
  "com.apple.security.cs.allow-jit",
  "com.apple.security.cs.allow-unsigned-executable-memory",
  "com.apple.security.cs.allow-dyld-environment-variables",
  "com.apple.security.cs.disable-library-validation",
  "com.apple.security.cs.disable-executable-page-protection",
  "com.apple.security.get-task-allow",
];

/** Output of a tool that reports on standard error, such as `codesign -dv`. */
function report(command, ...args) {
  return run("sh", ["-c", 'exec "$@" 2>&1', "sh", command, ...args], { quiet: true, allowFailure: true }) ?? "";
}

function sha256(file) {
  return createHash("sha256").update(fs.readFileSync(file)).digest("hex");
}

// ---------------------------------------------------------------------------------------------- input

/**
 * Sends a file to Apple, waits for the answer, and staples the ticket to `target`. The wait is Apple's, so it runs
 * beside the work of this Mac: the next build, or the other disk image.
 */
async function notarize(upload, target, label) {
  const answer = await new Promise((resolve, reject) => {
    const child = spawn("xcrun", ["notarytool", "submit", upload, "--keychain-profile", local.notaryProfile,
      "--wait", "--output-format", "json"], { cwd: root, stdio: ["ignore", "pipe", "pipe"] });
    let output = "";
    let errors = "";
    child.stdout.on("data", chunk => { output += chunk; });
    child.stderr.on("data", chunk => { errors += chunk; });
    child.on("error", reject);
    child.on("exit", code => (code === 0 ? resolve(output) : reject(new Error(errors.trim() || `notarytool exited with ${code}`))));
  }).catch(error => fail(`notarizing ${label} failed.\n${error.message}`));
  const result = JSON.parse(answer);
  if (result.status !== "Accepted") {
    fail(`Apple answered "${result.status}" for ${label}. See \`xcrun notarytool log ${result.id}\`.`);
  }
  run("xcrun", ["stapler", "staple", "-q", target], { quiet: true });
  // The ticket check reaches Apple and can fail once without a real fault.
  const stapled = [1, 2, 3].some(() => run("xcrun", ["stapler", "validate", "-q", target], { quiet: true, allowFailure: true }) !== undefined);
  if (!stapled) fail(`the notarization ticket on ${label} does not validate.`);
}

const args = process.argv.slice(2);

// ---------------------------------------------------------------------------------------------- publish

if (args[0] === "publish") {
  let checked;
  const updated = publish(args[1], {
    run, fail, step, compareVersions, isBeta, versionPattern, buildTarget, repository, betaChannel, betaChannelNotes, installers,
    requireChecks(tag) { checked = requireChecks(tag); },
  });
  if (updated) run("gh", ["workflow", "run", "pages.yml", "--ref", "main", "--repo", repository]);
  if (checked) {
    // Only remove our own temporary ref, and only if it still points at the verified commit.
    const ref = `refs/heads/${candidate(checked)}`;
    if (run("git", ["push", "--quiet", `--force-with-lease=${ref}:${checked}`, "origin", `:${ref}`], { allowFailure: true }) === undefined) {
      console.warn(`The release is public. Could not remove the temporary branch ${ref}.`);
    }
  }
  console.log("Published.");
  process.exit(0);
}

const dryRun = args.includes("--dry-run");
const summaryIndex = args.indexOf("--summary");
const summary = summaryIndex >= 0 ? args[summaryIndex + 1] : undefined;
const current = JSON.parse(read("package.json")).version;
const version = args.find((arg, index) => !arg.startsWith("--") && (summaryIndex < 0 || index !== summaryIndex + 1))
  ?? (dryRun ? current : undefined);

if (!version || !versionPattern.test(version)) {
  fail("give a version such as 1.1.0 or 1.1.0-beta.1, or use --dry-run to rehearse the current version.");
}
if (!dryRun && !summary) fail('give one line for the update notice: --summary "What changed".');
// A release that stopped after its version commit goes on from main when it runs again, with what was fixed since.
const resuming = !dryRun && version === current
  && run("git", ["log", "-200", "--format=%s"], { quiet: true }).split("\n").includes(`chore: release ${version}`);
if (!dryRun && !resuming && compareVersions(version, current) <= 0) fail(`${version} is not newer than ${current}.`);
if (dryRun && version !== current) fail("a dry run rehearses the current version, so give no other version.");

// From here on this runs in the copy. The checkout only starts it.
const checkout = checkoutOfCopy();
if (!checkout) process.exit(await runInCopy({ root, args, dryRun }).catch(error => fail(error.message)));

const localFile = path.join(root, ".release.local.json");
if (!fs.existsSync(localFile)) {
  fail("`.release.local.json` is missing. Copy `scripts/release.local.example.json` and fill in your local names.");
}
const local = JSON.parse(fs.readFileSync(localFile, "utf8"));
for (const key of ["signingIdentity", "notaryProfile", "updaterKeyService"]) {
  if (!local[key]) fail(`\`.release.local.json\` has no \`${key}\`.`);
}
// A release uses its own toolchain when the everyday one lacks a target.
const rustHome = local.rustHome?.replace(/^~(?=\/)/, process.env.HOME);
const buildEnvironment = {
  APPLE_SIGNING_IDENTITY: local.signingIdentity,
  CARGO_TARGET_DIR: buildTarget,
  CARGO_BUILD_JOBS: process.env.CARGO_BUILD_JOBS ?? "8",
  CMAKE_BUILD_PARALLEL_LEVEL: process.env.CMAKE_BUILD_PARALLEL_LEVEL ?? "8",
  ...(rustHome && {
    CARGO_HOME: path.join(rustHome, "cargo"),
    RUSTUP_HOME: path.join(rustHome, "rustup"),
    PATH: `${path.join(rustHome, "cargo/bin")}:${process.env.PATH}`,
  }),
};

const tag = `v${version}`;
const stage = path.join(buildTarget, "release-candidate", version);

/** Deletes what this release compiled, which is gigabytes. The signed apps and the packages of every version stay. */
function dropBuild() {
  fs.rmSync(path.join(stage, "rehearsal"), { recursive: true, force: true });
  maintainBuilds(root, "release");
  // An explicitly shared Cargo target may contain builds belonging to other worktrees.
  if (process.env.CARGO_TARGET_DIR) return;
  for (const name of ["debug", "release", "release-verifier", ...targets.map(({ triple }) => triple)]) {
    fs.rmSync(path.join(buildTarget, name), { recursive: true, force: true });
  }
}

/**
 * The echo canceller of Meetings (`webrtc-audio-processing`) builds its C++ with meson, which takes no target from
 * Cargo: it builds for this Mac and picks this Mac's SIMD sources. For the other architecture the build gets a `meson`
 * first in `PATH` that adds a cross file (meson's own way to build for another machine) to `meson setup`.
 */
function crossBuild(triple) {
  const host = run("rustc", ["--print", "host-tuple"], { env: buildEnvironment, quiet: true });
  if (triple === host) return {};
  const cpu = triple.split("-")[0];
  const arch = cpu === "aarch64" ? "arm64" : cpu;
  const meson = run("/bin/sh", ["-c", "command -v meson"], { quiet: true });
  const folder = path.join(stage, `meson-${cpu}`);
  fs.mkdirSync(folder, { recursive: true });
  const compiler = name => `['${name}', '-arch', '${arch}']`;
  const crossFile = path.join(folder, "cross.ini");
  fs.writeFileSync(crossFile, `[binaries]
c = ${compiler("cc")}
cpp = ${compiler("c++")}
objc = ${compiler("cc")}
objcpp = ${compiler("c++")}
ar = 'ar'
strip = 'strip'

[host_machine]
system = 'darwin'
subsystem = 'macos'
kernel = 'xnu'
cpu_family = '${cpu}'
cpu = '${cpu}'
endian = 'little'
`);
  const shim = path.join(folder, "meson");
  fs.writeFileSync(shim, `#!/bin/sh
if [ "$1" = setup ]; then shift; exec "${meson}" setup --cross-file "${crossFile}" "$@"; fi
exec "${meson}" "$@"
`, { mode: 0o755 });
  return { PATH: `${folder}:${buildEnvironment.PATH ?? process.env.PATH}` };
}
const packages = path.join(stage, "packages");
const artifact = (arch, extension) => path.join(packages, `Lazy-Worker-${version}-macos-${arch}.${extension}`);
// The tool that builds the disk image. `uvx` downloads this exact version the first time and keeps it.
const diskImageBuilder = "dmgbuild==1.6.7";
const diskImageSource = path.join(root, "scripts/disk-image");
const diskImage = arch => path.join(packages, `Lazy-Worker-${arch === "arm64" ? "apple-silicon" : "intel"}.dmg`);

// ---------------------------------------------------------------------------------------------- checks

building = version;
step(dryRun ? `Dry run of ${version}` : `Release ${version}`);

// A retry after tagging must never retarget a published version, even if main has advanced.
const tagged = !dryRun && run("git", ["tag", "--list", tag], { quiet: true });
if (tagged && run("git", ["rev-parse", tag + "^{commit}"], { quiet: true }) !== run("git", ["rev-parse", "HEAD"], { quiet: true })) {
  fail(`the tag ${tag} already belongs to another commit.`);
}

// The panel shows the changes of each release from this file. A beta shows the entry of the release it leads to.
if (!read("src/app/changelog.ts").includes(`version: "${baseVersion(version)}"`)) {
  const missing = `src/app/changelog.ts has no entry for ${baseVersion(version)}`;
  if (dryRun) console.log(`Note: ${missing}. A release needs one.`);
  else fail(`${missing}. Add its changes in English and Spanish first.`);
}

run("gh", ["auth", "status"], { quiet: true });
if (run("uvx", ["--version"], { quiet: true, allowFailure: true }) === undefined) {
  fail("uvx is missing. Install uv (https://docs.astral.sh/uv/), which runs the disk image builder.");
}
// The update is rehearsed from the newest published release before this one, a beta or a stable one. The first
// release has none, so it skips the rehearsal.
const releases = JSON.parse(run("gh", ["release", "list", "--repo", repository, "--limit", "100",
  "--json", "tagName,isDraft"], { quiet: true }))
  .filter(release => !release.isDraft && versionPattern.test(release.tagName.slice(1)) && release.tagName.startsWith("v"))
  .map(release => release.tagName.slice(1))
  .sort(compareVersions);
if (!dryRun && releases.includes(version)) fail(`${tag} is already public.`);
const previous = releases.filter(candidate => compareVersions(candidate, version) < 0).at(-1);

// The README and the site are written by hand, so a release asks for a look at the ones that did not follow What's new. A
// release that resumes passed here before.
if (previous && !resuming && !args.includes("--pages-checked")) {
  const pages = pagesToRead(run("git", ["diff", "--name-only", `v${previous}`, "HEAD"], { quiet: true }).split("\n"));
  if (pages.length) {
    const unread = `What's new changed since ${previous}, and ${pages.join(" and ")} did not`;
    if (dryRun) console.log(`Note: ${unread}. A release needs them read first.`);
    else fail(`${unread}.\nSee what is new with \`git diff v${previous} HEAD -- src/app/changelog.ts\`, and read them. Correct what is no longer true, or run the release again with --pages-checked when all of it still is.`);
  }
}

if (!run("security", ["find-identity", "-v", "-p", "codesigning"], { quiet: true }).includes(local.signingIdentity)) {
  fail("the signing identity in `.release.local.json` is not in the keychain.");
}
const sysroot = run("rustc", ["--print", "sysroot"], { env: buildEnvironment, quiet: true });
for (const { triple } of targets) {
  if (!fs.existsSync(path.join(sysroot, "lib/rustlib", triple))) {
    fail(`the Rust toolchain has no ${triple} target. Set \`rustHome\` in \`.release.local.json\` or add the target.`);
  }
}

// The key must be the one earlier releases used, or installed copies reject the update.
const keyOutput = run("security", ["find-generic-password", "-s", local.updaterKeyService, "-w"],
  { quiet: true, allowFailure: true });
if (!keyOutput) fail("could not read the updater key from the keychain.");
const updaterKey = JSON.parse(keyOutput);
const configuredKey = JSON.parse(read("src-tauri/tauri.conf.json")).plugins.updater.pubkey;
// Releases before Windows kept the updater in the file of macOS.
const updaterOf = tag => ["tauri.conf.json", "tauri.macos.conf.json"]
  .map(file => JSON.parse(run("git", ["show", `${tag}:src-tauri/${file}`], { quiet: true })).plugins?.updater)
  .find(Boolean);
const previousKey = previous ? updaterOf(`v${previous}`).pubkey : configuredKey;
if (updaterKey.publicKey !== configuredKey || configuredKey !== previousKey) {
  fail(previous ? `the updater key must match the one release ${previous} used.` : "the updater key must match the configured one.");
}
// A picture that shows an older interface is a page that says something false, and taking them again is not work of a release.
if (!picturesAreCurrent(root)) {
  const old = "the interface changed after the pictures of the README, the site and Help";
  if (dryRun) console.log(`Note: ${old}. A release needs them taken again: \`npm run pictures\`.`);
  else fail(`${old}. Run \`npm run pictures\`, look at the ones that changed, and commit them.`);
}
if (run("xcrun", ["notarytool", "history", "--keychain-profile", local.notaryProfile, "--output-format", "json"],
  { quiet: true, allowFailure: true }) === undefined) {
  fail("Apple does not answer to the notary profile in `.release.local.json`, or this Mac has no network.");
}
// Reuse accepted apps only when the entire source tree matches.
const tree = run("git", ["rev-parse", "HEAD^{tree}"], { quiet: true });
const stageSource = path.join(stage, "source.txt");
const kept = fs.existsSync(stageSource) && fs.readFileSync(stageSource, "utf8") === tree;
console.log(previous ? `Checks passed. The update will be rehearsed from ${previous}.`
  : "Checks passed. This is the first release, so there is no update to rehearse.");

// ---------------------------------------------------------------------------------------------- version

if (resuming) {
  step(`Continue the release of ${version}`);
  console.log("The version commit of an earlier run is here. This run goes on from it.");
} else if (!dryRun) {
  step(`Set the version to ${version}`);
  for (const [file, text, count] of versionFiles) {
    const content = read(file);
    const [from, to] = [text(current), text(version)];
    // The lock file repeats other packages' versions, so only its first entries belong to this app.
    const scope = file === "package-lock.json" ? content.slice(0, 400) : content;
    if (scope.split(from).length - 1 !== count) fail(`${file} does not hold version ${current} as expected.`);
    fs.writeFileSync(path.join(root, file), scope.split(from).join(to) + content.slice(scope.length));
  }
  run("git", ["add", ...versionFiles.map(([file]) => file)]);
  run("git", ["commit", "--quiet", "-m", `chore: release ${version}`]);
  // Main takes it at once, so what is committed there meanwhile comes after it.
  try {
    takeVersionCommit({ root, checkout });
  } catch (error) {
    fail(error.message);
  }
}

// ---------------------------------------------------------------------------------------------- test

const sha = run("git", ["rev-parse", "HEAD"], { quiet: true });
if (!dryRun) {
  step("Start checks and packages on GitHub");
  run("git", ["push", "--quiet", "origin", `HEAD:refs/heads/${candidate(sha)}`]);
  console.log(`https://github.com/${repository}/actions?query=branch%3A${candidate(sha)}`);
}
step(dryRun ? "Build and test" : "Build the pages");
fs.mkdirSync(buildTarget, { recursive: true });
console.log(`Building in ${buildTarget}.`);
run("npm", ["run", "--silent", "build"]);
if (dryRun) {
  const sources = sourceKey(root);
  if (passed("tests", sources, buildEnvironment)) {
    console.log("The tests passed for these same sources, so they do not run again.");
  } else {
    run("npm", ["run", "--silent", "test:web"], { quiet: true });
    await runTests(buildEnvironment);
    remember("tests", sources, buildEnvironment);
  }
} else {
  console.log("Check tests this commit on GitHub. The release stops before it packages anything if it does not pass.");
}

// ---------------------------------------------------------------------------------------------- build

if (!kept) fs.rmSync(stage, { recursive: true, force: true });
fs.rmSync(packages, { recursive: true, force: true });
fs.rmSync(path.join(stage, "rehearsal"), { recursive: true, force: true });
fs.mkdirSync(packages, { recursive: true });
// The version commit of this run came after the look above, so its files are named again.
fs.writeFileSync(stageSource, run("git", ["rev-parse", "HEAD^{tree}"], { quiet: true }));

async function downloadPackages() {
  step("Verify and download Windows and Ubuntu packages");
  await collectPackages(sha, packages, dryRun).catch(error => fail(error.message));
}

// A rehearsal requires existing artifacts. Check them before compiling or sending builds to Apple.
if (dryRun) await downloadPackages();
const notarizations = [];
for (const { arch, triple } of targets) {
  step(`Build ${arch}`);
  const app = path.join(stage, arch, "Lazy Worker.app");
  // It exists once Apple accepted the app of these sources.
  const accepted = path.join(stage, arch, "accepted");
  if (fs.existsSync(accepted)) {
    run("codesign", ["--verify", "--deep", "--strict", app], { quiet: true });
    run("xcrun", ["stapler", "validate", "-q", app], { quiet: true });
    console.log(`${arch}: an earlier run built it and Apple accepted it.`);
    continue;
  }
  fs.rmSync(path.join(stage, arch), { recursive: true, force: true });
  // Both targets embed the pages built and checked above.
  await runAsync("npm", ["run", "--silent", "tauri", "--", "build", "--target", triple, "--bundles", "app",
    "--config", JSON.stringify({ build: { beforeBuildCommand: "" } }), "--", "--locked"],
    { env: { ...buildEnvironment, ...crossBuild(triple) }, quiet: true }).catch(error => fail(`the ${arch} app was not built. ${error.message}`));
  const built = path.join(buildTarget, triple, "release/bundle/macos/Lazy Worker.app");
  fs.mkdirSync(path.dirname(app), { recursive: true });
  run("ditto", [built, app]);
  // Tauri signed the Meetings helpers again without their entitlements. Sign them with their own, then the app.
  signMeetingHelpers(app, local.signingIdentity);

  if (plist(app, "CFBundleShortVersionString") !== version) fail(`the ${arch} app is not version ${version}.`);
  if (plist(app, "CFBundleIdentifier") !== identifier) fail(`the ${arch} app has another identifier.`);
  run("codesign", ["--verify", "--deep", "--strict", app], { quiet: true });
  for (const name of ["lazy-worker", "activity-helper", "app-mirror-helper"]) {
    const binary = path.join(app, "Contents/MacOS", name);
    const details = report("codesign", "-dv", "--verbose=4", binary);
    if (run("lipo", ["-archs", binary], { quiet: true }) !== arch) fail(`${name} for ${arch} has another architecture.`);
    if (!details.includes(`Authority=${local.signingIdentity}`)) fail(`${name} for ${arch} lacks the Developer ID signature.`);
    if (!/CodeDirectory.*runtime/.test(details)) fail(`${name} for ${arch} lacks the hardened runtime.`);
    const entitlements = run("codesign", ["-d", "--entitlements", "-", "--xml", binary], { quiet: true });
    const loosened = unsafeEntitlements.filter(key => entitlements.includes(key));
    if (loosened.length) fail(`${name} for ${arch} has entitlements that weaken the hardened runtime: ${loosened.join(", ")}.`);
    // The app holds exactly the microphone entitlement (the capture helper it starts is attributed to it); its Activity and mirror helpers none.
    const wanted = name === "lazy-worker" ? appEntitlements.allowed : [];
    const heldKeys = [...entitlements.matchAll(/<key>([^<]+)<\/key>/g)].map(match => match[1]).sort();
    if (JSON.stringify(heldKeys) !== JSON.stringify([...wanted].sort())) {
      fail(`${name} for ${arch} must hold ${wanted.join(", ") || "no entitlement"}, and holds ${heldKeys.join(", ") || "none"}.`);
    }
    if (!/minos 12\.0/.test(run("xcrun", ["vtool", "-show-build", binary], { quiet: true }))) {
      fail(`${name} for ${arch} does not target macOS 12.0.`);
    }
  }
  // The Meetings helpers hold exactly their own entitlements: the sandbox for the three model helpers, the microphone for the capture
  // helper. Neither loosens the hardened runtime. They target macOS 14.2, and Intel gets stubs of the model helpers.
  for (const helper of meetingHelpers) {
    const binary = path.join(app, "Contents/MacOS", helper.name);
    const details = report("codesign", "-dv", "--verbose=4", binary);
    if (!details.includes(`Authority=${local.signingIdentity}`)) fail(`${helper.name} for ${arch} lacks the Developer ID signature.`);
    if (!/CodeDirectory.*runtime/.test(details)) fail(`${helper.name} for ${arch} lacks the hardened runtime.`);
    if (run("lipo", ["-archs", binary], { quiet: true }) !== arch) fail(`${helper.name} for ${arch} has another architecture.`);
    if (!/minos 14\.2\b/.test(run("xcrun", ["vtool", "-show-build", binary], { quiet: true }))) {
      fail(`${helper.name} for ${arch} does not target macOS 14.2.`);
    }
    if (!/Info\.plist entries=/.test(details)) fail(`${helper.name} for ${arch} lost its embedded Info.plist.`);
    if (!details.includes(`Identifier=${helper.identifier}\n`)) fail(`${helper.name} for ${arch} has another identifier.`);
    const entitlements = run("codesign", ["-d", "--entitlements", "-", "--xml", binary], { quiet: true });
    const held = [...entitlements.matchAll(/<key>([^<]+)<\/key>/g)].map(match => match[1]).sort();
    if (JSON.stringify(held) !== JSON.stringify([...helper.allowed].sort())) {
      fail(`${helper.name} for ${arch} must hold exactly ${helper.allowed.join(", ")}, and holds ${held.join(", ") || "none"}.`);
    }
  }
  console.log(`${arch}: version, identifier, architecture, signature, hardened runtime, entitlements and macOS 12.0 (the Meetings helpers 14.2) verified.`);

  // Apple checks this build while the next one compiles.
  const upload = path.join(stage, `notarize-${arch}.zip`);
  run("ditto", ["-c", "-k", "--keepParent", app, upload]);
  console.log(`${arch}: sent to Apple for notarization.`);
  notarizations.push(notarize(upload, app, `the ${arch} app`).then(() => {
    fs.rmSync(upload);
    if (!report("spctl", "-a", "-vv", app).includes("Notarized Developer ID")) {
      fail(`Gatekeeper does not accept the ${arch} app as notarized.`);
    }
    fs.writeFileSync(accepted, "");
    console.log(`${arch}: accepted by Apple, stapled, and accepted by Gatekeeper.`);
  }));
}
// The rehearsal needs the last release and the real updater. Both get ready while GitHub and Apple answer.
const rehearsal = path.join(stage, "rehearsal");
const verifierTarget = path.join(buildTarget, "release-verifier");
if (previous) fs.mkdirSync(rehearsal, { recursive: true });
const rehearsalReady = previous && Promise.all([
  runAsync("gh", ["release", "download", `v${previous}`, "--repo", repository, "--pattern", "*.zip", "--dir", rehearsal], { quiet: true }),
  runAsync("cargo", ["build", "--quiet", "--locked", "--release", "--manifest-path", "scripts/release-verifier/Cargo.toml"],
    { env: { ...buildEnvironment, CARGO_TARGET_DIR: verifierTarget }, quiet: true }),
]).catch(error => fail(`the update rehearsal could not be prepared. ${error.message}`));
if (!dryRun) await downloadPackages();
step("Wait for the notarization of the apps");
await Promise.all(notarizations);

// ---------------------------------------------------------------------------------------------- package

step("Package");
const images = [];
const manifest = {
  version,
  notes: summary ?? `Dry run of ${version}.`,
  pub_date: new Date().toISOString().replace(/\.\d+Z$/, "Z"),
  platforms: {},
};
/** Signs what the updater downloads with the key that the app checks, and names it in the manifest. */
const offer = (platform, file) => {
  run(path.join(root, "node_modules/.bin/tauri"), ["signer", "sign", "--app-version", version, file], {
    env: { TAURI_SIGNING_PRIVATE_KEY: updaterKey.privateKey, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: updaterKey.password ?? "" },
    quiet: true,
  });
  manifest.platforms[platform] = {
    signature: fs.readFileSync(`${file}.sig`, "utf8").trim(),
    url: `https://github.com/${repository}/releases/download/${tag}/${path.basename(file)}`,
  };
};
for (const { arch, platform } of targets) {
  const app = path.join(stage, arch, "Lazy Worker.app");
  // The ZIP is for people. The tarball holds the stapled app for the updater.
  run("ditto", ["-c", "-k", "--keepParent", app, artifact(arch, "zip")]);
  run("/usr/bin/tar", ["--disable-copyfile", "-czf", artifact(arch, "app.tar.gz"), "-C", path.dirname(app), path.basename(app)]);
  offer(platform, artifact(arch, "app.tar.gz"));
  // The disk image is for people who install by dragging the app to Applications.
  // Its name has no version, so a link to the latest release always finds it.
  // dmgbuild lays out the window: the background with Miga, and each icon on its pad.
  fs.rmSync(diskImage(arch), { force: true });
  run("uvx", ["--from", diskImageBuilder, "dmgbuild", "-s", path.join(diskImageSource, "settings.py"),
    "-D", `app=${app}`, "-D", `background=${path.join(diskImageSource, "background.png")}`, "Lazy Worker", diskImage(arch)],
  { quiet: true });
  // The copy inside the image must still be the signed and stapled app.
  const mounted = run("hdiutil", ["attach", "-nobrowse", "-readonly", diskImage(arch)], { quiet: true })
    .split("\n").at(-1).split("\t").at(-1).trim();
  const copy = path.join(mounted, path.basename(app));
  const intact = run("codesign", ["--verify", "--deep", "--strict", copy], { quiet: true, allowFailure: true }) !== undefined
    && run("xcrun", ["stapler", "validate", "-q", copy], { quiet: true, allowFailure: true }) !== undefined
    && fs.existsSync(path.join(mounted, ".background.tiff"));
  // Spotlight or a security scan can hold a new volume for a moment, so the eject is tried again before it is forced.
  const ejected = [1, 2, 3, 4, 5].some(attempt => {
    if (attempt > 1) run("sleep", ["2"]);
    return run("hdiutil", ["detach", "-quiet", mounted], { quiet: true, allowFailure: true }) !== undefined;
  });
  if (!ejected) run("hdiutil", ["detach", "-quiet", "-force", mounted], { quiet: true });
  if (!intact) fail(`the ${arch} disk image lost the app's signature, its notarization ticket, or its background.`);
  run("codesign", ["--sign", local.signingIdentity, "--timestamp", diskImage(arch)], { quiet: true });
  // The two disk images wait for Apple together.
  images.push(notarize(diskImage(arch), diskImage(arch), `the ${arch} disk image`).then(() => {
    if (!report("spctl", "-a", "-t", "open", "--context", "context:primary-signature", "-vv", diskImage(arch))
      .includes("Notarized Developer ID")) {
      fail(`Gatekeeper does not accept the ${arch} disk image as notarized.`);
    }
  }));
}
for (const { arch, platform } of windowsTargets) offer(platform, path.join(packages, windowsInstaller(arch)));
for (const { arch, platform } of linuxTargets) offer(platform, path.join(packages, linuxPackage(arch)));
// Stapling changes a disk image, so its checksum is taken once Apple answered for both.
await Promise.all(images);
fs.writeFileSync(path.join(packages, "latest.json"), JSON.stringify(manifest, null, 2) + "\n");
const checksums = targets.flatMap(({ arch }) => [diskImage(arch), artifact(arch, "zip"), artifact(arch, "app.tar.gz")])
  .concat(windowsTargets.map(({ arch }) => path.join(packages, windowsInstaller(arch))))
  .concat(linuxTargets.map(({ arch }) => path.join(packages, linuxPackage(arch))))
  .map(file => `${sha256(file)}  ${path.basename(file)}`).join("\n") + "\n";
fs.writeFileSync(path.join(packages, "SHA256SUMS.txt"), checksums);
console.log(fs.readdirSync(packages).sort().join("\n"));

// ---------------------------------------------------------------------------------------------- rehearsal

if (previous) {
  step(`Rehearse the update from ${previous}`);
  await rehearsalReady;
  const verifier = path.join(verifierTarget, "release/lazy-worker-release-verification");

  const server = createServer((request, response) => {
    const name = path.basename(request.url ?? "");
    if (name === "latest.json") {
      // The published manifest points at GitHub. The rehearsal serves the same signatures from here.
      const { port } = server.address();
      const platforms = Object.fromEntries(Object.entries(manifest.platforms).map(([platform, entry]) =>
        [platform, { signature: entry.signature, url: `http://127.0.0.1:${port}/${path.basename(entry.url)}` }]));
      response.end(JSON.stringify({ version, platforms }));
    } else if (fs.existsSync(path.join(packages, name))) {
      fs.createReadStream(path.join(packages, name)).pipe(response);
    } else {
      response.writeHead(404).end();
    }
  });
  await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
  try {
    const endpoint = `http://127.0.0.1:${server.address().port}/latest.json`;
    for (const { arch, platform } of targets) {
      const install = path.join(rehearsal, arch);
      fs.mkdirSync(install);
      run("ditto", ["-x", "-k", path.join(rehearsal, `Lazy-Worker-${previous}-macos-${arch}.zip`), install]);
      const app = path.join(install, "Lazy Worker.app");
      const binary = path.join(app, "Contents/MacOS/lazy-worker");
      if (plist(app, "CFBundleShortVersionString") !== previous) fail(`the ${arch} baseline is not version ${previous}.`);
      await runAsync(verifier, [path.join(root, "src-tauri/tauri.conf.json"), previous, binary, platform, endpoint, version])
        .catch(error => fail(`the ${arch} update rehearsal failed: ${error.message}`));
      if (plist(app, "CFBundleShortVersionString") !== version) fail(`the ${arch} rehearsal did not install ${version}.`);
      for (const name of ["lazy-worker", "activity-helper", "app-mirror-helper"]) {
        const installed = fs.readFileSync(path.join(app, "Contents/MacOS", name));
        if (!installed.equals(fs.readFileSync(path.join(stage, arch, "Lazy Worker.app/Contents/MacOS", name)))) {
          fail(`${name} installed by the ${arch} rehearsal differs from the built one.`);
        }
      }
      run("codesign", ["--verify", "--deep", "--strict", app], { quiet: true });
      run("xcrun", ["stapler", "validate", "-q", app], { quiet: true });
      console.log(`${arch}: the updater installed ${version} over ${previous}, signed, stapled and byte for byte.`);
    }
  } finally {
    server.close();
  }
}

// ---------------------------------------------------------------------------------------------- publish

if (dryRun) {
  step("Dry run complete");
  dropBuild();
  console.log(`Packages are in ${path.relative(root, packages)}. Nothing was committed, tagged or published.`);
  process.exit(0);
}

step("Publish a draft");
const notes = path.join(stage, "release-notes.md");
fs.writeFileSync(notes, `${summary}
${isBeta(version) ? "\nThis is a beta: new features first, before they are fully tested. Choose **Beta** in Settings › About to get betas, and go back to the stable version there at any time.\n" : ""}
If you use an earlier Lazy Worker, choose **Restart to update** when the update appears. To install it for the first time, download **Lazy-Worker-apple-silicon.dmg** or **Lazy-Worker-intel.dmg**, open it, and drag **Lazy Worker** to Applications. The [README](https://github.com/${repository}#install) shows how to tell which Mac you have. Every Mac package is signed with Developer ID and notarized.
\nOn Windows 11, download **${windowsInstaller("x64")}**, or **${windowsInstaller("arm64")}** for a device with an ARM processor, and open it. Windows can say that it does not know the publisher, because the installer has no Windows certificate yet: choose **More info**, then **Run anyway**. If Smart App Control is on, Windows blocks it and cannot allow a single app. This version is still being tested: the [README](https://github.com/${repository}#windows) says how far.\n\nOn Ubuntu 26.04, download **${linuxPackage("x64")}**, or **${linuxPackage("arm64")}** for a device with an ARM processor, and open it with App Center. This version is still being tested: the [README](https://github.com/${repository}#ubuntu-2604) says how far.\n`);
if (!tagged) run("git", ["tag", "-a", tag, "-m", `Lazy Worker ${version}`]);
// Main may already be there with this commit and later ones.
run("git", ["fetch", "--quiet", "origin", "main"], { quiet: true });
const pushed = run("git", ["merge-base", "--is-ancestor", "HEAD", "origin/main"], { quiet: true, allowFailure: true }) !== undefined;
run("git", ["push", "--atomic", "--quiet", "origin", ...(pushed ? [] : ["HEAD:refs/heads/main"]), tag]);
const existing = run("gh", ["release", "view", tag, "--repo", repository, "--json", "isDraft,url"], { quiet: true, allowFailure: true });
const files = fs.readdirSync(packages).map(file => path.join(packages, file));
let url;
if (existing) {
  const draft = JSON.parse(existing);
  if (!draft.isDraft) fail(`${tag} is already public.`);
  run("gh", ["release", "upload", tag, "--repo", repository, "--clobber", ...files], { quiet: true });
  url = draft.url;
} else {
  url = run("gh", ["release", "create", tag, "--repo", repository, "--verify-tag", "--draft",
    ...(isBeta(version) ? ["--prerelease"] : []),
    "--title", `Lazy Worker ${version}`, "--notes-file", notes, "--generate-notes",
    ...files], { quiet: true });
}
dropBuild();
console.log(`Draft ready: ${url}\nReview the notes, then run \`npm run release -- publish ${version}\`. It publishes the draft and moves the beta channel.`);
