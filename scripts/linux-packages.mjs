// The Ubuntu packages of a release. GitHub builds them (`.github/workflows/linux-packages.yml`), one device for each
// architecture, from the exact commit of the release. They come back without a signature, and the release command signs
// them here for the updater: the key never leaves this Mac.

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

/** What a release carries for Linux. `platform` is the name that the updater asks for. */
export const linuxTargets = [
  { arch: "x64", platform: "linux-x86_64" },
  { arch: "arm64", platform: "linux-aarch64" },
];

/** Its name has no version, so a link to the latest release always finds it. */
export const linuxPackage = arch => `Lazy-Worker-linux-${arch}.deb`;

/** The branch that starts the build. It lives only while a release waits for its packages. */
const branch = "release-candidate";
const workflow = "linux-packages.yml";
const wait = ms => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);

/** Asks GitHub to build the commit `ref`. It returns at once with what `take` needs. */
export function startLinuxPackages({ root, repository, ref = "HEAD" }) {
  const git = (...args) => execFileSync("git", args, { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] }).trim();
  const gh = (...args) => execFileSync("gh", [...args, "--repo", repository], { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] }).trim();
  const commit = git("rev-parse", ref);
  git("push", "--quiet", "--force", "origin", `${commit}:refs/heads/${branch}`);
  let dropped = false;
  const drop = () => {
    if (dropped) return;
    dropped = true;
    try { git("push", "--quiet", "origin", `:refs/heads/${branch}`); } catch { /* The next release replaces it. */ }
  };
  // Also when the release stops before it takes them.
  process.on("exit", drop);
  return {
    /** Waits for the build and puts the packages in `out`. Throws when it failed. */
    take(out) {
      try {
        let id;
        for (let attempt = 0; !id && attempt < 60; attempt += 1) {
          if (attempt) wait(5000);
          id = JSON.parse(gh("run", "list", "--workflow", workflow, "--branch", branch, "--commit", commit, "--limit", "1", "--json", "databaseId"))[0]?.databaseId;
        }
        if (!id) throw new Error("GitHub did not start the build.");
        execFileSync("gh", ["run", "watch", String(id), "--repo", repository, "--exit-status", "--interval", "20"], { cwd: root, stdio: ["ignore", "ignore", "inherit"] });
        fs.mkdirSync(out, { recursive: true });
        for (const { arch } of linuxTargets) {
          gh("run", "download", String(id), "--name", linuxPackage(arch), "--dir", out);
          if (!fs.existsSync(path.join(out, linuxPackage(arch)))) throw new Error(`the build has no package for ${arch}.`);
        }
      } finally {
        drop();
      }
    },
  };
}
