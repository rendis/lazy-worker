#!/usr/bin/env node
// Builds, signs, notarizes, packages, rehearses and drafts a macOS release, and publishes a draft.
//
//   npm run release -- <version> --summary "One line about the release"
//   npm run release -- publish <version>
//   npm run release -- --dry-run
//
// A version is stable (1.1.0) or a beta (1.1.0-beta.1). A beta is a GitHub prerelease, so the stable channel, which reads
// the latest release, never sees it. `publish` makes a reviewed draft public and moves the beta channel: the release
// `channel-beta` holds one `latest.json`, the newest of the betas and the stable releases, which the Beta choice of the
// app reads, and that version's installers under fixed names, which the README and the site link while no stable release
// exists. A dry run does every step for the current version and stops before it changes the repository or GitHub.
// `windowsBuilder` in `.release.local.json` names the device that builds the Windows installers
// (`scripts/windows-installers.mjs`); a release needs it, and a dry run goes on without it. Local names, such as the
// signing identity, come from that file too. The Ubuntu packages build on this Mac (`scripts/linux-packages.mjs`). Nothing
// here waits for GitHub: check with `npm run verify` before.

import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import { createServer } from "node:http";
import path from "node:path";
import { linuxPackage, linuxTargets } from "./linux-packages.mjs";
import { buildWindowsInstallers, windowsInstaller, windowsTargets } from "./windows-installers.mjs";
import { appEntitlements, meetingHelpers, signMeetingHelpers } from "./sign-helpers.mjs";

const root = path.resolve(import.meta.dirname, "..");
/**
 * Every release builds in one folder outside the checkout, so a release from a fresh clone or another worktree only
 * builds what changed since the last one. Cargo decides that from the sources, and signing, notarization and the
 * rehearsal check the finished app as before. `CARGO_TARGET_DIR` picks another folder. Past `BUILD_LIMIT` the folder
 * starts over, so old versions of the dependencies never pile up.
 */
const buildTarget = path.resolve(process.env.CARGO_TARGET_DIR
  ?? path.join(process.env.HOME, "Library/Caches/lazy-worker/release-target"));
