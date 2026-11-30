#!/usr/bin/env node
// Signs the Meetings helpers of a built app with their own entitlements, then signs the app again.
//
//   node scripts/sign-helpers.mjs "<Lazy Worker.app>" [identity]     (identity defaults to "-", an ad-hoc signature)
//
// Tauri signs every sidecar again when it bundles, with no entitlements. The sandboxed helpers then lose `app-sandbox`
// (the app refuses a helper that is not sandboxed) and the capture helper loses the microphone entitlement that the
// hardened runtime needs. So each helper is signed here, after the bundle, with its own entitlements and identifier
// (its Info.plist is a section of its binary, so it stays). The app is signed last, because its seal covers them.
// `scripts/release.mjs` calls `signMeetingHelpers`, and the local bundle path of docs/development.md runs this file.

import { execFileSync } from "node:child_process";
import path from "node:path";
import { pathToFileURL } from "node:url";

const root = path.resolve(import.meta.dirname, "..");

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
];

function sign(target, identity, extra) {
  // An ad-hoc signature has no certificate, so it has no secure timestamp to ask for.
  const timestamp = identity === "-" ? "--timestamp=none" : "--timestamp";
  execFileSync("codesign", ["--force", "--options", "runtime", timestamp, "--sign", identity, ...extra, target],
    { cwd: root, stdio: ["ignore", "ignore", "inherit"] });
}

/** The entitlement keys that the app holds now. Signing it again without `--entitlements` would drop them. */
function appEntitlements(app) {
  try {
    const xml = execFileSync("codesign", ["-d", "--entitlements", "-", "--xml", app], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] });
    return [...xml.matchAll(/<key>([^<]+)<\/key>/g)].map((match) => match[1]);
  } catch {
    return [];
  }
}

export function signMeetingHelpers(app, identity = "-") {
  const held = appEntitlements(app);
  if (held.length > 0) {
    // The app holds none today. If it ever does, pass them again here; a silent loss would only show at run time.
    throw new Error(`The app holds entitlements (${held.join(", ")}) that signing it again would drop. Pass them in sign-helpers.mjs.`);
  }
  for (const helper of meetingHelpers) {
    sign(path.join(app, "Contents/MacOS", helper.name), identity,
      ["-i", helper.identifier, "--entitlements", path.join(root, helper.entitlements)]);
  }
  // The app keeps the identifier and the requirements of its own bundle. Nothing nested is signed again.
  sign(app, identity, []);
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
