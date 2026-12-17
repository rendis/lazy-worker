#!/usr/bin/env node
// Visual and interaction smoke test of the built panel in WebKit (the same engine macOS uses).
// Serves dist/ over loopback and walks every main view in English and Spanish at the minimum 1040x640 size,
// checking console errors, search (Cmd+K), modals + Escape, URL preview states, and horizontal overflow.
//
// Run: npm run build && npm run test:ui
// Uses Playwright if installed locally, via PLAYWRIGHT_DIR, or in ~/.npm/_npx cache, plus PLAYWRIGHT_WEBKIT or ms-playwright cache.

import { createServer } from "node:http";
import { createReadStream, existsSync, readdirSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { extname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = resolve(fileURLToPath(new URL("..", import.meta.url)));
const dist = join(root, "dist");

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".webp": "image/webp",
  ".mp4": "video/mp4",
  ".json": "application/json",
};

async function loadPlaywright() {
  try {
    return await import("playwright");
  } catch { /* fall through */ }

  const candidates = [];
  if (process.env.PLAYWRIGHT_DIR) candidates.push(process.env.PLAYWRIGHT_DIR);
  const npxRoot = join(homedir(), ".npm", "_npx");
  if (existsSync(npxRoot)) {
    for (const entry of readdirSync(npxRoot)) {
      const dir = join(npxRoot, entry, "node_modules", "playwright");
      if (existsSync(join(dir, "index.mjs"))) candidates.push(dir);
    }
  }
  for (const dir of candidates) {
    if (existsSync(join(dir, "index.mjs"))) return import(pathToFileURL(join(dir, "index.mjs")).href);
  }
  return null;
}

function findWebkitBinary() {
  if (process.env.PLAYWRIGHT_WEBKIT && existsSync(process.env.PLAYWRIGHT_WEBKIT)) {
    return process.env.PLAYWRIGHT_WEBKIT;
  }
  const cacheDir = join(homedir(), "Library", "Caches", "ms-playwright");
  if (existsSync(cacheDir)) {
    const builds = readdirSync(cacheDir).filter(name => name.startsWith("webkit-")).sort().reverse();
    for (const build of builds) {
      const runner = join(cacheDir, build, "pw_run.sh");
      if (existsSync(runner)) return runner;
    }
  }
  return undefined;
}

function serveDist() {
  if (!existsSync(join(dist, "index.html"))) {
    throw new Error("dist/index.html is missing. Run `npm run build` first.");
  }
  const server = createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://127.0.0.1");
    const target = resolve(dist, url.pathname === "/" ? "index.html" : url.pathname.slice(1));
    if (!target.startsWith(dist) || !existsSync(target) || !statSync(target).isFile()) {
      res.writeHead(404).end();
      return;
    }
    res.writeHead(200, { "content-type": MIME[extname(target)] ?? "application/octet-stream" });
    createReadStream(target).pipe(res);
  });
  return new Promise(done => server.listen(0, "127.0.0.1", () => done(server)));
}

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

async function waitForBoot(page) {
  await page.waitForFunction(() => {
    const ws = document.querySelector(".workspace");
    return ws && !ws.hasAttribute("data-booting");
  }, { timeout: 15000 });
}

async function checkNoHorizontalOverflow(page, label) {
  const metrics = await page.evaluate(() => {
    const main = document.querySelector("main");
    return {
      docScroll: document.documentElement.scrollWidth,
      winWidth: window.innerWidth,
      mainScroll: main ? main.scrollWidth : 0,
      mainClient: main ? main.clientWidth : 0,
    };
  });
  assert(
    metrics.docScroll <= metrics.winWidth + 2,
    `${label}: page overflows horizontally (${metrics.docScroll}px > ${metrics.winWidth}px)`,
  );
  assert(
    metrics.mainScroll <= metrics.mainClient + 2,
    `${label}: <main> overflows horizontally (${metrics.mainScroll}px > ${metrics.mainClient}px)`,
  );
}

