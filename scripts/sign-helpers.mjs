#!/usr/bin/env node
// Signs the Meetings helpers of a built app with their own entitlements, the Activity helper with none, then the app.
//
//   node scripts/sign-helpers.mjs "<Lazy Worker.app>" [identity]     (identity defaults to "-", an ad-hoc signature)
//
// Tauri signs every sidecar again when it bundles, with the app's entitlements. The sandboxed helpers then lose `app-sandbox`
// (the app refuses a helper that is not sandboxed) and the capture helper loses the microphone entitlement that the
// hardened runtime needs. So each helper is signed here, after the bundle, with its own entitlements and identifier
// (its Info.plist is a section of its binary, so it stays). The app is signed last, because its seal covers them.
// `scripts/release.mjs` calls `signMeetingHelpers`, and the local bundle path of docs/development.md runs this file.

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const root = path.resolve(import.meta.dirname, "..");

/**
 * What the app itself holds: the microphone, and nothing else. The capture helper that the app starts asks for the
 * microphone, but macOS attributes the request to the app that started it (its "responsible process"), and under the
 * hardened runtime that app needs the entitlement too: without it macOS refuses with no prompt. It is a resource-access
 * entitlement, not one that loosens the runtime. The app asks for the permission itself (`MeetingAudio::request_microphone`).
 */
export const appEntitlements = {
  file: "src-tauri/app.entitlements",
  allowed: ["com.apple.security.device.audio-input"],
};

/** What each helper may hold. The release check allows exactly these and nothing else. */
export const meetingHelpers = [
  {
    name: "meeting-capture-helper",
    identifier: "com.rendis.lazyworker.meeting-capture",
    entitlements: "src-tauri/native/capture/capture.entitlements",
    allowed: ["com.apple.security.device.audio-input"],
  },
  {
    name: "meetings-models",
    identifier: "com.rendis.lazyworker.models",
    entitlements: "src-tauri/src/platform/macos/transcriber/helper/sandbox.entitlements",
    allowed: ["com.apple.security.app-sandbox"],
  },
  {
    name: "meetings-llm",
    identifier: "com.rendis.lazyworker.llm",
    entitlements: "src-tauri/src/platform/macos/llm/helper/sandbox.entitlements",
    allowed: ["com.apple.security.app-sandbox"],
  },
  {
    name: "meetings-speakers",
    identifier: "com.rendis.lazyworker.speakers",
    entitlements: "src-tauri/src/platform/macos/speakers/helper/sandbox.entitlements",
    allowed: ["com.apple.security.app-sandbox"],
  },
];

function sign(target, identity, extra) {
  // An ad-hoc signature has no certificate, so it has no secure timestamp to ask for.
  const timestamp = identity === "-" ? "--timestamp=none" : "--timestamp";
  execFileSync("codesign", ["--force", "--options", "runtime", timestamp, "--sign", identity, ...extra, target],
    { cwd: root, stdio: ["ignore", "ignore", "inherit"] });
}

/** The identifier of the release. */
export const releaseIdentifier = JSON.parse(fs.readFileSync(path.join(root, "src-tauri/tauri.conf.json"), "utf8")).identifier;

/** Keep the local preview, Dev and the signed release in distinct sandbox containers. */
function helperSuffix(app, identity) {
  const identifier = execFileSync("plutil", ["-extract", "CFBundleIdentifier", "raw", path.join(app, "Contents/Info.plist")],
    { encoding: "utf8" }).trim();
  if (identifier === `${releaseIdentifier}.preview`) return ".preview";
  return identifier === releaseIdentifier && identity !== "-" ? "" : ".dev";
}

export function signMeetingHelpers(app, identity = "-") {
  // Only the isolated preview asks for Accessibility under a separate Activity identity.
  const suffix = helperSuffix(app, identity);
  const activity = suffix === ".preview" ? "activity-helper.preview" : "activity-helper";
  sign(path.join(app, "Contents/MacOS/activity-helper"), identity, ["-i", activity]);
  // The mirror helper holds no entitlement: Screen Recording and Accessibility are permissions the person gives, and
  // macOS asks for them in the name of the app that started it.
  sign(path.join(app, "Contents/MacOS/app-mirror-helper"), identity, ["-i", "app-mirror-helper"]);
  // macOS binds the data folder of a sandboxed helper to the signature of the copy that made it, and asks the person
  // ("differs from previously opened versions") when another copy of that identifier opens it. A copy that is not the
  // release (an ad-hoc signature, or Lazy Worker Dev with the release's certificate) signs with `.dev`, as its Keychain
  // items do (`released` in `platform/macos/secrets.rs`), so it never takes the release's folder.
  for (const helper of meetingHelpers) {
    sign(path.join(app, "Contents/MacOS", helper.name), identity,
      ["-i", helper.identifier + suffix, "--entitlements", path.join(root, helper.entitlements)]);
  }
  // The app keeps the identifier and the requirements of its own bundle, and its own entitlements (signing without
  // `--entitlements` would drop them). Nothing nested is signed again.
  sign(app, identity, ["--entitlements", path.join(root, appEntitlements.file)]);
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [app, identity] = process.argv.slice(2);
  if (!app) {
    console.error('Usage: node scripts/sign-helpers.mjs "<Lazy Worker.app>" [identity]');
    process.exit(2);
  }
  signMeetingHelpers(app, identity);
  console.log("Signed the Meetings helpers and the app.");
}
