import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { publish } from "./release-publish.mjs";

const version = "1.2.3-beta.2";
const tag = "v" + version;
const installers = ["Lazy-Worker-apple-silicon.dmg", "Lazy-Worker-intel.dmg"];
const linux = "Lazy-Worker-linux-x64.deb";
const hash = text => createHash("sha256").update(text).digest("hex");
const asset = (name, text) => ({ name, state: "uploaded", size: Buffer.byteLength(text), digest: "sha256:" + hash(text) });

function fixture() {
  const files = new Map(installers.map(name => [name, name]));
  const platforms = {};
  for (const cpu of ["aarch64", "x86_64"]) {
    const arch = cpu === "aarch64" ? "arm64" : "x64";
    const mac = `Lazy-Worker-${version}-macos-${arch === "x64" ? cpu : arch}`;
    files.set(mac + ".zip", mac);
    for (const [system, name] of [
      ["darwin", mac + ".app.tar.gz"], ["windows", `Lazy-Worker-windows-${arch}-setup.exe`], ["linux", `Lazy-Worker-linux-${arch}.deb`],
    ]) {
      files.set(name, name);
      platforms[system + "-" + cpu] = { url: `https://github.com/example/app/releases/download/${tag}/${name}`, signature: "signed-" + name };
    }
  }
  files.set("SHA256SUMS.txt", Array.from(files, ([name, text]) => hash(text) + "  " + name).join("\n"));
  for (const { url, signature } of Object.values(platforms)) files.set(path.basename(url) + ".sig", signature);
  files.set("latest.json", JSON.stringify({ version, platforms }));
  const release = { isDraft: true, assets: Array.from(files, ([name, text]) => asset(name, text)) };
  const channel = new Map();
  const events = [];
  const run = (command, [group, action, target, ...args]) => {
    assert.equal(command, "gh");
    assert.equal(group, "release");
    if (action === "view") return JSON.stringify(target === tag ? release : { assets: [...channel.values()] });
    if (action === "edit") {
      events.push("publish");
      release.isDraft = false;
    } else if (action === "list") return JSON.stringify([{ tagName: tag }]);
    else if (action === "download") {
      if (target !== tag) return files.get("latest.json");
      for (const [i, arg] of args.entries()) {
        if (arg === "--pattern") fs.writeFileSync(path.join(args[args.indexOf("--dir") + 1], args[i + 1]), files.get(args[i + 1]));
      }
    } else if (action === "upload") {
      const names = args.slice(0, args.indexOf("--clobber")).map(file => path.basename(file));
      events.push(names);
      for (const name of names) channel.set(name, asset(name, files.get(name)));
    } else assert.fail(action);
    return "";
  };
  const options = {
    run, fail: message => assert.fail(message), step: () => {}, versionPattern: /^\d+\.\d+\.\d+-beta\.\d+$/,
    compareVersions: (a, b) => a.localeCompare(b), isBeta: () => true, buildTarget: os.tmpdir(), repository: "example/app",
    betaChannel: "channel-beta", installers, requireChecks: actual => { assert.equal(actual, tag); events.push("checks"); },
  };
  return { release, channel, events, options, go: () => publish(version, options) };
}

test("a draft requires every asset and correct checksums before publication", () => {
  for (const name of [linux, linux + ".sig", ...installers]) {
    const { release, events, go } = fixture();
    release.assets = release.assets.filter(item => item.name !== name);
    assert.throws(go, /missing a complete/);
    assert.deepEqual(events, []);
  }
  const { release, events, go } = fixture();
  release.assets.find(item => item.name === linux).digest = "sha256:" + hash("other");
  assert.throws(go, /wrong checksum/);
  assert.deepEqual(events, []);
});

test("a failed check prevents publishing the draft or changing the channel", () => {
  const { events, options, go } = fixture();
  options.requireChecks = () => { throw Error("CI failed"); };
  assert.throws(go, /CI failed/);
  assert.deepEqual(events, []);
});

test("publish verifies installers before the manifest, then repairs only missing or stale links on retry", () => {
  const { events, channel, go } = fixture();
  assert.equal(go(), true);
  assert.deepEqual(events.slice(0, 2), ["checks", "publish"]);
  assert.equal(events[2].length, 6);
  assert.deepEqual(events[3], ["latest.json"]);
  events.length = 0;
  channel.delete(linux);
  channel.set(installers[0], asset(installers[0], "old"));
  assert.equal(go(), true);
  assert.deepEqual(events, [[installers[0], linux]]);
  assert.equal(go(), true);
  assert.equal(events.length, 1);
});

test("retry never replaces a newer channel or ignores a failed manifest download", () => {
  const { options, channel, events, release, go } = fixture();
  release.isDraft = false;
  channel.set("latest.json", asset("latest.json", "new"));
  const run = options.run;
  options.run = (cmd, args) => args[1] === "download" && args[2] === "channel-beta" ? '{"version":"1.2.3-beta.3"}' : run(cmd, args);
  assert.equal(go(), false);
  options.run = (cmd, args) => {
    if (args[1] === "download" && args[2] === "channel-beta") throw Error("offline");
    return run(cmd, args);
  };
  assert.throws(go, /offline/);
  assert.deepEqual(events, []);
});

test("an interrupted installer upload leaves the manifest alone and the next publish finishes", () => {
  const { options, channel, events, go } = fixture();
  const run = options.run;
  options.run = (cmd, args) => {
    const result = run(cmd, args);
    if (args[1] === "upload") channel.delete(linux);
    return result;
  };
  assert.throws(go, /did not receive/);
  assert.equal(channel.has("latest.json"), false);
  options.run = run;
  events.length = 0;
  assert.equal(go(), true);
  assert.deepEqual(events, [[linux], ["latest.json"]]);
});
