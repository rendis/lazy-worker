#!/usr/bin/env node
// Builds the Ubuntu package of Lazy Worker on this Ubuntu device, for its own architecture.
//
//   node scripts/linux-package.mjs [--out <folder>] [--debug]
//
// `.github/workflows/linux-packages.yml` runs it once per architecture. The packages carry no signature: the release
// command signs them on the Mac that holds the key (`scripts/release.mjs`).

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { linuxPackage } from "./linux-packages.mjs";

const root = path.resolve(import.meta.dirname, "..");
const option = name => { const at = process.argv.indexOf(`--${name}`); return at < 0 ? undefined : process.argv[at + 1]; };
const out = path.resolve(option("out") ?? path.join(root, "linux-packages"));
const debug = process.argv.includes("--debug");
const run = (command, args, options) => execFileSync(command, args, { cwd: root, stdio: ["ignore", "inherit", "inherit"], ...options });

// `.cargo/config.toml` hides the libraries of the system from the build of macOS.
const libraries = execFileSync("pkg-config", ["--variable", "pc_path", "pkg-config"], { encoding: "utf8" }).trim();
const bundle = path.join(root, "src-tauri/target", debug ? "debug" : "release", "bundle/deb");
fs.rmSync(bundle, { recursive: true, force: true });
run("npx", ["tauri", "build", ...(debug ? ["--debug"] : []), "--bundles", "deb"], { env: { ...process.env, PKG_CONFIG_LIBDIR: libraries } });
const built = fs.readdirSync(bundle).find(name => name.endsWith(".deb"));

// For Debian, `1.0.0` is older than `1.0.0-beta.2` and newer than `1.0.0~beta.2`, so only the second lets a person
// install the stable version over a beta.
const work = fs.mkdtempSync(path.join(os.tmpdir(), "lazy-worker-deb-"));
try {
  const tree = path.join(work, "tree");
  run("dpkg-deb", ["-R", path.join(bundle, built), tree]);
  const control = path.join(tree, "DEBIAN/control");
  fs.writeFileSync(control, fs.readFileSync(control, "utf8").replace(/^(Version: [\d.]+)-/m, "$1~"));
  fs.mkdirSync(out, { recursive: true });
  const file = path.join(out, linuxPackage(process.arch));
  run("dpkg-deb", ["--root-owner-group", "-b", tree, file]);
  console.log(file);
} finally {
  fs.rmSync(work, { recursive: true, force: true });
}
