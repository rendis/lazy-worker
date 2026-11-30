#!/usr/bin/env node
// The leak check of the floating window's page, in WebKit (the engine of the app's web view on macOS).
//
// It follows the method of poc/meetings/p7-webview: put a random marker into the text of the sample meeting, drive the page
// like a person (mark, pause, change mode and size, stop), close the browser, and look for the marker as UTF-8 and UTF-16LE in
// every file that the browser profile wrote. A control run writes the same marker into localStorage on purpose and must be
// found, so a check that finds nothing is known to be able to find something. It also checks that the page keeps nothing in
// the web storage APIs while it runs.
//
// What this proves: the code of `floating.html` never uses web storage and never makes WebKit write the transcript to
// disk. What it cannot prove: the settings of the Tauri window. `incognito(true)` and `restorable = false` are pinned by a
// unit test (`meetings::floating::tests`) and were measured in p7 for Tauri 2.12.7.
//
// Run: npm run build && npm run check:leak [-- --shots <dir>]
// It needs Playwright with its WebKit build. It is not a dependency of the app: install it where you like and name it with
// PLAYWRIGHT_DIR (the folder of the package), or have `playwright` resolvable. PLAYWRIGHT_WEBKIT names the `pw_run.sh` of a
// WebKit build that is already downloaded. Without Playwright the check says so and passes.

import { createServer } from "node:http";
import { createReadStream, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { extname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { randomBytes } from "node:crypto";

const root = resolve(fileURLToPath(new URL("..", import.meta.url)));
const dist = join(root, "dist");
const shots = process.argv.includes("--shots") ? process.argv[process.argv.indexOf("--shots") + 1] : null;

async function playwright() {
  try {
    return await import("playwright");
  } catch {
    const dir = process.env.PLAYWRIGHT_DIR;
    if (dir && existsSync(join(dir, "index.mjs"))) return import(pathToFileURL(join(dir, "index.mjs")).href);
  }
  return null;
}

const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".png": "image/png", ".json": "application/json" };

function serve() {
  const server = createServer((request, response) => {
    const url = new URL(request.url, "http://x");
    const file = join(dist, url.pathname === "/" ? "index.html" : url.pathname);
    if (!file.startsWith(dist) || !existsSync(file) || !statSync(file).isFile()) {
      response.writeHead(404).end();
      return;
    }
    response.writeHead(200, { "content-type": types[extname(file)] ?? "application/octet-stream" });
    createReadStream(file).pipe(response);
  });
  return new Promise(done => server.listen(0, "127.0.0.1", () => done(server)));
}

/** Every file under `dir`, to look in. */
function* files(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) yield* files(path);
    else if (entry.isFile()) yield path;
  }
}

function found(dir, marker) {
  const utf8 = Buffer.from(marker, "utf8");
  const utf16 = Buffer.from(marker, "utf16le");
  const hits = [];
  for (const file of files(dir)) {
    const data = readFileSync(file);
    if (data.includes(utf8) || data.includes(utf16)) hits.push(file.slice(dir.length));
  }
  return hits;
}

async function drive(browserType, base, profile, marker, { control }) {
  const executablePath = process.env.PLAYWRIGHT_WEBKIT || undefined;
  const context = await browserType.launchPersistentContext(profile, { viewport: { width: 700, height: 460 }, executablePath });
  const page = context.pages()[0] ?? (await context.newPage());
  // The marker goes in by a script before the page runs, and not in the address: WebKit keeps addresses in its history.
  await page.addInitScript(m => { globalThis.__lwSampleMarker = m; }, marker);
  await page.goto(`${base}/floating.html?preview&lang=es&names`);
  // The sample meeting says its first lines in the first seconds.
  await page.waitForFunction(m => document.body.textContent.includes(m), marker, { timeout: 20000 });
  const buttons = page.locator(".float-button");
  await page.hover(".float");
  // A person: mark, pause, resume, change the view and the size, and stop.
  for (const name of ["liveMark", "livePause"]) await page.locator(`.float-actions [data-tip-key="${name}"]`).first().click();
  await page.locator('.float-actions [data-tip-key="livePause"], .float-actions [data-tip-key="liveResume"]').first().click();
  await page.locator('.float-modes [data-mode="summary"]').click();
  await page.locator('.float-modes [data-mode="text"]').click();
  await page.locator(".float-actions .float-button").last().click();
  await page.waitForTimeout(500);
  if (shots) {
    mkdirSync(shots, { recursive: true });
    await page.screenshot({ path: join(shots, "webkit-compact.png") });
  }
  await page.locator('.float-actions [data-tip-key="liveStop"]').first().click();
  await page.waitForTimeout(2600);
  const visible = await page.evaluate(m => document.body.textContent.includes(m), marker);
  const storage = await page.evaluate(async () => ({
    local: localStorage.length,
    session: sessionStorage.length,
    databases: (await indexedDB.databases?.())?.length ?? 0,
    caches: (await caches.keys()).length,
    cookie: document.cookie,
  }));
  if (control) await page.evaluate(m => localStorage.setItem("control", m), marker);
  void buttons;
  await context.close();
  return { visible, storage };
}

const loaded = await playwright();
if (!loaded) {
  console.log("check-meeting-leak: skipped. Playwright is not installed. Name its folder with PLAYWRIGHT_DIR to run it.");
  process.exit(0);
}
if (!existsSync(join(dist, "floating.html"))) {
  console.error("check-meeting-leak: run `npm run build` first (dist/floating.html is missing).");
  process.exit(1);
}

const server = await serve();
const base = `http://127.0.0.1:${server.address().port}`;
const scratch = mkdtempSync(join(tmpdir(), "lw-leak-"));
let failed = false;
try {
  // The real run: nothing may be found.
  const marker = `LW${randomBytes(9).toString("hex")}`;
  const profile = join(scratch, "page");
  const run = await drive(loaded.webkit, base, profile, marker, { control: false });
  const hits = found(profile, marker);
  const clean = run.visible && run.storage.local === 0 && run.storage.session === 0 && run.storage.databases === 0 && run.storage.caches === 0 && run.storage.cookie === "" && hits.length === 0;
  if (hits.length > 0) console.log(`  found in: ${hits.join(", ")}`);
  console.log(`page   : marker shown ${run.visible}, storage ${JSON.stringify(run.storage)}, files with the marker: ${hits.length}`);
  if (!clean) failed = true;

  // The control: the same marker written to localStorage on purpose must be found, or the check proves nothing.
  const controlMarker = `LW${randomBytes(9).toString("hex")}`;
  const controlProfile = join(scratch, "control");
  await drive(loaded.webkit, base, controlProfile, controlMarker, { control: true });
  await new Promise(done => setTimeout(done, 500));
  const controlHits = found(controlProfile, controlMarker);
  console.log(`control: files with the marker: ${controlHits.length} (must be at least 1)`);
  if (controlHits.length === 0) failed = true;
} finally {
  server.close();
  rmSync(scratch, { recursive: true, force: true });
}
console.log(failed ? "check-meeting-leak: FAILED" : "check-meeting-leak: ok");
process.exit(failed ? 1 : 0);
