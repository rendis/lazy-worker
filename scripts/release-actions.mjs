// Only a run in this repository for the version commit can supply files to the local signer.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import os from "node:os";
import { linuxPackage, linuxTargets } from "./linux-packages.mjs";
import { windowsInstaller, windowsTargets } from "./windows-installers.mjs";

const repository = "rendis/lazy-worker";
const api = endpoint => JSON.parse(execFileSync("gh", ["api", `repos/${repository}/${endpoint}`], { encoding: "utf8", maxBuffer: 16 * 1024 ** 2 }));
export const candidate = sha => `ci-packages-${sha}`;

export function matchingRun(runs, workflow, sha, dryRun) {
  return runs.find(item => item.head_sha === sha && item.head_repository?.full_name === repository
    && item.path === `.github/workflows/${workflow}.yml`
    && ((item.head_branch === candidate(sha) && ["push", "workflow_dispatch"].includes(item.event))
      || (dryRun && item.head_branch === "main" && item.event === "workflow_dispatch")));
}

function findRun(workflow, sha, dryRun = false) {
  const result = api(`actions/workflows/${workflow}.yml/runs?head_sha=${sha}&per_page=100`);
  return matchingRun(result.workflow_runs, workflow, sha, dryRun);
}

function succeeded(run) {
  if (run?.conclusion !== "success" || run.status !== "completed") {
    throw new Error(`A successful run is required. ${run?.html_url ?? "No matching workflow run."}`);
  }
}

/** Resolve annotated tags on GitHub. Neither the current checkout nor the latest push to main identifies a draft. */
export function requireChecks(tag) {
  const ref = api(`git/ref/tags/${tag}`).object;
  const commit = ref.type === "tag" ? api(`git/tags/${ref.sha}`).object : ref;
  if (commit.type !== "commit") throw new Error(`Expected a commit for ${tag}.`);
  for (const workflow of ["check", "packages"]) succeeded(findRun(workflow, commit.sha));
  return commit.sha;
}

export function unpack(bytes, digest, name) {
  if ("sha256:" + createHash("sha256").update(bytes).digest("hex") !== digest) {
    throw new Error(`The archive for ${name} does not match GitHub's digest.`);
  }
  // Extract one fixed filename to stdout. Never use archive paths as filesystem destinations.
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), "lazy-worker-package-"));
  try {
    const archive = path.join(folder, "download.zip");
    fs.writeFileSync(archive, bytes);
    if (execFileSync("unzip", ["-Z1", archive], { encoding: "utf8" }) !== name + "\n") {
      throw new Error(`Expected exactly ${name} in the archive.`);
    }
    const file = execFileSync("unzip", ["-p", archive, name], { maxBuffer: 256 * 1024 ** 2 });
    if (!file.length) throw new Error(`Empty installer: ${name}.`);
    return file;
  } finally {
    fs.rmSync(folder, { recursive: true, force: true });
  }
}

/** A release pushes one immutable candidate before macOS builds. A rehearsal only reads existing results. */
export async function collectPackages(sha, out, dryRun) {
  const deadline = Date.now() + 65 * 60_000;
  const runs = new Map();
  for (const workflow of dryRun ? ["packages"] : ["check", "packages"]) {
    let run;
    const start = Date.now();
    do {
      run = findRun(workflow, sha, dryRun);
      if (dryRun || run?.status === "completed" || (!run && Date.now() - start > 120_000)) break;
      await new Promise(resolve => setTimeout(resolve, 15_000));
    } while (Date.now() < deadline);
    if (!run && dryRun) throw new Error("Run Packages manually on main at this commit before rehearsing.");
    succeeded(run);
    runs.set(workflow, run.id);
  }
  const id = runs.get("packages");
  const { artifacts } = api(`actions/runs/${id}/artifacts`);
  const expected = [
    ...windowsTargets.map(({ arch }) => [`windows-${arch}`, windowsInstaller(arch)]),
    ...linuxTargets.map(({ arch }) => [`linux-${arch}`, linuxPackage(arch)]),
  ];
  for (const [key, name] of expected) {
    const matches = artifacts.filter(item => item.name === key && !item.expired);
    if (matches.length !== 1) throw new Error(`Missing or ambiguous ${key} in run ${id}. Run Packages again on the same commit.`);
    const { id: artifact, digest } = matches[0];
    const bytes = execFileSync("gh", ["api", `repos/${repository}/actions/artifacts/${artifact}/zip`], { maxBuffer: 256 * 1024 ** 2 });
    fs.writeFileSync(path.join(out, name), unpack(bytes, digest, name));
  }
}
