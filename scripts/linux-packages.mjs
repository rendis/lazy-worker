#!/usr/bin/env node
// Builds the Ubuntu packages of Lazy Worker on this Mac, one for each processor.
//
//   node scripts/linux-packages.mjs [--out <folder>] [--arch x64|arm64]
//
// They compile inside a small Linux machine of Colima, `lazy-worker`, which runs the x64 tools with Rosetta. It starts it
// when it is off, turns it off at the end, and leaves the other machines and the Docker context as they are. The first
// run makes the machine and its images (`scripts/linux-packages/`); the machine keeps what cargo compiled for the next one.
// It needs `brew install colima docker`. `scripts/release.mjs` runs it for a release and signs what comes back.

import { execFileSync, spawn } from "node:child_process";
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
const log = arch => `linux-${arch}.log`;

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

/** How long a build may write nothing. The longest step, compiling the app for x64, takes two minutes. */
const silence = 5 * 60_000;

/**
 * Compiles `source` into the file `part`. A tool that Rosetta translates can stop for ever with its threads waiting for each
 * other (seen in `vulkan-shaders-gen`), so a build that goes silent is cut and goes on once from what it had compiled.
 */
async function compile({ arch, docker: platform }, source, part, output) {
  const name = `lazy-worker-package-${arch}`;
  const remove = () => execFileSync("docker", [...docker, "rm", "--force", name], { stdio: "ignore" });
  for (let retry = true; ; retry = false) {
    remove();
    const [input, result] = [fs.openSync(source, "r"), fs.openSync(part, "w")];
    let silent = false;
    fs.writeSync(output, `Building ${arch}\n`);
    const watch = setInterval(() => {
      if (silent || Date.now() - fs.fstatSync(output).mtimeMs < silence) return;
      silent = true;
      remove();
    }, 5_000);
    try {
      await run("docker", [...docker, "run", "--rm", "--interactive", "--name", name, "--platform", platform,
        "--volume", `lazy-worker-${arch}:/work`, `lazy-worker-package:${arch}`], { stdio: [input, result, output] });
      return;
    } catch (error) {
      if (!silent) throw error;
      if (!retry) throw new Error("The build stopped twice without an error.");
      console.error(`${arch}: the build stopped, so it goes on from what it had compiled.`);
    } finally {
      clearInterval(watch);
      for (const file of [input, result]) fs.closeSync(file);
    }
  }
}

/** Builds the package of one target from `source`, a tar, and puts it in `out` with the log of its build. */
async function build(target, source, out) {
  const { arch, docker: platform } = target;
  const output = fs.openSync(path.join(out, log(arch)), "w");
  const part = path.join(out, `${linuxPackage(arch)}.part`);
  try {
    await run("docker", [...docker, "build", "--platform", platform, "--tag", `lazy-worker-package:${arch}`, path.join(root, "scripts/linux-packages")],
      { stdio: ["ignore", output, output] });
    await compile(target, source, part, output);
    // A clean Ubuntu finds everything that the package asks for.
    const check = fs.openSync(part, "r");
    await run("docker", [...docker, "run", "--rm", "--interactive", "--platform", platform, "ubuntu:26.04", "sh", "-ec",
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

/** Builds the package of each target from the commit `ref`, all at the same time, and puts them in `out`. */
export async function buildLinuxPackages({ out, ref = "HEAD", targets = linuxTargets }) {
  fs.mkdirSync(out, { recursive: true });
  const source = path.join(out, "source.tar");
  execFileSync("git", ["archive", "--format=tar", "-o", source, ref], { cwd: root });
  const on = running();
  if (!on) {
    // These sizes only count when it makes the machine.
    execFileSync("colima", ["start", machine, "--activate=false", "--vm-type", "vz", "--vz-rosetta", "--mount", "none",
      "--cpus", "8", "--memory", "16", "--disk", "40"], { stdio: ["ignore", "ignore", "pipe"] });
  }
  try {
    const results = await Promise.allSettled(targets.map(target => build(target, source, out)));
    const failed = results.filter(({ status }) => status === "rejected").map(({ reason }) => reason.message);
    if (failed.length) throw new Error(failed.join("\n"));
  } finally {
    fs.rmSync(source, { force: true });
    if (!on) execFileSync("colima", ["stop", machine], { stdio: "ignore" });
  }
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const option = name => { const at = process.argv.indexOf(`--${name}`); return at < 0 ? undefined : process.argv[at + 1]; };
  const out = path.resolve(option("out") ?? path.join(root, "linux-packages"));
  const targets = linuxTargets.filter(({ arch }) => !option("arch") || arch === option("arch"));
  try {
    await buildLinuxPackages({ out, ref: option("ref"), targets });
    console.log(`The Ubuntu packages are in ${out}.`);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