async function visitAllViews(page, lang) {
  // Click every visible top-level sidebar destination.
  const targets = [
    { selector: '[data-view="tools"]', view: "tools", name: "Home" },
    { selector: '[data-view="meetings"]', view: "meetings", name: "Meetings" },
    { selector: '[data-section="awake"], [data-view="activity"]', view: "activity", name: "Awake" },
    { selector: '[data-section="ai"], [data-view="proxy"]', view: "proxy", name: "AI apps" },
    { selector: '[data-view="devices"]', view: "devices", name: "Devices" },
    { selector: '[data-view="settings"]', view: "settings", name: "Settings" },
  ];

  for (const target of targets) {
    const button = page.locator(target.selector).first();
    await button.waitFor({ state: "visible", timeout: 5000 });
    await button.click();
    await page.waitForFunction(
      view => {
        const panel = document.querySelector(`[data-module-view="${view}"]`);
        return panel && !panel.hasAttribute("hidden");
      },
      target.view,
      { timeout: 5000 },
    );
    // Let fade/layout settle briefly.
    await page.waitForTimeout(220);
    await checkNoHorizontalOverflow(page, `${lang}/${target.name}`);
  }
}

async function run() {
  const pw = await loadPlaywright();
  if (!pw) {
    console.error("test-ui: Playwright is not available. Install playwright or set PLAYWRIGHT_DIR.");
    process.exit(1);
  }
  const executablePath = findWebkitBinary();
  const server = await serveDist();
  const port = server.address().port;
  const base = `http://127.0.0.1:${port}`;
  const browser = await pw.webkit.launch({ executablePath });

  const errors = [];
  const attachErrorGuards = page => {
    page.on("pageerror", err => errors.push(`pageerror: ${err.message}`));
    page.on("console", msg => {
      if (msg.type() === "error") errors.push(`console.error: ${msg.text()}`);
    });
  };

  try {
    // 1. Main walkthrough in EN and ES at 1040x640 minimum window size.
    const context = await browser.newContext({ viewport: { width: 1040, height: 640 }, locale: "en-US" });
    const page = await context.newPage();
    attachErrorGuards(page);

    await page.goto(`${base}/`);
    await waitForBoot(page);
    await visitAllViews(page, "en");
    console.log("  ok  all views in English (1040x640, zero overflow)");

    // Switch to Spanish via Settings language segmented control.
    await page.locator('[data-language="es"]').first().click();
    await page.waitForFunction(() => document.documentElement.lang === "es", { timeout: 5000 });
    await page.waitForTimeout(350);
    await visitAllViews(page, "es");
    console.log("  ok  all views in Spanish (1040x640, zero overflow)");

    // 2. Global search (Cmd+K / button) + Escape close.
    await page.locator("#workspace-search").click();
    await page.locator("#jump-window").waitFor({ state: "visible", timeout: 5000 });
    const searchInput = page.locator("#jump-window input").first();
    await searchInput.fill("Idioma");
    await page.waitForTimeout(150);
    const resultCount = await page.locator("#jump-window [role='option'], #jump-window button.jump-item, #jump-window li").count();
    assert(resultCount > 0, "global search returned zero matches for 'Idioma'");
    await page.keyboard.press("Escape");
    await page.locator("#jump-window").waitFor({ state: "hidden", timeout: 5000 });
    console.log("  ok  global search opens, filters, and closes on Escape");

    // 3. Bell and Guide modals open and close cleanly.
    if (await page.locator("#bell-button").isVisible()) {
      await page.locator("#bell-button").click();
      await page.locator("#bell-window").waitFor({ state: "visible", timeout: 5000 });
      await page.keyboard.press("Escape");
      await page.locator("#bell-window").waitFor({ state: "hidden", timeout: 5000 });
    }
    if (await page.locator("#guide-button").isVisible()) {
      await page.locator("#guide-button").click();
      await page.locator("#guide-window").waitFor({ state: "visible", timeout: 5000 });
      await page.locator("#guide-window-close, #guide-close").first().click();
      await page.locator("#guide-window").waitFor({ state: "hidden", timeout: 5000 });
    }
    console.log("  ok  bell and guide modals open and close cleanly");
    await context.close();

    // 4. Special URL preview states.
    for (const check of [
      { path: "/?onboarding", label: "onboarding", expectVisible: "#onboarding-window, .onboarding" },
      { path: "/?meetings=key-missing", label: "meetings key-missing", view: "meetings" },
      { path: "/?accessibility=required", label: "accessibility required", view: "settings" },
    ]) {
      const ctx = await browser.newContext({ viewport: { width: 1040, height: 640 } });
      const p = await ctx.newPage();
      attachErrorGuards(p);
      await p.goto(`${base}${check.path}`);
      await waitForBoot(p);
      if (check.view) {
        await p.locator(`[data-view="${check.view}"]`).first().click();
        await p.waitForTimeout(250);
      }
      if (check.expectVisible) {
        await p.locator(check.expectVisible).first().waitFor({ state: "visible", timeout: 5000 });
      }
      if (check.label === "onboarding") {
        // Walk from welcome -> startup -> launcher step and verify the shortcut field, presets, clear button, and stable toggle.
        await p.locator("#onboarding-next").click();
        await p.waitForTimeout(350);
        await p.locator("#onboarding-next").click();
        await p.locator("#onboarding-launcher-shortcut").waitFor({ state: "visible", timeout: 5000 });
        const presets = await p.locator('#onboarding [data-step="launcher"] .shortcut-preset').count();
        assert(presets === 4, `expected 4 shortcut presets in onboarding, got ${presets}`);
        await p.locator("#onboarding-launcher-shortcut").click();
        const recording = await p.locator('#onboarding [data-step="launcher"] [data-launcher-field]').getAttribute("data-recording");
        assert(recording === "true", `expected shortcut field to enter recording mode (got ${recording})`);
        await p.keyboard.press("Escape");
        // Clearing unassigns the shortcut without error and switches the field to the Set shortcut placeholder.
        await p.locator('#onboarding [data-step="launcher"] [data-launcher-clear]').click();
        await p.waitForTimeout(150);
        const placeholderVisible = await p.locator('#onboarding [data-step="launcher"] .shortcut-placeholder').isVisible();
        assert(placeholderVisible, "expected Set shortcut placeholder after clearing");
        // Toggling off keeps the suggested presets in place (dimmed, never disappearing).
        await p.locator('#onboarding [data-step="launcher"] input[type="checkbox"]').click({ force: true });
        await p.waitForTimeout(150);
        const presetsAfterOff = await p.locator('#onboarding [data-step="launcher"] .shortcut-preset').count();
        assert(presetsAfterOff === 4, `expected 4 presets to stay visible when toggled off, got ${presetsAfterOff}`);
      }
      await checkNoHorizontalOverflow(p, check.label);
      await ctx.close();
    }
    console.log("  ok  preview URL states (onboarding, key-missing, accessibility)");

    // 5. Floating meeting window renders sample lines cleanly.
    const floatCtx = await browser.newContext({ viewport: { width: 700, height: 460 } });
    const floatPage = await floatCtx.newPage();
    attachErrorGuards(floatPage);
    await floatPage.goto(`${base}/floating.html?preview&lang=es&names`);
    await floatPage.waitForFunction(() => (document.body.textContent ?? "").trim().length > 20, { timeout: 15000 });
    await floatCtx.close();
    console.log("  ok  floating window preview renders cleanly");

    // 6. Global quick launcher preview: search, verb promotion, inline actions, and Tab switching.
    const launchCtx = await browser.newContext({ viewport: { width: 760, height: 560 } });
    const launchPage = await launchCtx.newPage();
    attachErrorGuards(launchPage);
    await launchPage.goto(`${base}/launcher.html?preview`);
    await launchPage.locator(".ln-input").waitFor({ state: "visible", timeout: 10000 });
    const initialRows = await launchPage.locator(".ln-row").count();
    assert(initialRows > 0, "launcher preview rendered zero initial rows");
    await launchPage.locator(".ln-input").fill("Teams");
    await launchPage.waitForTimeout(100);
    // The app on each device; Help's article about opening an app of another device also mentions Teams, below them.
    const teamsRows = await launchPage.locator(".ln-row", { hasText: "Microsoft Teams" }).count();
    assert(teamsRows === 2, `expected 2 Teams rows across devices, got ${teamsRows}`);
    const teamsActions = await launchPage.locator(".ln-row").first().locator(".ln-act").count();
    assert(teamsActions === 3, `expected 3 inline actions on running Teams row, got ${teamsActions}`);
    await launchPage.keyboard.press("Tab");
    const secondActive = await launchPage.locator(".ln-row").first().locator(".ln-act").nth(1).getAttribute("data-active");
    assert(secondActive === "true", `Tab did not advance active inline action pill (got ${secondActive})`);
    await launchPage.locator(".ln-input").fill("open");
    await launchPage.waitForTimeout(100);
    const openRows = await launchPage.locator(".ln-row").count();
    assert(openRows >= 4, `expected openable apps when typing 'open', got ${openRows}`);
    await launchCtx.close();
    console.log("  ok  quick launcher preview filters, promotes verbs, and cycles inline actions");

    assert(errors.length === 0, `WebKit console/page errors:\n${errors.join("\n")}`);
    console.log("test-ui: ok");
  } finally {
    await browser.close();
    server.close();
  }
}

run().catch(err => {
  console.error(`test-ui: FAILED\n${err?.stack ?? err}`);
  process.exit(1);
});