const BUILD_LIMIT = 40 * 1024 ** 3;
const identifier = "com.rendis.lazyworker";
const repository = "rendis/lazy-worker";
const targets = [
  { arch: "arm64", triple: "aarch64-apple-darwin", platform: "darwin-aarch64" },
  { arch: "x86_64", triple: "x86_64-apple-darwin", platform: "darwin-x86_64" },
];
const versionFiles = [
  ["package.json", version => `"version": "${version}"`, 1],
  ["package-lock.json", version => `"version": "${version}"`, 2],
  ["src-tauri/tauri.conf.json", version => `"version": "${version}"`, 1],
  ["src-tauri/Cargo.toml", version => `\nversion = "${version}"`, 1],
  ["src-tauri/Cargo.lock", version => `name = "lazy-worker"\nversion = "${version}"`, 1],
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
process.on("exit", () => {
  endStep();
  if (timings.length < 2) return;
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
    fail(`\`${command} ${args.join(" ")}\` failed.\n${error.stderr ?? error.message}`);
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
    const child = spawn("cargo", ["test", "--quiet", "--manifest-path", "src-tauri/Cargo.toml"],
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

/** Runs a command without blocking the process, so the local update server can answer it. */
function runAsync(command, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd: root, stdio: "inherit" });
    child.on("error", reject);
    child.on("exit", code => (code === 0 ? resolve() : reject(new Error(`${command} exited with ${code}`))));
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

/**
 * Makes the reviewed draft of `version` public, then points the beta channel at it when it is newer than what the
 * channel holds. A stable release becomes the latest release, which is what the stable channel reads.
 */
function publish(version) {
  if (!version || !versionPattern.test(version)) fail("give the version of a draft, such as 1.1.0 or 1.1.0-beta.1.");
  const tag = `v${version}`;
  run("gh", ["auth", "status"], { quiet: true });
  const release = JSON.parse(run("gh", ["release", "view", tag, "--repo", repository, "--json", "isDraft,assets"], { quiet: true }));
  if (!release.assets.some(asset => asset.name === "latest.json")) fail(`the release ${tag} has no latest.json.`);
  if (release.isDraft) {
    step(`Publish ${tag}`);
    run("gh", ["release", "edit", tag, "--repo", repository, "--draft=false",
      ...(isBeta(version) ? ["--prerelease", "--latest=false"] : ["--prerelease=false", "--latest"])], { quiet: true });
  }

  step("Move the beta channel");
  fs.mkdirSync(buildTarget, { recursive: true });
  const work = fs.mkdtempSync(path.join(buildTarget, "channel-"));
  try {
    const exists = run("gh", ["release", "view", betaChannel, "--repo", repository, "--json", "tagName"],
      { quiet: true, allowFailure: true }) !== undefined;
    if (!exists) {
      run("gh", ["release", "create", betaChannel, "--repo", repository, "--prerelease", "--latest=false", "--target", "main",
        "--title", "Beta channel", "--notes", betaChannelNotes],
      { quiet: true });
    }
    const held = path.join(work, "held");
    fs.mkdirSync(held);
    const holds = exists && run("gh", ["release", "download", betaChannel, "--repo", repository, "--pattern", "latest.json", "--dir", held],
      { quiet: true, allowFailure: true }) !== undefined;
    const current = holds ? JSON.parse(fs.readFileSync(path.join(held, "latest.json"), "utf8")).version : undefined;
    if (current && compareVersions(version, current) <= 0) {
      console.log(`The beta channel keeps ${current}, which is not older than ${version}.`);
      return;
    }
    const next = path.join(work, "next");
    fs.mkdirSync(next);
    // The manifest and the installers of this version, so the fixed download links always give the newest beta.
    const windows = windowsTargets.map(({ arch }) => windowsInstaller(arch)).filter(name => release.assets.some(asset => asset.name === name));
    const linux = linuxTargets.map(({ arch }) => linuxPackage(arch)).filter(name => release.assets.some(asset => asset.name === name));
    const files = ["latest.json", ...installers, ...windows, ...linux];
    for (const file of files) {
      run("gh", ["release", "download", tag, "--repo", repository, "--pattern", file, "--dir", next], { quiet: true });
    }
    run("gh", ["release", "upload", betaChannel, ...files.map(file => path.join(next, file)), "--repo", repository, "--clobber"], { quiet: true });
    run("gh", ["release", "edit", betaChannel, "--repo", repository, "--notes", betaChannelNotes], { quiet: true });
    console.log(`The beta channel now offers ${version}${current ? ` (it offered ${current})` : ""}.`);
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
}

if (args[0] === "publish") {
  publish(args[1]);
  console.log("\nPublished. Installed copies see the update at their next check.");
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
// A release that stopped after its version commit continues from that commit when it runs again.
const resuming = !dryRun && version === current
  && run("git", ["log", "origin/main..HEAD", "--format=%s"], { quiet: true }).split("\n").includes(`chore: release ${version}`)
  && !run("git", ["tag", "--list", `v${version}`], { quiet: true });
if (!dryRun && !resuming && compareVersions(version, current) <= 0) fail(`${version} is not newer than ${current}.`);
if (dryRun && version !== current) fail("a dry run rehearses the current version, so give no other version.");

const localFile = path.join(root, ".release.local.json");
if (!fs.existsSync(localFile)) {
  fail("`.release.local.json` is missing. Copy `scripts/release.local.example.json` and fill in your local names.");
}
const local = JSON.parse(fs.readFileSync(localFile, "utf8"));
for (const key of ["signingIdentity", "notaryProfile", "updaterKeyService"]) {
  if (!local[key]) fail(`\`.release.local.json\` has no \`${key}\`.`);
}
// The README and the site link the Windows installers of the beta channel, and installed copies update from its manifest.
if (!local.windowsBuilder && !dryRun) {
  fail("`.release.local.json` has no `windowsBuilder`, so this release would leave Windows without its installers and updates.");
}

// A release uses its own toolchain when the everyday one lacks a target.
const rustHome = local.rustHome?.replace(/^~(?=\/)/, process.env.HOME);
const buildEnvironment = {
  APPLE_SIGNING_IDENTITY: local.signingIdentity,
  CARGO_TARGET_DIR: buildTarget,
  ...(rustHome && {
    CARGO_HOME: path.join(rustHome, "cargo"),
    RUSTUP_HOME: path.join(rustHome, "rustup"),
    PATH: `${path.join(rustHome, "cargo/bin")}:${process.env.PATH}`,
  }),
};

const tag = `v${version}`;
const stage = path.join(buildTarget, "release-candidate", version);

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

step(dryRun ? `Dry run of ${version}` : `Release ${version}`);

const branch = run("git", ["rev-parse", "--abbrev-ref", "HEAD"], { quiet: true });
const dirty = run("git", ["status", "--porcelain"], { quiet: true });
if (dryRun) {
  if (dirty) console.log("Note: the working tree has changes. A release needs a clean one.");
} else {
  if (branch !== "main") fail(`releases come from main, and this is ${branch}.`);
  if (dirty) fail("the working tree has changes. Commit or stash them, so the release matches a commit.");
  run("git", ["fetch", "--quiet", "origin", "main"], { quiet: true });
  if (run("git", ["rev-list", "--count", "HEAD..origin/main"], { quiet: true }) !== "0") {
    fail("main is behind origin/main. Pull first.");
  }
  if (run("git", ["tag", "--list", tag], { quiet: true })) fail(`the tag ${tag} already exists.`);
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
const published = JSON.parse(run("gh", ["release", "list", "--repo", repository, "--limit", "100",
  "--json", "tagName,isDraft"], { quiet: true }))
  .filter(release => !release.isDraft && versionPattern.test(release.tagName.slice(1)) && release.tagName.startsWith("v"))
  .map(release => release.tagName.slice(1))
  .filter(candidate => compareVersions(candidate, version) < 0)
  .sort(compareVersions);
const previous = published.at(-1);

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
console.log(previous ? `Checks passed. The update will be rehearsed from ${previous}.`
  : "Checks passed. This is the first release, so there is no update to rehearse.");

step("Build and test");
fs.mkdirSync(buildTarget, { recursive: true });
const buildSize = Number(run("du", ["-sk", buildTarget], { quiet: true }).split(/\s/)[0]) * 1024;
if (buildSize > BUILD_LIMIT) {
  console.log(`The build folder holds ${(buildSize / 1024 ** 3).toFixed(1)} GB, so it starts over.`);
  fs.rmSync(buildTarget, { recursive: true, force: true });
  fs.mkdirSync(buildTarget, { recursive: true });
}
console.log(`Building in ${buildTarget}.`);
run("npm", ["run", "--silent", "build"]);
await runTests(buildEnvironment);

// ---------------------------------------------------------------------------------------------- version

if (resuming) {
  step(`Continue the release of ${version}`);
  console.log("The version commit of an earlier run is here and is not on GitHub yet. This run goes on from it.");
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
}

// ---------------------------------------------------------------------------------------------- build

fs.rmSync(stage, { recursive: true, force: true });
fs.mkdirSync(packages, { recursive: true });

// The Ubuntu packages build meanwhile in their own machine, by a process of their own because the steps below block this one.
const linuxStage = path.join(stage, "linux");
const linux = runAsync(process.execPath, ["scripts/linux-packages.mjs", "--out", linuxStage]).then(() => undefined, error => error);

const notarizations = [];
for (const { arch, triple } of targets) {
  step(`Build ${arch}`);
  run("npm", ["run", "--silent", "tauri", "--", "build", "--target", triple, "--bundles", "app"],
    { env: { ...buildEnvironment, ...crossBuild(triple) }, quiet: true });
  const built = path.join(buildTarget, triple, "release/bundle/macos/Lazy Worker.app");
  const app = path.join(stage, arch, "Lazy Worker.app");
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
    console.log(`${arch}: accepted by Apple, stapled, and accepted by Gatekeeper.`);
  }));
}
// Windows builds on its own device while Apple checks the apps.
if (local.windowsBuilder) {
  step("Build Windows");
  try {
    buildWindowsInstallers({ builder: local.windowsBuilder, out: packages });
  } catch (error) {
    fail(`the Windows installers were not built. ${error.message}`);
  }
} else {
  console.log("`.release.local.json` has no `windowsBuilder`, so this dry run has no Windows installers.");
}
step("Wait for the Ubuntu packages");
if (await linux) fail("the Ubuntu packages were not built. The reason is above.");
for (const { arch } of linuxTargets) fs.renameSync(path.join(linuxStage, linuxPackage(arch)), path.join(packages, linuxPackage(arch)));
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
const windows = local.windowsBuilder ? windowsTargets : [];
for (const { arch, platform } of windows) offer(platform, path.join(packages, windowsInstaller(arch)));
for (const { arch, platform } of linuxTargets) offer(platform, path.join(packages, linuxPackage(arch)));
// Stapling changes a disk image, so its checksum is taken once Apple answered for both.
await Promise.all(images);
fs.writeFileSync(path.join(packages, "latest.json"), JSON.stringify(manifest, null, 2) + "\n");
const checksums = targets.flatMap(({ arch }) => [diskImage(arch), artifact(arch, "zip"), artifact(arch, "app.tar.gz")])
  .concat(windows.map(({ arch }) => path.join(packages, windowsInstaller(arch))))
  .concat(linuxTargets.map(({ arch }) => path.join(packages, linuxPackage(arch))))
  .map(file => `${sha256(file)}  ${path.basename(file)}`).join("\n") + "\n";
fs.writeFileSync(path.join(packages, "SHA256SUMS.txt"), checksums);
console.log(fs.readdirSync(packages).sort().join("\n"));

// ---------------------------------------------------------------------------------------------- rehearsal

if (previous) {
  step(`Rehearse the update from ${previous}`);
  const rehearsal = path.join(stage, "rehearsal");
  fs.mkdirSync(rehearsal, { recursive: true });
  run("gh", ["release", "download", `v${previous}`, "--repo", repository, "--pattern", "*.zip", "--dir", rehearsal], { quiet: true });
  const verifierTarget = path.join(buildTarget, "release-verifier");
  run("cargo", ["build", "--quiet", "--release", "--manifest-path", "scripts/release-verifier/Cargo.toml"],
    { env: { ...buildEnvironment, CARGO_TARGET_DIR: verifierTarget } });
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
  console.log(`Packages are in ${path.relative(root, packages)}. Nothing was committed, tagged or published.`);
  process.exit(0);
}

step("Publish a draft");
const notes = path.join(stage, "release-notes.md");
fs.writeFileSync(notes, `${summary}
${isBeta(version) ? "\nThis is a beta: new features first, before they are fully tested. Choose **Beta** in Settings › About to get betas, and go back to the stable version there at any time.\n" : ""}
If you use an earlier Lazy Worker, choose **Restart to update** when the update appears. To install it for the first time, download **Lazy-Worker-apple-silicon.dmg** or **Lazy-Worker-intel.dmg**, open it, and drag **Lazy Worker** to Applications. The [README](https://github.com/${repository}#install) shows how to tell which Mac you have. Every Mac package is signed with Developer ID and notarized.
${windows.length ? `\nOn Windows 11, download **${windowsInstaller("x64")}**, or **${windowsInstaller("arm64")}** for a device with an ARM processor, and open it. Windows can say that it does not know the publisher, because the installer has no Windows certificate yet: choose **More info**, then **Run anyway**. If Smart App Control is on, Windows blocks it and cannot allow a single app. This version is still being tested: the [README](https://github.com/${repository}#windows) says how far.\n` : ""}\nOn Ubuntu 26.04, download **${linuxPackage("x64")}**, or **${linuxPackage("arm64")}** for a device with an ARM processor, and open it with App Center. This version is still being tested: the [README](https://github.com/${repository}#ubuntu-2604) says how far.\n`);
run("git", ["tag", "-a", tag, "-m", `Lazy Worker ${version}`]);
run("git", ["push", "--quiet", "origin", "main", tag]);
const url = run("gh", ["release", "create", tag, "--repo", repository, "--verify-tag", "--draft",
  ...(isBeta(version) ? ["--prerelease"] : []),
  "--title", `Lazy Worker ${version}`, "--notes-file", notes, "--generate-notes",
  ...fs.readdirSync(packages).map(file => path.join(packages, file))], { quiet: true });
console.log(`Draft ready: ${url}\nReview the notes, then run \`npm run release -- publish ${version}\`. It publishes the draft and moves the beta channel.`);
