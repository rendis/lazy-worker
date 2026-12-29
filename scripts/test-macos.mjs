#!/usr/bin/env node
// Local macOS compatibility check. Run this after updating macOS (or on a macOS beta) to verify that
// every OS contract Lazy Worker depends on without interactive permissions still behaves as expected.
//
// Run: npm run test:macos [-- --app "/path/to/Lazy Worker.app"]

import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { appEntitlements, meetingHelpers } from "./sign-helpers.mjs";

const root = resolve(fileURLToPath(new URL("..", import.meta.url)));

const KEX = [
  "mlkem768x25519-sha256",
  "sntrup761x25519-sha512",
  "sntrup761x25519-sha512@openssh.com",
  "curve25519-sha256",
  "curve25519-sha256@libssh.org",
];
const CIPHERS = [
  "chacha20-poly1305@openssh.com",
  "aes256-gcm@openssh.com",
  "aes128-gcm@openssh.com",
];
const MACS = ["hmac-sha2-512-etm@openssh.com", "hmac-sha2-256-etm@openssh.com"];
const KEYS = ["ssh-ed25519"];

const DROP_IN_LINES = [
  "PasswordAuthentication no",
  "AuthenticationMethods publickey",
  "PermitRootLogin no",
  "PermitEmptyPasswords no",
  "MaxAuthTries 3",
  "LoginGraceTime 20",
  "KexAlgorithms -diffie-hellman-*,ecdh-sha2-*",
  "Ciphers -*-cbc,aes*-ctr,3des-*",
  "MACs -*-sha1*,umac-*,hmac-md5*,hmac-sha2-256,hmac-sha2-512",
  "HostKeyAlgorithms -*rsa*,*ecdsa*,*dss*",
  "PubkeyAcceptedAlgorithms -*rsa*,*ecdsa*,*dss*",
  "ExposeAuthInfo yes",
];

function runCmd(cmd, args, opts = {}) {
  return execFileSync(cmd, args, { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], ...opts }).trim();
}

const results = [];
async function check(name, fn) {
  const start = Date.now();
  try {
    const detail = await fn();
    const ms = Date.now() - start;
    results.push({ name, ok: true, detail, ms });
    console.log(`  ok  ${name}${detail ? ` (${detail})` : ""} [${ms}ms]`);
  } catch (err) {
    const ms = Date.now() - start;
    const message = err?.stderr?.toString?.().trim() || err?.message || String(err);
    results.push({ name, ok: false, detail: message, ms });
    console.error(`  FAIL ${name}: ${message}`);
  }
}

function findLocalBundle() {
  const idx = process.argv.indexOf("--app");
  if (idx !== -1 && process.argv[idx + 1]) return resolve(process.argv[idx + 1]);
  for (const arch of ["aarch64-apple-darwin", "x86_64-apple-darwin"]) {
    const candidate = join(root, "src-tauri", "target", arch, "release", "bundle", "macos", "Lazy Worker.app");
    if (existsSync(candidate)) return candidate;
  }
  const defaultBundle = join(root, "src-tauri", "target", "release", "bundle", "macos", "Lazy Worker.app");
  return existsSync(defaultBundle) ? defaultBundle : null;
}

function extractEntitlementKeys(binaryPath) {
  let xml = "";
  try {
    xml = runCmd("codesign", ["-d", "--entitlements", "-", "--xml", binaryPath]);
  } catch {
    return [];
  }
  return [...xml.matchAll(/<key>([^<]+)<\/key>/g)].map(m => m[1]).sort();
}

