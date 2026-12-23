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
// The panel (`main`) is not incognito: its window shares the app's web store, where the other tools keep per-viewer
// conveniences in localStorage (decision of the Meetings review, W6). So the first step is a static guard over the sources that
// show meeting content: they may use web storage only where the list `STORAGE_USES` says, for ids, fold state, a sort key and a
// split size, never for a title, a name or a text. A new use fails the check until a person reads it and updates the list.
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

/** Web storage in the sources of the meeting views: file, number of calls, and what they keep (never meeting content). */
const STORAGE_USES = {
  "meetings/meeting-banner.ts": 2, // the dismissed engine notice (read and write of the flag "closed")
  "meetings/library-store.ts": 2, // folder ids, fold state, sort key, side column open and its width (a number), Tasks filter
  "meetings/meeting-document.ts": 2, // the width of the transcript panel, a number (read and write)
  "meetings/meeting-my-voice.ts": 3, // the input device last chosen for "Tu voz": a device id and its name, never audio or text
  "meetings/meeting-view.ts": 2, // whether the name hint was seen ("1")
  "meetings/meetings-engine.ts": 2, // the model last chosen for each server (a server id and a model id)
  "meetings/summary-folds.ts": 2, // which kinds of parts of a summary are folded ("overview", "box"…), never its text
  "home/home.ts": 2, // whether a meeting was ever recorded, for the first steps (a flag, "recorded")
};
const STORAGE_API = /\b(localStorage|sessionStorage|indexedDB|document\.cookie|caches\.(open|match))\b/g;

function checkStorageUses() {
  const problems = [];
  const src = join(root, "src");
  const names = ["app/navigation.ts", "home/home.ts", "bridge/preview/meetings.ts",
    ...readdirSync(join(src, "meetings")).filter(name => name.endsWith(".ts")).map(name => `meetings/${name}`),
    ...readdirSync(join(src, "bridge")).filter(name => /^meeting[-\w]*\.ts$/.test(name)).map(name => `bridge/${name}`)];
  for (const name of names) {
    if (name.endsWith(".test.ts")) continue;
    const text = readFileSync(join(src, name), "utf8").replace(/\/\*[\s\S]*?\*\/|\/\/.*$/gm, "");
    const uses = [...text.matchAll(STORAGE_API)].map(match => match[0]);
    const allowed = STORAGE_USES[name] ?? 0;
    if (uses.some(use => use !== "localStorage")) problems.push(`${name}: uses ${[...new Set(uses.filter(use => use !== "localStorage"))].join(", ")}`);
    if (uses.length !== allowed) problems.push(`${name}: ${uses.length} web storage uses, the list says ${allowed}`);
  }
  return problems;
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
  await page.hover(".float");
  // A person: mark a line (from the button that its hover shows), pause, resume, change the view and the size, and stop.
  // The preview marker appears in provisional text too. A line can only be marked after it has a stable id.
  const line = page.locator('.turn-line[data-segment]:not([data-layer="partial"])').first();
  await line.hover();
  await page.locator(".turn-mark-button").first().click();
  await page.locator(".turn-line[data-marked]").first().waitFor({ state: "visible" });
  await page.hover(".float-bar");
  await page.locator('.float-actions [data-tip-key="livePause"]').first().click();
  await page.locator('.float-actions [data-tip-key="liveResume"]').click();
  // The one menu (⋯) holds the size, the opacity and the text size.
  const more = page.locator(".float-actions .float-more");
  const menu = page.locator(".float-menu");
  const openMenu = async () => {
    if ((await more.getAttribute("aria-expanded")) !== "true") await more.click();
    await menu.waitFor({ state: "visible" });
  };
  const closeMenu = async () => {
    if ((await more.getAttribute("aria-expanded")) === "true") await more.click();
    await page.locator(".float-menu:not([data-open])").waitFor({ state: "attached" });
  };
  await openMenu();
  await menu.getByRole("button", { name: "Grande", exact: true }).click();
  await menu.locator('[data-text="large"][aria-pressed="true"]').waitFor();
  const slider = menu.getByRole("slider", { name: "Opacidad" });
  await slider.press("Home");
  await menu.getByText("20 %", { exact: true }).waitFor();
  await slider.press("End");
  await menu.getByText("100 %", { exact: true }).waitFor();
  await menu.getByRole("button", { name: "Medio", exact: true }).click();
  await menu.locator('[data-text="medium"][aria-pressed="true"]').waitFor();
  await closeMenu();
  // "Texto | Notas": write the marker in the notes, mark it, and come back to the text.
  let edited = false;
  for (const pane of ["notes", "text", "notes", "text"]) {
    await page.locator(`.float-pane-segments [data-pane="${pane}"]`).click();
    if (pane === "notes") {
      const field = page.getByRole("textbox", { name: "Notas" });
      await field.waitFor();
      if (edited) {
        await field.locator("mark", { hasText: marker }).waitFor();
      } else {
        await field.click();
        await page.keyboard.insertText(marker);
        await field.press("ControlOrMeta+a");
        await page.getByRole("button", { name: "Resaltar" }).click();
        await field.locator("mark", { hasText: marker }).waitFor();
        edited = true;
      }
    } else {
      await page.locator("#float-pane-text").waitFor({ state: "visible" });
    }
  }
  await page.locator("#float-pane-summary").waitFor({ state: "visible" });
  // The narrowest native shapes must still let the person pause, stop, open the menu, and get back to the expanded view.

  for (const [size, width, height] of [["compact", 332, 220], ["expanded", 660, 420], ["compact", 332, 220], ["minimal", 228, 46], ["expanded", 500, 280]]) {
    await page.setViewportSize({ width: Math.max(width, 660), height: Math.max(height, 420) });
    await openMenu();
    await menu.locator(`[data-view="${size}"]`).click();
    await closeMenu();
    await page.locator(`.float[data-size="${size}"] .float-body:not([data-swapping])`).waitFor({ state: "attached" });
    await page.setViewportSize({ width, height });
    for (const control of ["livePause", "liveStopTip", "floatMenu"]) {
      const button = page.locator(`.float-actions [data-tip-key^="${control}"]`);
      const rect = await button.boundingBox();
      if (!rect || rect.x < 0 || rect.y < 0 || rect.x + rect.width > width || rect.y + rect.height > height) {
        throw new Error(`${control} is not fully visible in ${size} at ${width}×${height}: ${JSON.stringify(rect)}.`);
      }
    }
    if (shots) {
      mkdirSync(shots, { recursive: true });
      await page.screenshot({ path: join(shots, `webkit-${size}.png`) });
    }
  }
  await page.locator('.float-actions .float-stop').first().click();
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
  await context.close();
  return { visible, storage };
}

const storageProblems = checkStorageUses();
for (const problem of storageProblems) console.log(`storage: ${problem}`);
console.log(`storage: ${storageProblems.length === 0 ? "the meeting sources use web storage only where the list says" : "FAILED"}`);
if (storageProblems.length > 0) {
  console.log("check-meeting-leak: FAILED");
  process.exit(1);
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
