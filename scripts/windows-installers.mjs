#!/usr/bin/env node
// Builds the Windows installers of Lazy Worker on a Windows device, over SSH, from this Mac.
//
//   node scripts/windows-installers.mjs [--out <folder>] [--arch x64|arm64]
//
// The device comes from `windowsBuilder` in `.release.local.json`: `ssh` is what `ssh` takes to reach it (options, then
// `user@address`). It needs the Visual Studio C++ build tools with their Windows SDK and Clang, Rust, and Node. It gets a
// copy of the last commit and of the built pages, in a folder of its own, and keeps its build folder between runs.
// Use this for local diagnosis. Releases use the native GitHub runners in .github/workflows/packages.yml.

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";

const root = path.resolve(import.meta.dirname, "..");

/** What a release carries for Windows. `platform` is the name that the updater asks for. */
export const windowsTargets = [
  { arch: "x64", triple: "x86_64-pc-windows-msvc", platform: "windows-x86_64" },
  { arch: "arm64", triple: "aarch64-pc-windows-msvc", platform: "windows-aarch64" },
];

/** Its name has no version, so a link to the latest release always finds it. */
export const windowsInstaller = arch => `Lazy-Worker-windows-${arch}-setup.exe`;

const folder = "C:\\lazy-worker-build";
const output = { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"], maxBuffer: 64 * 1024 * 1024 };

/** Runs PowerShell on the device of `builder`, and copies files to and from it. */
function reach(builder) {
  if (!Array.isArray(builder?.ssh) || !builder.ssh.length) throw new Error("`windowsBuilder.ssh` is not a list of `ssh` arguments.");
  const ssh = builder.ssh.map(part => part.replace(/^~(?=\/)/, process.env.HOME));
  const [options, host] = [ssh.slice(0, -1), ssh.at(-1)];
  /** Runs a script there. Its errors come back as text, because PowerShell writes them as XML to an `ssh`. */
  const there = script => {
    const whole = `$ProgressPreference = 'SilentlyContinue'; $ErrorActionPreference = 'Stop'
      try { ${script} } catch { [Console]::Out.WriteLine("$_"); exit 1 }`;
    try {
      execFileSync("ssh", ["-o", "ConnectTimeout=15", ...options, host, "powershell", "-NoProfile", "-NonInteractive", "-EncodedCommand",
        Buffer.from(whole, "utf16le").toString("base64")], { ...output, stdio: ["ignore", "pipe", "ignore"] });
    } catch (error) {
      throw new Error(error.stdout?.trim() || `\`ssh ${host}\` failed with code ${error.status}.`);
    }
  };
  return { host, there, copy: (from, to) => execFileSync("scp", ["-q", ...options, from, to], output) };
}

/** Throws when the device is off or lacks what a build needs. A release calls it first. */
export function checkWindowsBuilder(builder) {
  reach(builder).there(`$env:Path = "$env:USERPROFILE\\.cargo\\bin;$env:Path"
    foreach ($tool in 'rustup', 'cargo', 'npx', 'tar') { if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { throw "$tool is missing there" } }
    Resolve-DnsName registry.npmjs.org | Out-Null`);
}

/**
 * Builds the installer of each target from the commit `ref` and the pages in `dist`, and puts them in `out`. Returns the
 * targets that it built. Throws when one fails.
 */
export function buildWindowsInstallers({ builder, out, ref = "HEAD", targets = windowsTargets }) {
  const { host, there, copy } = reach(builder);
  const cli = JSON.parse(fs.readFileSync(path.join(root, "node_modules/@tauri-apps/cli/package.json"), "utf8")).version;

  const work = fs.mkdtempSync(path.join(os.tmpdir(), "lazy-worker-windows-"));
  try {
    execFileSync("git", ["archive", "--format=tar.gz", "-o", path.join(work, "source.tgz"), ref], { ...output, cwd: root });
    execFileSync("/usr/bin/tar", ["--disable-copyfile", "-czf", path.join(work, "pages.tgz"), "-C", root, "dist"], output);
    // The pages are built already, by the same command that every other build uses.
    fs.writeFileSync(path.join(work, "build.json"), JSON.stringify({ build: { beforeBuildCommand: "" } }));
    there(`New-Item -ItemType Directory -Force ${folder}\\source | Out-Null
      Get-ChildItem ${folder}\\source -Force | Remove-Item -Recurse -Force`);
    for (const file of ["source.tgz", "pages.tgz", "build.json"]) copy(path.join(work, file), `${host}:${folder.replaceAll("\\", "/")}/${file}`);
    there(`foreach ($file in 'source.tgz', 'pages.tgz') { tar -xzf ${folder}\\$file -C ${folder}\\source; if ($LASTEXITCODE) { throw "could not open $file" } }`);
    fs.mkdirSync(out, { recursive: true });
    for (const { arch, triple } of targets) {
      const bundle = `${folder}\\target\\${triple}\\release\\bundle\\nsis`;
      // `ring` needs Clang for ARM64, which the build tools keep out of `Path`.
      there(`$clang = Get-ChildItem 'C:\\Program Files*\\Microsoft Visual Studio\\*\\*\\VC\\Tools\\Llvm\\ARM64\\bin\\clang.exe', 'C:\\Program Files*\\Microsoft Visual Studio\\*\\*\\VC\\Tools\\Llvm\\bin\\clang.exe' -ErrorAction SilentlyContinue | Select-Object -First 1
        $env:Path = "$env:USERPROFILE\\.cargo\\bin;$($clang.DirectoryName);$env:Path"; $env:CI = 'true'; $env:CARGO_TARGET_DIR = '${folder}\\target'
        cmd /c 'rustup target add ${triple} 2>nul >nul'
        if ($LASTEXITCODE) { throw 'Rust has no ${triple}' }
        if (Test-Path ${bundle}) { Remove-Item ${bundle} -Recurse -Force }
        Set-Location ${folder}\\source
        cmd /c 'npx --yes @tauri-apps/cli@${cli} build --target ${triple} --bundles nsis --config ${folder}\\build.json > ${folder}\\${arch}.log 2>&1'
        if ($LASTEXITCODE) { Get-Content ${folder}\\${arch}.log -Tail 40; throw 'the ${arch} build failed' }
        Move-Item (Get-ChildItem ${bundle}\\*-setup.exe | Select-Object -First 1).FullName ${folder}\\${arch}-setup.exe -Force`);
      copy(`${host}:${folder.replaceAll("\\", "/")}/${arch}-setup.exe`, path.join(work, "setup.exe"));
      // It gets its name when it is whole, so an installer that is here is one that is done.
      fs.copyFileSync(path.join(work, "setup.exe"), path.join(out, `${windowsInstaller(arch)}.part`));
      fs.renameSync(path.join(out, `${windowsInstaller(arch)}.part`), path.join(out, windowsInstaller(arch)));
    }
    return targets;
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const option = name => { const at = process.argv.indexOf(`--${name}`); return at < 0 ? undefined : process.argv[at + 1]; };
  const local = JSON.parse(fs.readFileSync(path.join(root, ".release.local.json"), "utf8"));
  const out = path.resolve(option("out") ?? path.join(os.tmpdir(), "lazy-worker-windows-installers"));
  const targets = windowsTargets.filter(({ arch }) => !option("arch") || arch === option("arch"));
  if (!fs.existsSync(path.join(root, "dist/index.html"))) throw new Error("there are no pages yet. Run `npm run build` first.");
  for (const { arch } of buildWindowsInstallers({ builder: local.windowsBuilder, out, targets })) {
    const file = path.join(out, windowsInstaller(arch));
    console.log(`${file} ${(fs.statSync(file).size / 1024 ** 2).toFixed(1)} MB`);
  }
}