async function main() {
  if (process.platform !== "darwin") {
    console.error("test-macos: must run on macOS.");
    process.exit(1);
  }

  const macosVer = runCmd("sw_vers", ["-productVersion"]);
  const macosBuild = runCmd("sw_vers", ["-buildVersion"]);
  const arch = runCmd("uname", ["-m"]);
  console.log(`macOS compatibility check — macOS ${macosVer} (${macosBuild}) on ${arch}\n`);

  await check("system binaries and LaunchDaemon paths", () => {
    const required = [
      "/bin/launchctl",
      "/usr/bin/caffeinate",
      "/usr/bin/open",
      "/usr/bin/ssh",
      "/usr/bin/ssh-keygen",
      "/usr/sbin/sshd",
      "/usr/bin/dns-sd",
      "/usr/bin/pmset",
      "/System/Library/LaunchDaemons/ssh.plist",
    ];
    const missing = required.filter(p => !existsSync(p));
    if (missing.length > 0) throw new Error(`missing: ${missing.join(", ")}`);
    return `${required.length} paths present`;
  });

  await check("SSH client pinned algorithms (ssh -Q)", () => {
    const query = kind => new Set(runCmd("/usr/bin/ssh", ["-Q", kind]).split("\n").map(s => s.trim()));
    const kex = KEX.filter(a => query("kex").has(a));
    const ciphers = CIPHERS.filter(a => query("cipher").has(a));
    const macs = MACS.filter(a => query("mac").has(a));
    const keys = KEYS.filter(a => query("key").has(a));
    if (!kex.length || !ciphers.length || !macs.length || !keys.length) {
      throw new Error(`empty intersection: kex=${kex.length} ciphers=${ciphers.length} macs=${macs.length} keys=${keys.length}`);
    }
    return `kex=${kex[0]}, ${ciphers.length} ciphers, ${macs.length} macs`;
  });

  await check("SSH server drop-in accepted by sshd -t", () => {
    const dir = mkdtempSync(join(tmpdir(), "lw-sshd-"));
    try {
      const hostKey = join(dir, "host_ed25519");
      runCmd("/usr/bin/ssh-keygen", ["-q", "-t", "ed25519", "-N", "", "-f", hostKey]);
      const cfg = join(dir, "sshd_config");
      writeFileSync(cfg, [`HostKey ${hostKey}`, ...DROP_IN_LINES].join("\n") + "\n", { mode: 0o600 });
      runCmd("/usr/sbin/sshd", ["-t", "-f", cfg]);
      return "ExposeAuthInfo + hardened algorithms accepted";
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  await check("preferred system languages readable", () => {
    const langs = runCmd("defaults", ["read", "-g", "AppleLanguages"]);
    if (!langs.includes("(")) throw new Error("unexpected AppleLanguages output");
    const first = langs.match(/"([^"]+)"/)?.[1] ?? "ok";
    return first;
  });

  await check("power assertions readable (pmset)", () => {
    const out = runCmd("/usr/bin/pmset", ["-g", "assertions"]);
    if (!out.includes("Assertion status")) throw new Error("unexpected pmset output");
    return "readable without permissions";
  });

  await check("Bonjour discovery daemon responds (dns-sd)", async () => {
    await new Promise((resolveDone, rejectDone) => {
      const child = spawn("/usr/bin/dns-sd", ["-B", "_ssh._tcp", "local."], { stdio: ["ignore", "pipe", "pipe"] });
      let out = "";
      child.stdout.on("data", chunk => { out += chunk.toString("utf8"); });
      const timer = setTimeout(() => {
        child.kill("SIGTERM");
        if (out.includes("Browsing for _ssh._tcp")) resolveDone();
        else rejectDone(new Error("dns-sd did not emit browse header within 1.5s"));
      }, 1500);
      child.on("error", err => { clearTimeout(timer); rejectDone(err); });
    });
    return "_ssh._tcp browse ok";
  });

  await check("App Mirror display identities without creating displays", () => {
    const dir = mkdtempSync(join(tmpdir(), "lw-display-slots-"));
    try {
      const binary = join(dir, "test");
      runCmd("xcrun", ["clang", "-Wall", "-Wextra", "-Werror", "src-tauri/native/mirror/DisplaySlotsTests.c", "-o", binary], { cwd: root });
      return runCmd(binary, [dir], { timeout: 60000 });
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  await check("App Mirror old display records, in a folder of the test", () => runCmd("sh", [join(root, "scripts", "test-displays.sh")], { cwd: root }));

  await check("Swift capture classification rules (test:capture)", () => {
    runCmd("sh", [join(root, "scripts", "test-capture.sh")], { cwd: root });
    return "ClassifyTests passed";
  });

  await check("Swift shared synthetic-input mark across helpers", () => {
    runCmd("sh", [join(root, "scripts", "test-posted.sh")], { cwd: root });
    return "PostedTests passed";
  });

  const bundle = findLocalBundle();
  if (bundle) {
    await check("packaged app signature, entitlements, and dynamic libraries", () => {
      runCmd("codesign", ["--verify", "--deep", "--strict", bundle]);
      const macosDir = join(bundle, "Contents", "MacOS");
      const binaries = ["lazy-worker", "activity-helper", "app-mirror-helper", ...meetingHelpers.map(h => h.name)];
      for (const name of binaries) {
        const bin = join(macosDir, name);
        if (!existsSync(bin)) continue;
        const libs = runCmd("otool", ["-L", bin]);
        const forbidden = libs.split("\n").filter(l => /absl|webrtc|\/opt\/homebrew\/|\/usr\/local\/opt\//i.test(l));
        if (forbidden.length > 0) throw new Error(`${name} links unexpected dylibs: ${forbidden.join("; ")}`);
      }
      const actualAppEnt = extractEntitlementKeys(bundle);
      if (JSON.stringify(actualAppEnt) !== JSON.stringify([...appEntitlements.allowed].sort())) {
        throw new Error(`app entitlements mismatch: got ${JSON.stringify(actualAppEnt)}`);
      }
      for (const helper of meetingHelpers) {
        const bin = join(macosDir, helper.name);
        if (!existsSync(bin)) continue;
        const actual = extractEntitlementKeys(bin);
        const expected = [...helper.allowed].sort();
        if (JSON.stringify(actual) !== JSON.stringify(expected)) {
          throw new Error(`${helper.name} entitlements mismatch: got ${JSON.stringify(actual)}, expected ${JSON.stringify(expected)}`);
        }
      }
      return bundle.slice(root.length + 1);
    });
  } else {
    console.log("  skip packaged app check (no local .app bundle found; pass --app <path> to verify one)");
  }

  const failed = results.filter(r => !r.ok);
  console.log("");
  if (failed.length > 0) {
    console.error(`test-macos: FAILED (${failed.length}/${results.length} checks failed)`);
    process.exit(1);
  }
  console.log(`test-macos: ok (${results.length} checks passed)`);
}

main().catch(err => {
  console.error(`test-macos: FAILED\n${err?.stack ?? err}`);
  process.exit(1);
});
