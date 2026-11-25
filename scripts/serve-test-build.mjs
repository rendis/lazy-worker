#!/usr/bin/env node
// Serves a test build of Lazy Worker to another Mac in the local network, for testing only.
//
//   node scripts/serve-test-build.mjs [--app <path to .app>] [--port 8765] [--minutes 30]
//
// It zips the app, prints one line to run on the other Mac (`curl -s http://<ip>:<port>/<token>/i.sh | sh`),
// and serves only two files under a random path: the install script and the zip. The script checks the
// zip's SHA-256, quits a running copy, replaces the app in /Applications, and opens it.
// The server stops after the given minutes or with Ctrl-C.
//
// It is a development aid on a network you trust: plain HTTP can be changed by anyone on the same network.
// Never use it to ship the app to users; releases are signed and notarized (see docs/development.md).

import { execFileSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { createReadStream, existsSync, mkdtempSync, readFileSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { networkInterfaces, tmpdir } from "node:os";
import { basename, join } from "node:path";

const args = process.argv.slice(2);
const option = (name, fallback) => {
  const index = args.indexOf(`--${name}`);
  return index === -1 ? fallback : args[index + 1];
};
const defaultApp = "src-tauri/target/x86_64-apple-darwin/release/bundle/macos/Lazy Worker Dev.app";
const app = option("app", defaultApp);
const port = Number(option("port", "8765"));
const minutes = Number(option("minutes", "30"));

if (!existsSync(app) || !app.endsWith(".app")) {
  console.error(`No app at "${app}". Build it first, or pass --app <path to .app>.`);
  process.exit(1);
}
if (!Number.isInteger(port) || port < 1024 || port > 65535) {
  console.error("--port must be between 1024 and 65535.");
  process.exit(1);
}

const name = basename(app); // e.g. "Lazy Worker Dev.app"
if (!/^[A-Za-z0-9 ._-]+\.app$/.test(name)) {
  console.error(`The app name "${name}" has characters the install script does not accept.`);
  process.exit(1);
}
const executable = name.slice(0, -".app".length);

const work = mkdtempSync(join(tmpdir(), "lazy-worker-serve-"));
const zip = join(work, "app.zip");
execFileSync("/usr/bin/ditto", ["-c", "-k", "--keepParent", app, zip]);
const sha256 = createHash("sha256").update(readFileSync(zip)).digest("hex");
const token = randomBytes(12).toString("hex");

const addresses = Object.values(networkInterfaces()).flat()
  .filter(entry => entry && entry.family === "IPv4" && !entry.internal)
  .map(entry => entry.address);
if (addresses.length === 0) {
  console.error("This Mac has no local network address.");
  process.exit(1);
}
const host = addresses[0];
const base = `http://${host}:${port}/${token}`;

// The script runs on the other Mac. Only the fixed app name, the hash, and the URL are interpolated,
// and each is checked above, so the script holds no other outside text.
const script = `#!/bin/sh
set -eu
APP="${name}"
DIR="$(mktemp -d)"
trap 'rm -rf "$DIR"' EXIT
echo "Downloading $APP..."
curl -fsS "${base}/app.zip" -o "$DIR/app.zip"
echo "${sha256}  $DIR/app.zip" | shasum -a 256 -c - >/dev/null || { echo "The download does not match. Nothing was installed."; exit 1; }
pkill -x "${executable}" 2>/dev/null || true
pkill -f "/Applications/$APP/Contents/MacOS/" 2>/dev/null || true
sleep 1
/usr/bin/ditto -x -k "$DIR/app.zip" "$DIR/unzipped"
rm -rf "/Applications/$APP"
mv "$DIR/unzipped/$APP" "/Applications/$APP"
xattr -dr com.apple.quarantine "/Applications/$APP" 2>/dev/null || true
echo "Installed /Applications/$APP. Opening it."
open "/Applications/$APP"
`;

const server = createServer((request, response) => {
  const path = (request.url ?? "").split("?")[0];
  const who = request.socket.remoteAddress;
  if (request.method === "GET" && path === `/${token}/i.sh`) {
    console.log(`${new Date().toLocaleTimeString()}  ${who}  install script`);
    response.writeHead(200, { "Content-Type": "text/x-shellscript", "Cache-Control": "no-store" });
    response.end(script);
    return;
  }
  if (request.method === "GET" && path === `/${token}/app.zip`) {
    console.log(`${new Date().toLocaleTimeString()}  ${who}  app.zip`);
    response.writeHead(200, { "Content-Type": "application/zip", "Content-Length": statSync(zip).size, "Cache-Control": "no-store" });
    createReadStream(zip).pipe(response);
    return;
  }
  response.writeHead(404).end();
});

server.listen(port, host, () => {
  console.log(`Serving ${name} (sha256 ${sha256.slice(0, 12)}…) for ${minutes} min.`);
  console.log("On the other Mac, open Terminal and run:\n");
  console.log(`  curl -s ${base}/i.sh | sh\n`);
});
setTimeout(() => {
  console.log("Time is up. The server stopped.");
  process.exit(0);
}, minutes * 60_000).unref();
process.on("SIGINT", () => process.exit(0));
