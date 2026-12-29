// A fresh native GitHub runner builds one installer. Only the Mac that makes the release can sign it.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import { linuxPackage } from "./linux-packages.mjs";
import { windowsInstaller, windowsTargets } from "./windows-installers.mjs";

const [system, arch] = process.argv.slice(2);
if (process.platform !== (system === "windows" ? "win32" : "linux") || process.arch !== arch) {
  throw new Error(`Expected ${system} ${arch}, got ${process.platform} ${process.arch}.`);
}
const run = (command, ...args) => execFileSync(command, args, { stdio: "inherit" });
const file = "out/" + (system === "windows" ? windowsInstaller(arch) : linuxPackage(arch));
if (system === "windows") {
  // Make the target explicit even when the runner's default Rust toolchain is emulated.
  const { triple } = windowsTargets.find(target => target.arch === arch);
  run("rustup", "target", "add", triple);
  run(process.execPath, "node_modules/@tauri-apps/cli/tauri.js", "build", "--target", triple, "--bundles", "nsis", "--", "--locked");
  const folder = `src-tauri/target/${triple}/release/bundle/nsis`;
  const installers = fs.readdirSync(folder).filter(name => name.endsWith("-setup.exe"));
  if (installers.length !== 1) throw new Error(`Expected one installer in ${folder}.`);
  fs.mkdirSync("out", { recursive: true });
  fs.renameSync(`${folder}/${installers[0]}`, file);
} else {
  run(process.execPath, "scripts/linux-package.mjs", "--out", "out");
}
if (!fs.statSync(file).size) throw new Error(`${file} is empty.`);
fs.appendFileSync(process.env.GITHUB_OUTPUT, `file=${file}\n`);
