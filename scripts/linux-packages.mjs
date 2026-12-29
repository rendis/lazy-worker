#!/usr/bin/env node
// Builds the Ubuntu packages of Lazy Worker on this Mac, one for each processor.
//
//   node scripts/linux-packages.mjs [--out <folder>] [--arch x64|arm64]
//   node scripts/linux-packages.mjs --newer-base    takes the Ubuntu and Node images of today and builds with them
//
// They compile inside a small Linux machine of Colima, `lazy-worker`, which runs the x64 tools with Rosetta. It starts it
// when it is off, turns it off at the end, and leaves the other machines and the Docker context as they are. The first
// run makes the machine and its images (`scripts/linux-packages/`), which stay. What cargo compiled goes once the packages
// are done. It needs `brew install colima docker`. `scripts/release.mjs` runs it for a release and signs what comes back.

import { execFile, execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const root = path.resolve(import.meta.dirname, "..");

/** What a release carries for Linux. `platform` is the name that the updater asks for. */
export const linuxTargets = [
  { arch: "x64", platform: "linux-x86_64", docker: "linux/amd64" },
  { arch: "arm64", platform: "linux-aarch64", docker: "linux/arm64" },
];

/** Its name has no version, so a link to the latest release always finds it. */
export const linuxPackage = arch => `Lazy-Worker-linux-${arch}.deb`;

const machine = "lazy-worker";
const docker = ["--context", `colima-${machine}`];
const container = arch => `lazy-worker-package-${arch}`;
/** Where cargo compiles. It stays while a build fails or gets stuck, so the next try goes on from it. */
const volume = arch => `lazy-worker-${arch}`;
const log = arch => `linux-${arch}.log`;
const recipe = path.join(root, "scripts/linux-packages");
const dockerfile = path.join(recipe, "Dockerfile");

/** The image that builds for `arch`. Its name says what it was made from, so one that is here needs no network. */
const image = arch => {
  const hash = createHash("sha256");
  for (const name of fs.readdirSync(recipe).sort()) hash.update(`${name}\0`).update(fs.readFileSync(path.join(recipe, name)));
  return `lazy-worker-package:${arch}-${hash.digest("hex").slice(0, 12)}`;
};
/** The exact Ubuntu that the packages build on and are checked in. */
const ubuntu = () => /^FROM (ubuntu:\S+@sha256:\w+)$/m.exec(fs.readFileSync(dockerfile, "utf8"))[1];

/** Runs `command` and rejects when it fails. */
const run = (command, args, options) => new Promise((resolve, reject) => {
  const child = spawn(command, args, options);
  child.on("error", reject);
  child.on("close", code => code ? reject(new Error(`\`${command}\` failed with code ${code}.`)) : resolve());
});

function running() {
  try {
    execFileSync("colima", ["status", machine], { stdio: "ignore" });
    return true;
  } catch (error) {
    if (error.code === "ENOENT") throw new Error("Colima is not on this Mac. Install it with `brew install colima docker`.");
    return false;
  }
}

/** How often a build is looked at, and how many looks in a row it may rest: a live one always uses the processor. */
const look = 30_000;
const rests = 3;
const tries = 6;

/**
 * Compiles `source` into the file `part`. A tool that Rosetta translates can stop for ever with its threads waiting for each
 * other (seen in `vulkan-shaders-gen`), so a build that rests is cut and goes on from what it had compiled.
 */
async function compile({ arch, docker: platform }, source, part, output) {
  const name = container(arch);
  const remove = () => execFileSync("docker", [...docker, "rm", "--force", name], { stdio: "ignore" });
  /** The seconds of processor that the build has used, or nothing when it does not say. */
  const used = () => new Promise(resolve => {
    execFile("docker", [...docker, "exec", name, "cat", "/sys/fs/cgroup/cpu.stat"], { timeout: look }, (error, text) =>
      resolve(error ? undefined : Number(/^usage_usec (\d+)/m.exec(text)?.[1]) / 1e6));
  });
  for (let attempt = 1; ; attempt += 1) {
    remove();
    const [input, result] = [fs.openSync(source, "r"), fs.openSync(part, "w")];
    let [stuck, resting, before] = [false, 0, undefined];
    fs.writeSync(output, `Building ${arch}\n`);
    const watch = setInterval(async () => {
      const now = await used();
      if (now === undefined) return;
      // Reading this takes a little of it too.
      resting = before !== undefined && now - before < 1 ? resting + 1 : 0;
      before = now;
      if (resting < rests || stuck) return;
      stuck = true;
      remove();
    }, look);
    try {
      await run("docker", [...docker, "run", "--rm", "--interactive", "--name", name, "--platform", platform,
        "--volume", `${volume(arch)}:/work`, image(arch)], { stdio: [input, result, output] });
      return;
    } catch (error) {
      if (!stuck) throw error;
      if (attempt === tries) throw new Error(`The build stopped ${tries} times without an error.`);
      console.error(`${arch}: the build got stuck, so it goes on from what it had compiled (${attempt} of ${tries}).`);
    } finally {
      clearInterval(watch);
      for (const file of [input, result]) fs.closeSync(file);
    }
  }
}

/** Makes the image of a target when it is not here yet, and drops the ones of an earlier recipe. */
async function makeImage({ arch, docker: platform }, output) {
  const name = image(arch);
  const listed = execFileSync("docker", [...docker, "images", "--format", "{{.Repository}}:{{.Tag}}", "lazy-worker-package"], { encoding: "utf8" }).split("\n");
  if (listed.includes(name)) return;
  await run("docker", [...docker, "build", "--platform", platform, "--tag", name, recipe], { stdio: ["ignore", output, output] });
  const old = listed.filter(tag => new RegExp(`:${arch}(-|$)`).test(tag));
  if (old.length) execFileSync("docker", [...docker, "image", "rm", ...old], { stdio: "ignore" });
}

/** Turns the machine on when it is off. Returns what turns it off again, which does nothing when it was on. */
function turnOn() {
  if (running()) return () => {};
  // These sizes only count when it makes the machine.
  execFileSync("colima", ["start", machine, "--activate=false", "--vm-type", "vz", "--vz-rosetta", "--mount", "none",
    "--cpus", "8", "--memory", "16", "--disk", "40"], { stdio: ["ignore", "ignore", "pipe"] });
  return () => execFileSync("colima", ["stop", machine], { stdio: "ignore" });
}

/**
 * Leaves all ready to build: the machine on, its images made, and the servers that a build asks reachable from inside. A release
 * calls it first, so what is missing shows in seconds and not after the other builds. Returns what turns the machine off.
 */
export async function prepareLinuxPackages(targets = linuxTargets) {
  const turnOff = turnOn();
  try {
    for (const target of targets) await makeImage(target, "inherit");
    const servers = ["archive.ubuntu.com", "ports.ubuntu.com", "registry.npmjs.org", "static.crates.io"];
    execFileSync("docker", [...docker, "run", "--rm", "--entrypoint", "sh", image(targets[0].arch), "-c",
      servers.map(server => `{ getent hosts ${server} >/dev/null || { echo ${server} >&2; exit 1; }; }`).join(" && ")], { stdio: ["ignore", "ignore", "pipe"] });
  } catch (error) {
    turnOff();
    const reason = error.stderr?.toString().trim();
    throw new Error(reason ? `the Ubuntu machine cannot reach ${reason}. Look at /etc/resolv.conf inside: \`colima ssh --profile ${machine}\`.` : error.message);
  }
  return turnOff;
}

/** Writes the images of today in the recipe, each by its content, so a base only changes when someone asks. */
function takeNewerBase() {
  const turnOff = turnOn();
  try {
    const text = fs.readFileSync(dockerfile, "utf8");
    const bases = new Map([...text.matchAll(/([\w.-]+:[\w.-]+)@sha256:\w+/g)].map(([whole, tag]) => [whole, tag]));
    let next = text;
    for (const [whole, tag] of bases) {
      const digest = execFileSync("docker", [...docker, "buildx", "imagetools", "inspect", tag, "--format", "{{.Manifest.Digest}}"], { encoding: "utf8" }).trim();
      next = next.replaceAll(whole, `${tag}@${digest}`);
    }
    fs.writeFileSync(dockerfile, next);
  } finally {
    turnOff();
  }
}

/** Builds the package of one target from `source`, a tar, and puts it in `out` with the log of its build. */
async function build(target, source, out) {
  const { arch, docker: platform } = target;
  const output = fs.openSync(path.join(out, log(arch)), "w");
  const part = path.join(out, `${linuxPackage(arch)}.part`);
  try {
    await makeImage(target, output);
    await compile(target, source, part, output);
    // A clean Ubuntu finds everything that the package asks for.
    const check = fs.openSync(part, "r");
    await run("docker", [...docker, "run", "--rm", "--interactive", "--platform", platform, ubuntu(), "sh", "-ec",
      "cat > /tmp/lazy-worker.deb; apt-get update; apt-get install --simulate /tmp/lazy-worker.deb"], { stdio: [check, output, output] })
      .finally(() => fs.closeSync(check));
    fs.renameSync(part, path.join(out, linuxPackage(arch)));
  } catch (error) {
    throw new Error(`${arch}: ${error.message} Its log is ${path.join(out, log(arch))}.`);
  } finally {
    fs.closeSync(output);
    fs.rmSync(part, { force: true });
  }
}

/** Deletes what cargo compiled for `targets`, which is gigabytes, and gives its room back to the Mac. */
function dropBuild(targets) {
  try {
    execFileSync("docker", [...docker, "volume", "rm", "--force", ...targets.map(({ arch }) => volume(arch))], { stdio: "ignore" });
    execFileSync("colima", ["ssh", "--profile", machine, "--", "sudo", "sh", "-c", "sync; fstrim -a"], { stdio: "ignore" });
  } catch (error) {
    // The packages are done, so this does not stop a release.
    console.error(`What the Ubuntu machine compiled is still there. ${error.message}`);
  }
}

/** Builds the package of each target from the commit `ref`, all at the same time, and puts them in `out`. */
export async function buildLinuxPackages({ out, ref = "HEAD", targets = linuxTargets }) {
  fs.mkdirSync(out, { recursive: true });
  const source = path.join(out, "source.tar");
  execFileSync("git", ["archive", "--format=tar", "-o", source, ref], { cwd: root });
  const turnOff = turnOn();
  try {
    const results = await Promise.allSettled(targets.map(target => build(target, source, out)));
    const failed = results.filter(({ status }) => status === "rejected").map(({ reason }) => reason.message);
    if (failed.length) throw new Error(failed.join("\n"));
    dropBuild(targets);
  } finally {
    fs.rmSync(source, { force: true });
    turnOff();
  }
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const option = name => { const at = process.argv.indexOf(`--${name}`); return at < 0 ? undefined : process.argv[at + 1]; };
  const out = path.resolve(option("out") ?? path.join(root, "linux-packages"));
  const targets = linuxTargets.filter(({ arch }) => !option("arch") || arch === option("arch"));
  // A release that stops ends this too, and the machine would go on compiling for nobody.
  process.on("SIGTERM", () => {
    execFileSync("docker", [...docker, "rm", "--force", ...targets.map(({ arch }) => container(arch))], { stdio: "ignore" });
    process.exit(143);
  });
  try {
    if (process.argv.includes("--newer-base")) takeNewerBase();
    await buildLinuxPackages({ out, ref: option("ref"), targets });
    console.log(`The Ubuntu packages are in ${out}.`);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
