import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { linuxPackage, linuxTargets } from "./linux-packages.mjs";
import { windowsInstaller, windowsTargets } from "./windows-installers.mjs";

const digest = bytes => "sha256:" + createHash("sha256").update(bytes).digest("hex");
const uploaded = asset => asset?.state === "uploaded" && asset.size > 0;

/** Publish a complete draft. Repeating this also repairs fixed download links after an interrupted upload. */
export function publish(version, {
  run, fail, step, compareVersions, isBeta, versionPattern, buildTarget, repository, betaChannel, betaChannelNotes, installers, requireChecks,
}) {
  if (!versionPattern.test(version)) fail("give the version of a draft, such as 1.1.0 or 1.1.0-beta.1.");
  const tag = `v${version}`;
  const gh = (...args) => run("gh", ["release", ...args, "--repo", repository], { quiet: true });
  const view = name => JSON.parse(gh("view", name, "--json", "isDraft,assets"));
  const mac = arch => `Lazy-Worker-${version}-macos-${arch}`;
  const updates = new Map([
    ["darwin-aarch64", `${mac("arm64")}.app.tar.gz`], ["darwin-x86_64", `${mac("x86_64")}.app.tar.gz`],
    ...windowsTargets.map(({ platform, arch }) => [platform, windowsInstaller(arch)]),
    ...linuxTargets.map(({ platform, arch }) => [platform, linuxPackage(arch)]),
  ]);
  const binaries = [...installers, `${mac("arm64")}.zip`, `${mac("x86_64")}.zip`, ...updates.values()];
  const metadata = ["latest.json", "SHA256SUMS.txt", ...Array.from(updates.values(), name => name + ".sig")];
  const release = view(tag);
  const assets = new Map(release.assets.map(asset => [asset.name, asset]));
  for (const name of [...binaries, ...metadata]) {
    if (!uploaded(assets.get(name))) fail(`${tag} is missing a complete ${name}.`);
  }

  fs.mkdirSync(buildTarget, { recursive: true });
  const work = fs.mkdtempSync(path.join(buildTarget, "channel-"));
  const clean = () => fs.rmSync(work, { recursive: true, force: true });
  process.once("exit", clean);
  try {
    const file = name => path.join(work, name);
    const download = names => {
      gh("download", tag, "--dir", work, ...names.flatMap(name => ["--pattern", name]));
      for (const name of names) {
        const bytes = fs.readFileSync(file(name));
        const asset = assets.get(name);
        if (bytes.length !== asset.size || (asset.digest && asset.digest !== digest(bytes))) fail(`${tag} has an invalid ${name}.`);
      }
    };
    download(metadata);
    const read = name => fs.readFileSync(file(name), "utf8").trim();
    const manifest = JSON.parse(read("latest.json"));
    if (manifest.version !== version || Object.keys(manifest.platforms ?? {}).length !== updates.size) fail(`${tag} has an invalid latest.json.`);
    for (const [platform, name] of updates) {
      const entry = manifest.platforms?.[platform];
      if (entry?.url !== `https://github.com/${repository}/releases/download/${tag}/${name}`
        || !entry.signature || entry.signature !== read(name + ".sig")) fail(`${tag} has an invalid update for ${platform}.`);
    }
    const sums = new Map(read("SHA256SUMS.txt").split("\n").map(line => line.split("  ").reverse()));
    const expected = name => name === "latest.json" ? digest(fs.readFileSync(file(name))) : "sha256:" + sums.get(name);
    for (const name of binaries) {
      if (!assets.get(name).digest) download([name]);
      if ((assets.get(name).digest || digest(fs.readFileSync(file(name)))) !== expected(name)) fail(`${tag} has a wrong checksum for ${name}.`);
    }

    if (release.isDraft) {
      step(`Publish ${tag}`);
      requireChecks(tag);
      gh("edit", tag, "--draft=false", ...(isBeta(version) ? ["--prerelease", "--latest=false"] : ["--prerelease=false", "--latest"]));
    }

    step("Move the beta channel");
    const exists = run("gh", ["release", "view", betaChannel, "--repo", repository, "--json", "assets"],
      { quiet: true, allowFailure: true });
    if (exists === undefined) {
      gh("create", betaChannel, "--prerelease", "--latest=false", "--target", "main", "--title", "Beta channel", "--notes", betaChannelNotes);
    }
    let channel = exists === undefined ? [] : JSON.parse(exists).assets;
    const held = name => channel.find(asset => asset.name === name);
    if (uploaded(held("latest.json"))) {
      const current = JSON.parse(gh("download", betaChannel, "--pattern", "latest.json", "--output", "-")).version;
      if (!versionPattern.test(current)) fail("The beta channel has an invalid version.");
      if (compareVersions(version, current) < 0) return false;
    } else {
      // A failed replacement can leave no manifest. An old retry must not roll the channel back.
      const releases = JSON.parse(gh("list", "--exclude-drafts", "--limit", "100", "--json", "tagName"));
      if (releases.some(({ tagName }) => tagName.startsWith("v") && versionPattern.test(tagName.slice(1))
        && compareVersions(version, tagName.slice(1)) < 0)) return false;
    }

    // GitHub deletes the old file before uploading its replacement. Verify the installers before touching latest.json.
    const matches = name => {
      const asset = held(name);
      if (!uploaded(asset)) return false;
      if (asset.digest) return asset.digest === expected(name);
      // Older GitHub clients omit digests. Compare bytes before replacing a working link.
      const copy = file("held-" + name);
      gh("download", betaChannel, "--pattern", name, "--output", copy, "--clobber");
      return digest(fs.readFileSync(copy)) === expected(name);
    };
    const sync = names => {
      const missing = names.filter(name => !matches(name));
      if (!missing.length) return;
      const needed = missing.filter(name => !fs.existsSync(file(name)));
      if (needed.length) download(needed);
      gh("upload", betaChannel, ...missing.map(file), "--clobber");
      channel = view(betaChannel).assets;
      for (const name of names) if (!matches(name)) fail(`The beta channel did not receive ${name}. Repeat publish ${version}.`);
    };
    sync([...installers, ...windowsTargets.map(({ arch }) => windowsInstaller(arch)), ...linuxTargets.map(({ arch }) => linuxPackage(arch))]);
    sync(["latest.json"]);
    console.log(`The beta channel offers ${version}.`);
    return true;
  } finally {
    process.off("exit", clean);
    clean();
  }
}
