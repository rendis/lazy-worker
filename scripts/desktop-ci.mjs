// Only on a fresh GitHub-hosted runner. Exercise the installed binary with the platform's own webview.
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";

if (process.env.RUNNER_ENVIRONMENT !== "github-hosted") throw new Error("Desktop tests need an isolated GitHub runner.");
const windows = process.platform === "win32";
const config = windows ? process.env.APPDATA : process.env.XDG_CONFIG_HOME || join(homedir(), ".config");
const preferences = join(config, "com.rendis.lazyworker", "preferences.json");
if (existsSync(preferences)) throw new Error("Expected a new profile.");
const output = join(process.env.RUNNER_TEMP, "desktop-ci");
mkdirSync(output, { recursive: true });
const shot = join(output, "screen.png");

// Runs inside the main webview. Stop at setup, before any meeting detection or power settings take effect.
async function exercise() {
  const deadline = Date.now() + 45000;
  async function visible(selector) {
    while (Date.now() < deadline) {
      const element = document.querySelector(selector);
      if (element?.getClientRects().length && !element.disabled && !element.closest("[inert]")) return element;
      await new Promise(resolve => setTimeout(resolve, 100));
    }
    throw new Error(`The app never showed ${selector}`);
  }
  const dark = '#onboarding-setup [data-theme-choice="dark"]';
  (await visible(dark)).click();
  await visible(`html[data-theme="dark"] ${dark}[aria-pressed="true"]`);
  (await visible("#onboarding-next")).click();
  await visible("#onboarding-meetings-step:not([hidden]), #onboarding-awake-step:not([hidden])");
  (await visible("#onboarding-back")).click();
  await visible(`${dark}[aria-pressed="true"]`);
  // Take the screenshot after the setup page has faded back in.
  await new Promise(resolve => requestAnimationFrame(resolve));
  await Promise.allSettled(document.getAnimations()
    .filter(animation => Number.isFinite(animation.effect?.getComputedTiming().endTime))
    .map(animation => animation.finished));
}

async function waitFor(url, ready) {
  const deadline = Date.now() + 30000;
  while (Date.now() < deadline) {
    try {
      if (ready(await (await fetch(url, { signal: AbortSignal.timeout(2000) })).json())) return;
    } catch (error) {
      if (error.cause?.code !== "ECONNREFUSED") throw error;
    }
    await delay(200);
  }
  throw new Error(`The app did not answer at ${url}`);
}

// The preference is queued asynchronously. Check native storage before closing the app.
async function saved() {
  const deadline = Date.now() + 15000;
  while (Date.now() < deadline) {
    if (existsSync(preferences) && JSON.parse(readFileSync(preferences, "utf8")).theme === "dark") return;
    await delay(200);
  }
  throw new Error("Theme was not saved.");
}

async function webview2() {
  const app = spawn(join(process.env.LOCALAPPDATA, "Lazy Worker", "lazy-worker.exe"), [], {
    stdio: "inherit",
  });
  app.once("exit", code => console.log("Windows app exit", code));
  try {
    let previous;
    await waitFor("http://127.0.0.1:9222/json", pages => {
      const paths = pages.filter(page => page.type === "page").map(page => new URL(page.url).pathname);
      if (paths.join() !== previous) console.log("WebView2 pages", paths);
      previous = paths.join();
      return pages.some(page => page.type === "page" && new URL(page.url).hostname === "tauri.localhost" && new URL(page.url).pathname === "/");
    });
    execFileSync(process.execPath, ["scripts/windows-vm/page.mjs", "9222", shot, `await (${exercise})();`],
      { stdio: "inherit", timeout: 90000 });
    await saved();
  } finally {
    app.kill();
  }
}

async function webkit() {
  // The same native WebKitGTK capability used by tauri-driver, without installing another Rust toolchain.
  const driver = spawn("WebKitWebDriver", ["--host=127.0.0.1", "--port=4444"], { stdio: "inherit" });
  const url = "http://127.0.0.1:4444";
  async function request(method, route, body) {
    const response = await fetch(url + route, {
      method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body), signal: AbortSignal.timeout(90000),
    });
    const { value } = await response.json();
    if (!response.ok) throw new Error(`${route}: ${value.message}`);
    return value;
  }
  try {
    await waitFor(url + "/status", status => status.value.ready);
    const { sessionId } = await request("POST", "/session", {
      capabilities: { alwaysMatch: { timeouts: { script: 60000 }, "webkitgtk:browserOptions": { binary: "/usr/bin/lazy-worker", args: [] } } },
    });
    const session = "/session/" + sessionId;
    try {
      const failure = await request("POST", session + "/execute/async", {
        script: `const done = arguments[0]; (${exercise})().then(() => done(null), error => done(error.message));`, args: [],
      });
      if (failure) throw new Error(failure);
      await saved();
    } finally {
      writeFileSync(shot, await request("GET", session + "/screenshot"), "base64");
      await request("DELETE", session);
    }
  } finally {
    driver.kill();
  }
}

if (windows) await webview2();
else await webkit();
console.log("The installed app navigated setup and saved the dark theme.");
