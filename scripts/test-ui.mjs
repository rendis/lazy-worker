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
import { checkBoards } from "./test-ui-boards.mjs";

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

/**
 * A tip is drawn inside the control that carries it, so a scroll pane or the window edge can cut it. Fires the pointer-over
 * that `src/ui/tips.ts` places a tip on, for every tip in view, then reads each tip's box from its `::after` and checks it
 * stays inside the window and inside every pane that clips it.
 */
async function checkTips(page, label) {
  const bad = await page.evaluate(() => {
    const EDGE = 5;
    const carriers = [...document.querySelectorAll("[data-tip], .switch[data-quick-start-hint]")];
    for (const carrier of carriers) carrier.dispatchEvent(new PointerEvent("pointerover", { bubbles: true, pointerType: "mouse" }));
    const out = [];
    for (const carrier of carriers) {
      const text = carrier.getAttribute("data-tip") || carrier.getAttribute("data-quick-start-hint");
      const rect = carrier.getBoundingClientRect();
      if (!text || !rect.width || !rect.height || carrier.closest("[inert], [hidden]")) continue;
      const style = getComputedStyle(carrier, "::after");
      if (style.position !== "absolute") continue;
      let [width, height, left, top] = [style.width, style.height, style.left, style.top].map(parseFloat);
      if ([width, height, left, top].some(Number.isNaN)) continue;
      if (style.boxSizing !== "border-box") { width += parseFloat(style.paddingLeft) + parseFloat(style.paddingRight) + 2; height += parseFloat(style.paddingTop) + parseFloat(style.paddingBottom) + 2; }
      const move = style.transform === "none" ? new DOMMatrix() : new DOMMatrix(style.transform);
      const [dx, dy] = style.translate && style.translate !== "none" ? style.translate.split(" ").map(parseFloat) : [0, 0];
      const x = rect.left + carrier.clientLeft + left + move.m41 + (dx || 0);
      const y = rect.top + carrier.clientTop + top + move.m42 + (dy || 0);
      const room = { left: EDGE, top: EDGE, right: innerWidth - EDGE, bottom: innerHeight - EDGE };
      for (let node = carrier.parentElement; node && node !== document.documentElement; node = node.parentElement) {
        const css = getComputedStyle(node);
        const box = node.getBoundingClientRect();
        if (css.overflowX !== "visible") { room.left = Math.max(room.left, box.left + node.clientLeft + EDGE); room.right = Math.min(room.right, box.left + node.clientLeft + node.clientWidth - EDGE); }
        if (css.overflowY !== "visible") { room.top = Math.max(room.top, box.top + node.clientTop + EDGE); room.bottom = Math.min(room.bottom, box.top + node.clientTop + node.clientHeight - EDGE); }
      }
      // A control scrolled out of its pane has no tip to see.
      const cx = rect.left + rect.width / 2, cy = rect.top + rect.height / 2;
      if (cx < room.left || cx > room.right || cy < room.top || cy > room.bottom) continue;
      if (x < room.left || x + width > room.right || y < room.top || y + height > room.bottom) out.push(`"${text.slice(0, 40)}" at ${Math.round(x)},${Math.round(y)} ${Math.round(width)}x${Math.round(height)}`);
    }
    return out;
  });
  assert(bad.length === 0, `${label}: a tip is cut by the window or its pane: ${bad.join("; ")}`);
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
    await checkTips(page, `${lang}/${target.name}`);
    // Each tab of the view, and each pane of a device, shows its own tips.
    const tabs = await page.locator(`[data-module-view="${target.view}"] [role="tab"]:visible`).count();
    for (let index = 0; index < tabs; index++) {
      await page.locator(`[data-module-view="${target.view}"] [role="tab"]:visible`).nth(index).click();
      await page.waitForTimeout(260);
      await checkTips(page, `${lang}/${target.name} tab ${index + 1}`);
    }
    if (tabs > 1) {
      await page.locator(`[data-module-view="${target.view}"] [role="tab"]:visible`).first().click();
      await page.waitForTimeout(260);
    }
    if (target.view === "devices") {
      await page.locator(".device-master").getByText("MacBook Pro").first().click();
      await page.waitForTimeout(320);
      const panes = await page.locator(".device-tabs [role='tab']:visible").count();
      for (let index = 0; index < panes; index++) {
        await page.locator(".device-tabs [role='tab']:visible").nth(index).click();
        await page.waitForTimeout(260);
        await checkTips(page, `${lang}/Devices pane ${index + 1}`);
      }
      await page.keyboard.press("Escape");
      await page.waitForTimeout(260);
    }
    if (target.view === "proxy") {
      // Each app card shows how it connects without expanding anything.
      const rows = await page.locator(".proxy-app-card:visible").count();
      assert(rows > 0, `${lang}/${target.name}: no app row is in view`);
      const chips = await page.locator(".proxy-app-card .route-chip:visible").count();
      assert(chips > 0, `${lang}/${target.name}: no row says its connection`);
      // A provider of the person's own has a form of its own, with its addresses at the top.
      await page.getByRole("tab").filter({ hasText: /^(Providers|Proveedores)/ }).click();
      // The tab that leaves has a button of the same name.
      await page.waitForTimeout(260);
      await page.getByRole("button", { name: /^(Add a provider|Añadir un proveedor)$/ }).filter({ visible: true }).first().click();
      await page.locator(".provider-group-other .provider-row").click();
      await page.waitForTimeout(400);
      assert(await page.locator(".provider-form:visible").count() === 1, `${lang}/${target.name}: another provider opens no form`);
      await page.keyboard.press("Escape");
      await page.waitForTimeout(260);
    }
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

    // 2. One search that executes (Cmd+K / button): places of the panel and the rows of the Quick launcher, in one list.
    await page.locator("#workspace-search").click();
    await page.locator("#jump-window").waitFor({ state: "visible", timeout: 5000 });
    const searchInput = page.locator("#jump-window input").first();
    await searchInput.fill("Idioma");
    await page.waitForTimeout(150);
    const resultCount = await page.locator("#jump-window [role='option']").count();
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
      const guide = page.locator("#guide-window [role=dialog]");
      const tabs = guide.locator('[role="tab"]');
      await page.waitForTimeout(300);
      const height = await guide.evaluate(el => el.offsetHeight);
      for (const tab of await tabs.all()) {
        await tab.click();
        await page.waitForTimeout(300);
        assert(await guide.evaluate(el => el.offsetHeight) === height, "switching Guide tabs changed the window height");
      }
      for (const key of ["launcherClip", "whiteboardClip"]) {
        const video = guide.locator(`video[data-label="${key}"]`);
        assert(await video.evaluate(el => Boolean(el.src && el.poster)), `missing ${key} video or poster`);
      }
      await page.locator("#guide-window-close, #guide-close").first().click();
      await page.locator("#guide-window").waitFor({ state: "hidden", timeout: 5000 });
    }
    console.log("  ok  bell and guide modals open and close cleanly");
    await page.locator("#help-nav-button").click();
    await page.locator('.help-nav-item[data-article="whiteboard"]').click();
    await page.locator('.help-nav-item[data-article="whiteboard"][aria-current="page"]').waitFor();
    for (const selector of [".help-nav-group", ".help-step", ".help-trouble", ".help-related"]) {
      const trigger = page.locator(selector + " .help-fold").first();
      for (const expanded of ["false", "true"]) {
        await trigger.click();
        assert(await trigger.getAttribute("aria-expanded") === expanded, selector + " did not toggle");
      }
    }
    const shots = page.locator(".help-step .help-shot img");
    assert(await shots.count() === 5, "Boards should illustrate all five steps");
    await shots.evaluateAll(images => Promise.all(images.map(image => image.decode())));
    await context.close();

    // 4. Special URL preview states.
    for (const check of [
      { path: "/?onboarding&first-use&accessibility=required&notify-ask&screen-off", label: "onboarding", expectVisible: "#onboarding-window, .onboarding" },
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
        // The first run goes one subject a step: the app, Meetings, Keep awake, the permissions. No skip and no progress bar.
        assert(await p.locator("#onboarding [data-step], #onboarding-skip, #onboarding-progress").count() === 0, "the first run has no skip and no progress bar");
        assert(await p.locator("#onboarding-back").isHidden(), "the first step has no Back");
        assert(await p.locator('#onboarding [data-language], #onboarding [data-theme-choice]').count() >= 6, "the first run offers language and appearance");
        // The Quick launcher shortcut is the field of Settings: its keys, the suggestions, and a status line that answers when it is pressed.
        await p.locator("#onboarding-launcher").waitFor({ state: "visible", timeout: 5000 });
        assert(await p.locator("#onboarding-launcher [data-launcher-shortcut] .shortcut-kbd").count() >= 2, "the block shows the shortcut as key caps");
        assert(await p.locator("#onboarding-launcher .shortcut-preset").count() >= 2, "the block offers the suggested shortcuts, as Settings does");
        assert((await p.locator("#onboarding-launcher [data-launcher-status]").innerText()).includes("to test it"), "the block asks to try the shortcut");
        await p.evaluate(() => window.dispatchEvent(new Event("launcher-hotkey-fired")));
        await p.waitForFunction(() => document.querySelector("#onboarding-launcher [data-launcher-status]")?.getAttribute("data-tone") === "ok", null, { timeout: 3000 });
        assert((await p.locator("#onboarding-launcher [data-launcher-status]").innerText()).includes("works"), "pressing the shortcut makes the block say it works");
        // Each step fits the window: nothing to scroll.
        assert(await p.evaluate(() => { const s = document.querySelector(".onboarding-steps"); return s.scrollHeight <= s.clientHeight; }), "the first step fits without scrolling");
        // The preview runs a beta version: the foot of the first step says it also gets the test versions.
        await p.locator("#onboarding-beta").waitFor({ state: "visible", timeout: 5000 });
        await p.locator("#onboarding-next").click();
        // Step 2: Meetings.
        await p.locator("#onboarding-meetings-step").waitFor({ state: "visible", timeout: 5000 });
        // Two rows say what happens with a meeting: it is noticed, and recorded after a count that can be cancelled. Both on. A third asks who opens them.
        assert(await p.locator("input[data-onboarding-detect]").isChecked(), "Tell me when a meeting starts is on by default where it is supported");
        assert((await p.locator("#onboarding-detect-row").innerText()).includes("opens the microphone"), "the detection row says when");
        assert(await p.locator("input[data-onboarding-record]").isChecked(), "Record it automatically is on by default");
        assert((await p.locator("#onboarding-record-row").innerText()).includes("counts down first, and you can cancel"), "the record row says that it counts down and can be cancelled");
        assert(!(await p.locator("input[data-onboarding-lock]").isChecked()), "Ask for Touch ID to open Meetings is off by default");
        assert((await p.locator("#onboarding-lock-row").innerText()).includes("always encrypted"), "the lock row says that the meetings are encrypted either way");
        assert(await p.evaluate(() => { const s = document.querySelector(".onboarding-steps"); return s.scrollHeight <= s.clientHeight; }), "the Meetings step fits without scrolling");
        await p.locator("input[data-onboarding-lock]").check({ force: true });
        await p.locator("#onboarding-next").click();
        // Step 3: how Keep awake works, with the usual setup chosen.
        await p.locator("#onboarding-awake-step").waitFor({ state: "visible", timeout: 5000 });
        assert(await p.locator("input[data-onboarding-awake-on]").isChecked(), "Turn on when Lazy Worker opens is on by default");
        assert(await p.locator("#onboarding-beta").isHidden(), "the beta line stays on the first step");
        assert(await p.locator('[data-onboarding-awake="run"] input[value="untilStopped"]').isChecked(), "Keep awake starts with no limit");
        assert(await p.locator('[data-onboarding-awake="power"] input[value="charger"]').isChecked(), "Keep awake stays awake on the charger");
        assert(await p.locator("#onboarding-back").isVisible(), "the second step has Back");
        assert(await p.evaluate(() => { const s = document.querySelector(".onboarding-steps"); return s.scrollHeight <= s.clientHeight; }), "the Keep awake step fits without scrolling");
        await checkNoHorizontalOverflow(p, "onboarding keep awake");
        assert(!(await p.locator("input[data-onboarding-awake-screen]").isChecked()), "the screen turns off as usual unless the person asks");
        await p.locator('[data-onboarding-awake="run"] input[value="timer"]').check({ force: true });
        await p.locator("input[data-onboarding-awake-screen]").check({ force: true });
        await p.locator("#onboarding-next").click();
        await p.locator("#onboarding-permissions-step").waitFor({ state: "visible", timeout: 5000 });
        await p.locator('#onboarding [data-permission-row="microphone"]').waitFor({ state: "visible", timeout: 5000 });
        for (const id of ["microphone", "systemAudio", "screenRecording", "accessibility", "notifications"]) {
          assert(await p.locator(`#onboarding [data-permission-row="${id}"]`).isVisible(), `the permissions step lists ${id}`);
        }
        assert(await p.locator("#onboarding-next").isEnabled(), "Continue is enabled before anything is allowed");
        assert((await p.locator("#onboarding-permissions-later").innerText()).includes("Settings"), "the step says it can be done later in Settings");
        assert(await p.locator("#permission-window[data-open]").count() === 0, "nothing is asked by itself");
        // The row already says what it is for: Allow lets macOS ask at once, with no window in between.
        await p.locator('#onboarding [data-permission-action="microphone:allow"]').click();
        await p.waitForFunction(() => document.querySelector('#onboarding [data-permission-state="microphone"]')?.getAttribute("data-state") === "allowed", null, { timeout: 6000 });
        await checkNoHorizontalOverflow(p, "onboarding permissions");
        assert(await p.evaluate(() => { const s = document.querySelector(".onboarding-steps"); return s.scrollHeight <= s.clientHeight; }), "the permissions step fits without scrolling");
        // Back returns to the first step, and Continue goes on again.
        // A restart in the middle (macOS asks to reopen after Screen Recording) comes back to the same step and choices.
        await p.reload({ waitUntil: "load" });
        await p.locator("#onboarding-permissions-step").waitFor({ state: "visible", timeout: 8000 });
        assert(await p.locator('[data-onboarding-awake="run"] input[value="timer"]').isChecked(), "a restart keeps the choices of the setup");
        assert(await p.locator("input[data-onboarding-awake-screen]").isChecked(), "a restart keeps the screen choice of the setup");
        await p.locator("#onboarding-back").click();
        await p.locator("#onboarding-awake-step").waitFor({ state: "visible", timeout: 5000 });
        await p.locator("#onboarding-next").click();
        await p.locator("#onboarding-permissions-step").waitFor({ state: "visible", timeout: 5000 });
        await p.locator("#onboarding-next").click();
        await p.locator("#onboarding").waitFor({ state: "hidden", timeout: 5000 });
        assert(await p.locator("#caffeinate-run-mode-timer").isChecked(), "the choice of the Keep awake step reaches Awake");
        assert(await p.locator('#caffeinate-form [data-caffeinate-option="d"]').isChecked(), "Keep the screen on reaches Awake");
        assert(await p.evaluate(() => JSON.parse(localStorage.getItem("lazy-worker-preview-preferences")).meetings.requireTouchId), "the lock chosen in the setup is saved");
        assert(await p.locator('#caffeinate-form input[value="charger"]').first().isChecked(), "the screen choice leaves Stay awake as it was");
        // Turn on when Lazy Worker opens was left on: Keep awake is on now and marked for every launch.
        await p.waitForSelector('[data-home-tool="caffeinate"] .power[aria-checked="true"]', { timeout: 8000 });
        assert(await p.locator('[data-home-tool="caffeinate"] button.bolt-toggle').getAttribute("aria-pressed") === "true", "Keep awake is marked to turn on at open");
        await p.waitForTimeout(450);
        // No tour starts by itself: the guide opens only from its button.
        assert(await p.locator("#guide-window[data-open]").count() === 0, "no tour may open after the first run");
        assert(await p.locator("#home-start, .home-start-fold").count() > 0, "Home leads with the first steps");
      }
      await checkNoHorizontalOverflow(p, check.label);
      await ctx.close();
    }
    console.log("  ok  preview URL states (onboarding in four steps, key-missing, accessibility)");

    // 4a. The Quick launcher shortcut, now only in Settings: presets, recording, clearing and a stable toggle.
    {
      const ctx = await browser.newContext({ viewport: { width: 1040, height: 640 } });
      const p = await ctx.newPage();
      attachErrorGuards(p);
      await p.goto(`${base}/`);
      await waitForBoot(p);
      await p.locator('[data-view="settings"]').first().click();
      await p.locator("#launcher-shortcut-button").waitFor({ state: "visible", timeout: 5000 });
      // The sections of General fold, one open at a time, and a closed one still says what it holds.
      const section = id => p.locator(`[aria-controls="settings-${id}"]`);
      const openSections = () => p.locator('#settings-panel-general .settings-section-trigger[aria-expanded="true"]').evaluateAll(nodes => nodes.map(node => node.getAttribute("aria-controls")).join());
      assert(await openSections() === "settings-interface", "Settings starts on Interface alone");
      await section("startup").click();
      assert(await openSections() === "settings-startup", "opening a section closes the other");
      assert(await p.locator("#settings-interface").evaluate(node => node.inert) && await p.locator(".settings-section-head > p:visible").count() === 3, "a closed section takes no focus and keeps its summary");
      await section("interface").click();
      const presets = await p.locator("#launcher-shortcut-setting .shortcut-preset").count();
      assert(presets === 4, `expected 4 shortcut presets in Settings, got ${presets}`);
      // The app draws again each second. That takes no keyboard from a suggested shortcut, and moves no page scrolled to its end.
      const still = () => p.evaluate(() => ({ top: document.querySelector("main").scrollTop, preset: document.activeElement?.matches("#launcher-shortcut-setting .shortcut-preset") }));
      await p.locator("#launcher-shortcut-setting .shortcut-preset").first().focus();
      const settled = await p.evaluate(() => { const main = document.querySelector("main"); main.scrollTop = main.scrollHeight; return main.scrollTop; });
      assert(settled > 0, "Settings has something to scroll in this window");
      await p.waitForTimeout(2300);
      const later = await still();
      assert(later.preset && later.top === settled, `Settings stays as it was between drawings: ${JSON.stringify({ settled, later })}`);
      await p.locator("#launcher-shortcut-button").click();
      const recording = await p.locator("#launcher-shortcut-setting [data-launcher-field]").getAttribute("data-recording");
      assert(recording === "true", `expected shortcut field to enter recording mode (got ${recording})`);
      await p.keyboard.press("Escape");
      const boardKeys = p.locator("#whiteboard-shortcut-button");
      const keys = async field => (await field.innerText()).replace(/\s/g, "");
      assert(await keys(boardKeys) === "⌥⇧D", "Screen starts with its own shortcut");
      await boardKeys.click();
      await p.keyboard.press("Alt+Space");
      assert(await keys(boardKeys) === "⌥⇧D", "Screen cannot take the launcher shortcut");
      await boardKeys.click();
      await p.keyboard.press("Control+Shift+KeyG");
      await p.waitForFunction(() => document.querySelector("#whiteboard-shortcut-button")?.textContent.includes("G"));
      await p.reload();
      await waitForBoot(p);
      await p.locator('[data-view="settings"]').first().click();
      assert(await keys(boardKeys) === "⌃⇧G", "Screen keeps a custom shortcut after reload");
      const launcherKeys = p.locator("#launcher-shortcut-button");
      const original = await keys(launcherKeys);
      await launcherKeys.click();
      await p.keyboard.press("Control+Shift+KeyG");
      assert(await keys(launcherKeys) === original, "Launcher cannot take the Screen shortcut");
      // Clearing unassigns the shortcut without error and switches the field to the Set shortcut placeholder.
      await p.locator("#launcher-shortcut-setting [data-launcher-clear]").click();
      await p.waitForTimeout(150);
      assert(await p.locator("#launcher-shortcut-setting .shortcut-placeholder").isVisible(), "expected Set shortcut placeholder after clearing");
      // Toggling off keeps the suggested presets in place (dimmed, never disappearing).
      await p.locator('#launcher-enabled').click({ force: true });
      await p.waitForTimeout(150);
      const presetsAfterOff = await p.locator("#launcher-shortcut-setting .shortcut-preset").count();
      assert(presetsAfterOff === 4, `expected 4 presets to stay visible when toggled off, got ${presetsAfterOff}`);
      await ctx.close();
    }
    console.log("  ok  Quick launcher shortcut in Settings: presets, recording, clearing, stable toggle");

    // 4b. Permissions and privacy: one row each, states read without asking, and every Allow explains first.
    {
      const ctx = await browser.newContext({ viewport: { width: 1040, height: 640 } });
      const p = await ctx.newPage();
      attachErrorGuards(p);
      await p.goto(`${base}/?accessibility=required&first-use&notify-ask&screen-off`);
      await waitForBoot(p);
      await p.locator('[data-view="settings"]').first().click();
      await p.locator("#settings-tab-permissions").click();
      // The groups fold, one open at a time, and the one that waits says so with the dot of its tab.
      const section = id => p.locator(`#settings-panel-permissions [aria-controls="settings-${id}"]`);
      const opened = (tab = "permissions") => p.locator(`#settings-panel-${tab} .settings-section-trigger[aria-expanded="true"]`).evaluateAll(nodes => nodes.map(node => node.getAttribute("aria-controls")).join());
      await section("permissions-activity").waitFor({ state: "visible", timeout: 5000 });
      assert(await opened() === "settings-sharing", "Permissions and privacy opens on its first section");
      await p.waitForFunction(() => document.querySelector('[data-permission-group="activity"] .settings-section-head > p')?.hasAttribute("data-pending"), null, { timeout: 5000 });
      assert(await p.locator('[data-permission-group="meetings"] .settings-section-head > p').innerText() === "Microphone, System audio, Screen recording", "a closed group names its permissions");
      await section("permissions-meetings").click();
      assert(await opened() === "settings-permissions-meetings", "opening a group closes the one that was open");
      await p.locator('#settings-panel-permissions [data-permission-row="microphone"]').waitFor({ state: "visible", timeout: 5000 });
      const state = id => p.locator(`#settings-panel-permissions [data-permission-state="${id}"]`).getAttribute("data-state");
      await p.waitForFunction(() => document.querySelector('#settings-panel-permissions [data-permission-state="accessibility"]')?.getAttribute("data-state") === "missing", { timeout: 5000 });
      assert((await state("microphone")) === "missing", "the microphone that was never asked shows as missing");
      assert((await state("accessibility")) === "missing", "Accessibility that is required shows as missing");
      assert((await p.locator('#settings-panel-permissions [data-permission-state="systemAudio"]').isHidden()), "a permission macOS cannot report shows no state");
      assert((await p.locator('#settings-panel-permissions [data-permission-state="localNetwork"]').isHidden()), "Local network shows no state");
      assert(await p.locator("#hide-while-sharing").isDisabled(), "the hide while sharing switch waits for Accessibility");
      assert(await p.locator('#sharing-missing [data-permission-missing]').isVisible(), "the switch says why it is off");
      // The row says what it is for, so Allow asks macOS at once: no window repeats it, and the row turns to allowed.
      await p.locator('#settings-panel-permissions [data-permission-action="microphone:allow"]').click();
      assert(await p.locator("#permission-window[data-open]").count() === 0, "Allow in the list opens no explanation window");
      await p.waitForFunction(() => document.querySelector('#settings-panel-permissions [data-permission-state="microphone"]')?.getAttribute("data-state") === "allowed", { timeout: 5000 });
      await checkNoHorizontalOverflow(p, "permissions tab");
      // The other tabs fold the same way.
      await p.locator("#settings-tab-notifications").click();
      assert(await opened("notifications") === "settings-alerts", "Notifications opens on Alerts");
      await p.locator('[aria-controls="settings-sound"]').click();
      assert(await opened("notifications") === "settings-sound", "Sound opens and Alerts closes");
      await p.locator("#settings-tab-about").click();
      assert(await opened("about") === "settings-updates", "About opens on Updates");
      // The permission missing where it bites: Appear active in Home and Meetings own status.
      await p.locator('.sidebar [data-view="tools"]').click();
      await p.locator('[data-permission-missing="activity"]').first().waitFor({ state: "visible", timeout: 5000 });
      await ctx.close();
    }
    console.log("  ok  permissions and privacy: rows, states, and explanations");

    // 4c. A paired device: its page with the ways in, Ask for access where one is off, its permissions here while it is
    // offline, and Connect a device with its two halves, the result of each and mutual control.
    {
      const ctx = await browser.newContext({ viewport: { width: 1040, height: 640 } });
      const p = await ctx.newPage();
      attachErrorGuards(p);
      await p.goto(`${base}/?preview&files-off&shell-off&remote-screen=off&pair-in`);
      await waitForBoot(p);
      await p.locator('.sidebar [data-view="devices"]').click();
      await p.locator("#device-list .device-toggle").first().click();
      const pane = p.locator(".device-pane[data-open]");
      await pane.locator("[data-tab]").first().waitFor({ state: "visible", timeout: 5000 });
      const tabs = await pane.locator("[data-tab]").evaluateAll(nodes => nodes.map(node => node.dataset.tab));
      assert(tabs.join() === "tools,apps,actions,permissions", `a device you control has four tabs, got ${tabs.join()}`);
      const ways = pane.locator(".device-actions");
      for (const name of ["Screen", "Files", "Terminal", "Mailbox"]) {
        assert(await ways.locator("button", { hasText: name }).count() === 1, `${name} shows once, in the header`);
      }
      assert(await pane.locator(".device-open").isEnabled(), "Open its Lazy Worker is on for an online device");
      // Files, Terminal and Screen are off on that device: the menu asks for each one.
      await ways.locator('button[aria-haspopup="true"]').click();
      const asks = p.locator(".menu-item:visible", { hasText: "Ask for" });
      await asks.first().waitFor({ state: "visible", timeout: 5000 });
      assert(await asks.count() === 3, `the menu asks for the three ways that are off, got ${await asks.count()}`);
      await p.keyboard.press("Escape");
      await checkNoHorizontalOverflow(p, "controlled device");
      // An offline device keeps its page, says so once with Try again, and its permissions here stay usable.
      const back = p.locator(".text-link:visible", { hasText: "All devices" }).first();
      await back.click();
      await p.locator(".device-pane[data-open]").waitFor({ state: "hidden", timeout: 5000 });
      await p.locator("#device-list .device-toggle").nth(1).evaluate(node => node.click());
      const offline = p.locator(".device-pane[data-open] .device-offline");
      await offline.waitFor({ state: "visible", timeout: 5000 });
      assert(await offline.locator("button:visible").count() === 1, "the offline notice has one Try again");
      assert(await pane.locator('[data-tab="permissions"]').isEnabled(), "its permissions here stay usable while offline");
      assert(await pane.locator(".device-open").isDisabled(), "Open its Lazy Worker waits while offline");
      await back.click();
      // Letting another device control this one: a code with what it may do beside it, and a result that stays open.
      const connect = p.locator(".pair-window:visible");
      const size = async () => { const box = await connect.boundingBox(); return `${Math.round(box.width)}x${Math.round(box.height)}`; };
      await p.locator("#add-device").click();
      await connect.locator('[data-mode="allow"]').waitFor({ state: "visible", timeout: 5000 });
      const question = await connect.locator("#add-device-body").evaluate(node => [node.scrollHeight, node.clientHeight]);
      assert(question[0] <= question[1], `the question fits with no scroll (${question.join(" in ")})`);
      await connect.locator('[data-mode="allow"]').click();
      // The first code says what macOS will ask, in front of the window. The person answers it once.
      const asked = p.locator("#permission-window[data-open]");
      await asked.locator(".action-footer button").click();
      await asked.waitFor({ state: "hidden", timeout: 5000 });
      await connect.locator(".pair-code:visible").waitFor({ state: "visible", timeout: 8000 });
      await p.waitForTimeout(700);
      const first = await size();
      assert(await connect.locator(".shortcut-card:visible").count() === 2, "a code comes with two shortcuts");
      assert(await connect.locator('[data-shortcut="recommended"][aria-checked="true"]:visible').count() === 1, "Recommended is chosen until the person picks another");
      // A choice of the time of Terminal is drawn over the edge of the window, and is still a press inside it.
      await connect.locator('[data-sensitive="shell"]:visible input').evaluate(node => node.click());
      await connect.locator('[data-sensitive="shell"]:visible .sensitive-duration').click();
      await p.locator(".context-menu .menu-item").last().click();
      await p.waitForTimeout(300);
      assert(await connect.count() === 1, "choosing a time with the mouse keeps the window open");
      const result = connect.locator(".pair-result:visible .guide-actions");
      await result.waitFor({ state: "visible", timeout: 15000 });
      await p.waitForTimeout(9000);
      assert(await result.isVisible(), "the pairing result does not close by itself");
      assert(await result.locator("button").count() === 2, "the result offers adjust and done");
      // Adjusting opens the page of that device on its permissions. Turning Files on asks for its folders in front of it.
      await result.locator("button").first().click();
      await pane.locator(".sensitive-group input[type=checkbox]:visible").first().evaluate(node => node.click());
      const folders = p.locator("#files-grant-window[data-open]");
      await folders.waitFor({ state: "visible", timeout: 5000 });
      const front = await p.evaluate(() => document.elementFromPoint(innerWidth / 2 + 100, innerHeight / 2)?.closest(".log-overlay")?.id);
      assert(front === "files-grant-window", `the folders of Files open in front, got ${front}`);
      await p.keyboard.press("Escape");
      await p.locator("#files-grant-window").waitFor({ state: "hidden", timeout: 5000 });
      assert(await pane.count() === 1, "closing the folders goes back to the permissions");
      // Controlling another device: its code is typed here, and one switch lets it control this one too.
      await back.click();
      await p.locator("#add-device").click();
      await connect.locator('[data-mode="control"]').click();
      // Any device that was found can be chosen, also one whose code this device does not see.
      await connect.locator(".found-row:visible").last().click();
      await connect.locator(".pair-code-field").waitFor({ state: "visible", timeout: 5000 });
      await p.locator("#add-device-back").click();
      await connect.locator(".step-row:visible").click();
      await connect.locator("input:visible").first().fill("studio.local");
      await p.keyboard.press("Enter");
      await connect.locator(".pair-code-field").waitFor({ state: "visible", timeout: 5000 });
      await connect.locator(".pair-form input:visible").first().fill("ana");
      await connect.locator(".pair-code-field").fill("123456");
      const mutual = connect.locator("[data-mutual]");
      await mutual.waitFor({ state: "attached", timeout: 15000 });
      await result.waitFor({ state: "visible", timeout: 15000 });
      assert(!await mutual.isChecked(), "mutual control starts off");
      // The permissions are folded under the switch: closed, they take no room and nothing in them can be reached.
      const folded = shut => p.waitForFunction(shut => { const box = document.querySelector(".mutual-choices").parentElement; return (box.getBoundingClientRect().height < 1) === shut; }, shut, { timeout: 8000 });
      await folded(true);
      await mutual.evaluate(node => node.click());
      await folded(false);
      assert(await connect.locator('.mutual-section [data-shortcut="recommended"][aria-checked="true"]').count() === 1, "what it gives is the recommended permissions");
      await mutual.evaluate(node => node.click());
      await folded(true);
      assert(!await mutual.isChecked(), "the same switch takes the access back");
      await ctx.close();
    }
    // An app that is open without its connection warns in its row, and the row keeps its shape.
    {
      const ctx = await browser.newContext({ viewport: { width: 1040, height: 640 } });
      const p = await ctx.newPage();
      attachErrorGuards(p);
      await p.goto(`${base}/?preview&app-running`);
      await waitForBoot(p);
      await p.locator('.sidebar [data-section="ai"]').click();
      const chip = p.locator('.route-chip[data-app="claude-app"]');
      await chip.click();
      await p.locator(".route-window .route-power-tip:not([hidden]) button").first().click();
      await p.locator(".route-window .route-option:not([data-disabled])").filter({ hasText: "Shared internet" }).first().click();
      const row = p.locator(".proxy-app-card").filter({ has: chip });
      await row.locator(".proxy-card-status-tip[data-warning]").waitFor({ state: "visible", timeout: 5000 });
      const middle = async part => { const box = await part.boundingBox(); return box.y + box.height / 2; };
      const apart = Math.abs(await middle(chip) - await middle(row.locator(".proxy-card-open")));
      assert(apart < 1, `the connection and the button of an app share a line beside a warning (${apart} px apart)`);
      await ctx.close();
    }
    // While a code waits, every permission is in sight beside it, also with Files and Terminal on, and no choice closes the window.
    {
      const ctx = await browser.newContext({ viewport: { width: 1040, height: 640 } });
      const p = await ctx.newPage();
      attachErrorGuards(p);
      await p.goto(`${base}/?preview`);
      await waitForBoot(p);
      await p.locator('.sidebar [data-view="devices"]').click();
      await p.locator("#add-device").click();
      const connect = p.locator(".pair-window:visible");
      const size = async () => { const box = await connect.boundingBox(); return `${Math.round(box.width)}x${Math.round(box.height)}`; };
      await connect.locator('[data-mode="allow"]').click();
      const asked = p.locator("#permission-window[data-open]");
      await asked.locator(".action-footer button").click();
      await asked.waitFor({ state: "hidden", timeout: 5000 });
      await connect.locator(".pair-code:visible").waitFor({ state: "visible", timeout: 8000 });
      await p.waitForTimeout(700);
      const first = await size();
      await connect.locator('[data-sensitive="shell"]:visible input').evaluate(node => node.click());
      await connect.locator('[data-sensitive="files"]:visible input').evaluate(node => node.click());
      const choose = p.locator("#files-grant-window[data-open]");
      await choose.waitFor({ state: "visible", timeout: 5000 });
      // The widest choice says the most: even so, nothing scrolls to reach the button.
      for (const scope of [2, 0]) {
        await choose.locator(".files-choice").first().locator("button").nth(scope).click();
        await p.waitForTimeout(500);
        const cut = await choose.locator(".action-body").evaluate(node => node.scrollHeight - node.clientHeight);
        assert(cut <= 1, `the folders of Files fit their window, ${cut}px are out of sight`);
      }
      await choose.locator("button[type=submit]").click();
      await choose.waitFor({ state: "hidden", timeout: 5000 });
      assert(await connect.locator(".sensitive-duration:visible").count() === 2, "Files and Terminal are both on");
      // Every time of both, chosen with the mouse where it is drawn, keeps the window and its code.
      for (const id of ["files", "shell"]) {
        const time = connect.locator(".sensitive-row", { has: p.locator(`[data-sensitive="${id}"]`) }).locator(".sensitive-duration");
        for (let index = 0; index < 4; index += 1) {
          await time.click();
          const item = p.locator(".context-menu .menu-item:visible").nth(index);
          await item.waitFor({ state: "visible", timeout: 5000 });
          await item.click();
          await p.waitForTimeout(250);
          assert(await connect.locator(".pair-code:visible").count() === 1, `time ${index + 1} of ${id} keeps the window open`);
        }
      }
      await p.waitForTimeout(600);
      assert(await size() === first, "the window keeps its size when permissions change");
      const room = await connect.evaluate(node => {
        const body = node.querySelector(".pair-body");
        return { hidden: body.scrollHeight - body.clientHeight, thin: Math.min(...[...node.querySelectorAll(".sensitive-row")].map(row => row.children[1].getBoundingClientRect().width)) };
      });
      assert(room.hidden <= 1, `every permission shows without scrolling, ${room.hidden}px are out of sight`);
      assert(room.thin > 250, `the words of Files and Terminal keep their room, got ${room.thin}px`);
      await ctx.close();
    }
    // A device that took this one off its list says so once, with the two ways out: pair again, or forget it.
    {
      const ctx = await browser.newContext({ viewport: { width: 1040, height: 640 } });
      const p = await ctx.newPage();
      attachErrorGuards(p);
      await p.goto(`${base}/?preview&denied`);
      await waitForBoot(p);
      await p.locator('.sidebar [data-view="devices"]').click();
      await p.locator("#device-list .device-toggle").first().click();
      const ways = p.locator(".device-pane[data-open] .device-offline button:visible");
      await ways.first().waitFor({ state: "visible", timeout: 5000 });
      assert(await ways.count() === 2, `a device that denies this one offers two ways out, got ${await ways.count()}`);
      await ways.last().click();
      await p.locator(".confirm-card:visible").waitFor({ state: "visible", timeout: 5000 });
      await p.keyboard.press("Escape");
      await ways.first().click();
      await p.locator(".pair-window .found-row:visible, .pair-window .step-row:visible").first().waitFor({ state: "visible", timeout: 5000 });
      await ctx.close();
    }
    // A device that was paired here before with Messages only is not mutual control. The switch raises it, and off gives that back.
    {
      const ctx = await browser.newContext({ viewport: { width: 1040, height: 640 } });
      const p = await ctx.newPage();
      attachErrorGuards(p);
      await p.goto(`${base}/?preview&mutual=known`);
      await waitForBoot(p);
      await p.locator('.sidebar [data-view="devices"]').click();
      await p.locator("#add-device").click();
      const connect = p.locator(".pair-window:visible");
      await connect.locator('[data-mode="control"]').click();
      const asked = p.locator("#permission-window[data-open]");
      await asked.locator(".action-footer button").click();
      await asked.waitFor({ state: "hidden", timeout: 5000 });
      await connect.locator(".step-row:visible").click();
      await connect.locator("input:visible").first().fill("studio.local");
      await p.keyboard.press("Enter");
      await connect.locator(".pair-code-field").waitFor({ state: "visible", timeout: 5000 });
      await connect.locator(".pair-form input:visible").first().fill("ana");
      await connect.locator(".pair-code-field").fill("123456");
      await connect.locator(".pair-result:visible .guide-actions").waitFor({ state: "visible", timeout: 15000 });
      const mutual = connect.locator("[data-mutual]");
      const shortcut = name => connect.locator(`.mutual-section [data-shortcut="${name}"][aria-checked="true"]`);
      const settled = on => p.waitForFunction(on => { const box = document.querySelector("[data-mutual]"); return !box.disabled && box.checked === on; }, on, { timeout: 8000 });
      await settled(false);
      assert(await shortcut("messages").count() === 1, "a device paired with Messages only says so, with mutual control off");
      await mutual.evaluate(node => node.click());
      await settled(true);
      assert(await shortcut("recommended").count() === 1, "mutual control raises a device that only left messages");
      await mutual.evaluate(node => node.click());
      await settled(false);
      assert(await shortcut("messages").count() === 1, "turning it off gives back Messages only and keeps the device");
      await ctx.close();
    }
    // With remote access off here nobody comes in, but what this device lends goes out from here and stays in its hands.
    {
      const ctx = await browser.newContext({ viewport: { width: 1040, height: 640 } });
      const p = await ctx.newPage();
      attachErrorGuards(p);
      await p.goto(`${base}/?preview&remote=off&mailbox-gone`);
      await waitForBoot(p);
      await p.locator('.sidebar [data-view="devices"]').click();
      await p.locator("#device-list .device-toggle").first().click();
      const pane = p.locator(".device-pane[data-open]");
      await pane.locator('[data-tab="permissions"]').click();
      await pane.locator(".permissions-paused").waitFor({ state: "visible", timeout: 5000 });
      const inert = id => pane.locator(`[data-capability="${id}"]`).evaluate(node => node.closest("[inert]") !== null);
      for (const id of ["tools", "actions", "screen"]) assert(await inert(id), `${id} waits while remote access is off`);
      for (const id of ["passThrough", "providers"]) assert(!await inert(id), `${id} can still be turned off while remote access is off`);
      const internet = pane.locator('[data-capability="passThrough"]');
      assert(await internet.isChecked(), "the internet starts lent");
      await pane.locator(".may-row", { has: p.locator('[data-capability="passThrough"]') }).locator(".permission-words").click();
      await p.waitForTimeout(4000);
      assert(!await internet.isChecked(), "the internet stays off after the app answered");
      // A notice of a mailbox that is off now opens the page of its device, never an empty conversation.
      await p.locator("#bell-button").click();
      await p.locator("#bell-window").waitFor({ state: "visible", timeout: 5000 });
      await p.locator("#bell-list button:visible", { hasText: "Mac mini de la sala" }).first().click();
      await pane.getByText("You don’t control Mac mini de la sala").waitFor({ state: "visible", timeout: 5000 });
      await p.waitForTimeout(600);
      assert(await p.locator("#mailbox-window[data-open]").count() === 0, "a mailbox that is off opens no empty window");
      await ctx.close();
    }
    console.log("  ok  Devices: header, Ask for access, offline page, both halves of Connect a device, mutual control, lending while remote access is off, a mailbox that is gone");

    // 4d. The question before an action (`confirmCard`): a card at the button that asked. Nothing of the page moves, the card
    // is whole in the window (and in the window that holds its button), and Escape, the cross or a press outside answer it.
    {
      const ctx = await browser.newContext({ viewport: { width: 1040, height: 640 } });
      const p = await ctx.newPage();
      attachErrorGuards(p);
      await p.goto(`${base}/?remote=keys`);
      await waitForBoot(p);
      const card = p.locator(".confirm-card");
      const inside = async (label, bounds) => {
        const box = await card.boundingBox();
        assert(box, `${label}: the question shows`);
        const room = bounds ?? { x: 0, y: 0, width: 1040, height: 640 };
        assert(box.x >= room.x - 0.5 && box.y >= room.y - 0.5 && box.x + box.width <= room.x + room.width + 0.5 && box.y + box.height <= room.y + room.height + 0.5,
          `${label}: the question stays whole inside its room (${JSON.stringify(box)} in ${JSON.stringify(room)})`);
      };
      // Devices › this device › Access › Turn off remote access.
      await p.locator('.sidebar [data-view="devices"]').click();
      await p.locator(".device-self-row .device-toggle").click();
      await p.locator('.device-pane[data-open] [data-tab="access"]').click();
      const off = p.locator(".device-pane[data-open] button:visible", { hasText: "Turn off remote access" });
      await off.waitFor({ state: "visible", timeout: 5000 });
      await p.waitForTimeout(400);
      const rows = p.locator(".device-pane[data-open] .device-access");
      const before = await rows.evaluateAll(nodes => nodes.map(node => JSON.stringify(node.getBoundingClientRect())));
      await off.click();
      await card.waitFor({ state: "visible", timeout: 5000 });
      await p.waitForTimeout(300);
      await inside("Turn off remote access");
      const after = await rows.evaluateAll(nodes => nodes.map(node => JSON.stringify(node.getBoundingClientRect())));
      assert(before.join() === after.join(), "the question moves nothing of the page");
      assert(await off.getAttribute("aria-expanded") === "true", "the button that asked says its question is open");
      assert(await p.evaluate(() => document.activeElement?.classList.contains("confirm-no")), "the focus goes to the cross of the question");
      assert(await card.getAttribute("role") === "alertdialog", "the question is an alert dialog");
      await p.keyboard.press("Escape");
      await card.waitFor({ state: "detached", timeout: 5000 });
      assert(await p.locator(".device-pane[data-open]").count() === 1, "Escape answers the question and leaves the device page open");
      assert(await off.evaluate(node => node === document.activeElement), "the focus goes back to the button that asked");
      // A press outside answers it too, and a press on its button closes it without opening it again.
      await off.click();
      await card.waitFor({ state: "visible", timeout: 5000 });
      await p.mouse.click(700, 120);
      await card.waitFor({ state: "detached", timeout: 5000 });
      await off.click();
      await card.waitFor({ state: "visible", timeout: 5000 });
      await off.click();
      await card.waitFor({ state: "detached", timeout: 5000 });
      // Inside a window: the bell's Clear all asks over the window, and Escape closes only the question.
      await p.locator("#bell-button").click();
      await p.locator("#bell-window").waitFor({ state: "visible", timeout: 5000 });
      const clear = p.locator("#bell-window button:visible", { hasText: "Clear all" });
      if (await clear.count() > 0) {
        await clear.click();
        await card.waitFor({ state: "visible", timeout: 5000 });
        await p.waitForTimeout(300);
        await inside("Clear all notifications", await p.locator("#bell-window .log-window").boundingBox());
        await p.keyboard.press("Escape");
        await card.waitFor({ state: "detached", timeout: 5000 });
        assert(await p.locator("#bell-window[data-open]").count() === 1, "Escape answers the question and keeps the window");
      }
      await p.keyboard.press("Escape");
      await p.locator("#bell-window").waitFor({ state: "hidden", timeout: 5000 });
      // In a menu: Delete of a meeting asks beside its row, and answering keeps the menu as it was.
      await p.locator('.sidebar [data-view="meetings"]').click();
      const more = p.locator(".lib-row-more").first();
      await more.waitFor({ state: "visible", timeout: 8000 });
      await p.waitForTimeout(600);
      await more.evaluate(node => node.scrollIntoView({ block: "center" }));
      await p.waitForTimeout(300);
      await more.click();
      const menu = p.locator('.more-menu:has(.lib-row-more[aria-expanded="true"]) .more-menu-panel');
      const del = menu.locator(".menu-item", { hasText: "Delete" });
      await del.waitFor({ state: "visible", timeout: 5000 });
      await p.waitForTimeout(300);
      const menuBefore = await menu.boundingBox();
      await del.click();
      await card.waitFor({ state: "visible", timeout: 5000 });
      await p.waitForTimeout(300);
      await inside("Delete a meeting");
      assert(JSON.stringify(await menu.boundingBox()) === JSON.stringify(menuBefore), "the question leaves the menu as it was");
      await card.locator(".confirm-no").click();
      await card.waitFor({ state: "detached", timeout: 5000 });
      assert(await more.getAttribute("aria-expanded") === "true", "the cross answers the question and keeps the menu");
      await ctx.close();

      // The floating panel: Stop asks in a card that stays whole in the pill, the smallest size.
      const fctx = await browser.newContext({ viewport: { width: 700, height: 460 } });
      const fp = await fctx.newPage();
      attachErrorGuards(fp);
      await fp.goto(`${base}/floating.html?preview&stage&size=minimal&lang=en`);
      const stop = fp.locator(".float-stop");
      await stop.waitFor({ state: "visible", timeout: 15000 });
      await fp.waitForTimeout(600);
      await stop.click();
      const fcard = fp.locator(".confirm-card");
      await fcard.waitFor({ state: "visible", timeout: 5000 });
      await fp.waitForTimeout(300);
      const pill = await fp.locator(".float").boundingBox();
      const fbox = await fcard.boundingBox();
      assert(fbox.x >= pill.x - 0.5 && fbox.y >= pill.y - 0.5 && fbox.x + fbox.width <= pill.x + pill.width + 0.5 && fbox.y + fbox.height <= pill.y + pill.height + 0.5,
        `Stop asks inside the pill (${JSON.stringify(fbox)} in ${JSON.stringify(pill)})`);
      await fp.keyboard.press("Escape");
      await fcard.waitFor({ state: "detached", timeout: 5000 });
      await fctx.close();
    }
    console.log("  ok  questions float at their button: nothing moves, whole in their window, Escape/cross/outside answer");

    // 4b. Meetings: the preparation strip, a compact document header with Details, tasks on top, an inline voice answer.
    {
      const open = async (query, setup) => {
        const ctx = await browser.newContext({ viewport: { width: 1040, height: 640 }, locale: "en-US" });
        const p = await ctx.newPage();
        attachErrorGuards(p);
        await p.goto(`${base}/${query}`);
        await waitForBoot(p);
        await p.locator('.sidebar [data-view="meetings"]').click();
        await setup(p);
        await ctx.close();
      };
      // The bell: what only informs sits below and is not counted, and going to a place takes its news away.
      await open("?meetings=models-missing", async p => {
        const count = () => p.locator("#bell-count").textContent();
        const openBell = async () => {
          await p.locator("#bell-button").click();
          await p.locator("#bell-window").waitFor({ state: "visible", timeout: 5000 });
        };
        await openBell();
        assert(await p.locator("#bell-list > li").count() === 3 && await p.locator("#bell-quiet-list > li").count() === 2, "the bell shows both groups");
        assert(await count() === "3", "the bell counts only what asks for something");
        await checkNoHorizontalOverflow(p, "bell window");
        await p.keyboard.press("Escape");
        await p.locator("#bell-window").waitFor({ state: "hidden", timeout: 5000 });
        await openBell();
        assert(await p.locator("#bell-list > li").count() === 2 && await p.locator("#bell-quiet-list > li").count() === 1, "news goes once seen, and what is still true stays");
      });
      // Downloads still running: the strip says what is missing, says it can record, and opens the picker directly.
      await open("?meetings=models-missing", async p => {
        const strip = p.locator(".meetings-prep");
        await strip.waitFor({ state: "visible", timeout: 5000 });
        await p.waitForFunction(() => document.querySelector(".meetings-prep")?.textContent?.includes("when this finishes"), null, { timeout: 5000 }).catch(() => {});
        assert((await strip.textContent())?.includes("You can record when this finishes"), "the strip says when recording will be possible");
        await p.locator(".meetings-prep-summaries .access-action").click();
        await p.locator("#meetings-pick-window, .meetings-pick-window").first().waitFor({ state: "visible", timeout: 5000 });
        await checkNoHorizontalOverflow(p, "meetings strip");
      });
      // Only the summaries missing: the strip says you can record now and offers Choose.
      await open("", async p => {
        await p.locator(".meetings-prep").waitFor({ state: "visible", timeout: 5000 });
        await p.waitForFunction(() => document.querySelector(".meetings-prep")?.textContent?.includes("You can record now"), null, { timeout: 5000 }).catch(() => {});
        assert((await p.locator(".meetings-prep").textContent())?.includes("You can record now"), "the strip says You can record now");
      });
      // Claude Code writes the summaries: one press installs and signs in, one window holds the steps and the models.
      await open("", async p => {
        const claude = name => p.locator(`[data-claude="${name}"]`);
        await p.locator(".meetings-prep-summaries .access-action").click();
        await p.locator('[data-option="claude"]').click();
        await p.locator('.claude-steps li[data-state="now"] .lucide-loader-circle').waitFor({ state: "visible", timeout: 5000 });
        await claude("sonnet").waitFor({ state: "visible", timeout: 15000 });
        assert(await claude("sonnet").getAttribute("aria-checked") === "true", "the suggested model comes chosen");
        await checkNoHorizontalOverflow(p, "Claude Code window");
        await claude("opus").click();
        await p.keyboard.press("Escape");
        await p.locator('[data-option="claude"][aria-checked="true"]').waitFor({ state: "visible", timeout: 5000 });
        await p.locator('[data-option="claude"]').click();
        assert(await claude("opus").getAttribute("aria-checked") === "true", "the model stays chosen");
        await claude("done").click();
        await p.locator("#meetings-pick-window, .meetings-pick-window").first().waitFor({ state: "hidden", timeout: 5000 });
        assert((await p.locator(".meetings-meter").textContent())?.includes("Opus"), "the library says who writes");
      });
      // Its session ended: the strip says so, and its one button leads to the sign-in.
      await open("?claude=expired", async p => {
        await p.locator(".meetings-prep-summaries").getByText("Claude is signed out").waitFor({ state: "visible", timeout: 5000 });
        await p.locator(".meetings-prep-summaries .access-action").click();
        await p.locator('[data-claude="done"]').waitFor({ state: "visible", timeout: 15000 });
        await p.locator('[data-claude="done"]').click();
        await p.locator(".meetings-prep-summaries").waitFor({ state: "hidden", timeout: 5000 });
      });
      // Its version is too old: the row and the window ask for the update, and the window goes on once it is done.
      await open("?claude=old", async p => {
        await p.locator(".meetings-prep-summaries .access-action").click();
        const option = p.locator('[data-option="claude"]');
        await option.getByText("Update Claude Code first").waitFor({ state: "visible", timeout: 5000 });
        await option.click();
        await p.locator(".claude-steps").getByText("Update Claude Code").waitFor({ state: "visible", timeout: 5000 });
        await checkNoHorizontalOverflow(p, "Claude Code update");
        await p.locator('[data-claude="sonnet"]').waitFor({ state: "visible", timeout: 15000 });
      });
      // The AI models page saves each choice as it is made, and Undo takes back one at a time.
      await open("?meetings=copilot&server-samples", async p => {
        const saved = () => p.evaluate(() => JSON.parse(localStorage.getItem("lazy-worker-preview-preferences") ?? "{}").meetings.summary);
        const waitSaved = (what, wanted) => p.waitForFunction(value => {
          const { engine, effort } = JSON.parse(localStorage.getItem("lazy-worker-preview-preferences") ?? "{}").meetings?.summary ?? {};
          return `${engine?.server ?? engine?.plan}/${engine?.model ?? "follows"}/${effort}/${engine?.suggested ?? false}` === value;
        }, wanted, { timeout: 5000 }).catch(async () => assert(false, `${what}: ${JSON.stringify(await saved())}`));
        const focus = key => p.locator(`[data-models-focus="${key}"]`);
        await p.locator(".meetings-gear").click();
        await p.locator("#meetings-settings-tab-summaries").click();
        await p.locator('[data-models-open="summary"]').click();
        await focus("model:claude-opus-5.5").waitFor({ state: "visible", timeout: 5000 });
        assert(await focus("undo").isDisabled(), "nothing to undo when the page opens");
        assert(await focus("save").count() === 0, "the page has no Save");
        await focus("model:claude-opus-5.5").click();
        await waitSaved("a model is saved when it is chosen", "copilot/claude-opus-5.5/medium/false");
        await focus("model:claude-sonnet-5.6").click();
        await waitSaved("the suggested model of a plan is saved as the suggestion", "copilot/follows/medium/false");
        await focus("who").selectOption("provider:p-openrouter");
        await waitSaved("a service takes its suggested model", "p-openrouter/openai/gpt-6.2-sol/low/true");
        await focus("who").selectOption("provider:p-ollama");
        await p.locator(".meetings-models-detail [role=status]").waitFor({ state: "visible", timeout: 5000 });
        await waitSaved("a service with nothing to suggest waits for the person", "p-openrouter/openai/gpt-6.2-sol/low/true");
        await checkNoHorizontalOverflow(p, "AI models page");
        await focus("undo").click();
        await focus("undo").click();
        await waitSaved("Undo takes back the service", "copilot/follows/medium/false");
        await focus("undo").click();
        await waitSaved("Undo takes back the model", "copilot/claude-opus-5.5/medium/false");
        await focus("undo").click();
        await waitSaved("Undo ends at what the page opened with", "copilot/claude-sonnet-5.5/medium/false");
        assert(await focus("undo").isDisabled(), "nothing left to undo");
      });
      // Slides needs a small model of this device, whatever model reads them: turning it on asks for that model once. The
      // sample refuses a second request for a model that downloads, as the app does.
      await open("?meetings=models-missing", async p => {
        await p.locator(".meetings-gear").click();
        await p.locator("#meetings-settings-tab-summaries").click();
        const slides = p.locator('.meetings-task-row:has([data-models-open="slides"]) input[type=checkbox]');
        await slides.waitFor({ state: "attached", timeout: 5000 });
        const saved = on => p.waitForFunction(wanted => JSON.parse(localStorage.getItem("lazy-worker-preview-preferences") ?? "{}").meetings?.sharedScreens === wanted, on, { timeout: 5000 });
        for (const on of [false, true]) {
          await slides.evaluate(input => input.click());
          await saved(on);
        }
        await p.waitForTimeout(500);
        assert(await p.getByText("already downloading").count() === 0, "turning Slides on does not say that its model is already downloading");
      });
      // Everything ready: the strip is gone.
      await open("?meetings=models-ready", async p => {
        await p.waitForTimeout(600);
        await p.waitForFunction(() => document.querySelector(".lib-banner")?.getBoundingClientRect().height === 0, null, { timeout: 3000 }).catch(() => {});
        assert(await p.locator(".meetings-prep-box").getAttribute("inert") !== null, "nothing is missing, so the preparation strip is folded away");
        assert((await p.locator(".lib-banner").boundingBox())?.height === 0, "the folded strip takes no room");
        // With nothing missing the status of the header is the one that shows, and it says what it is in a tip.
        await p.locator(".meetings-status-chip").waitFor({ state: "visible", timeout: 3000 });
        assert(((await p.locator(".meetings-status-chip").getAttribute("data-tip")) ?? "").includes("Ready"), "the status of the header carries a tip with its words");
      });
      // Anything missing keeps the strip: it shows again every time Meetings opens, one Record button stands in the view, and the header status folds away.
      await open("", async p => {
        const record = '[data-module-view="meetings"] :is([data-meetings-record], .lib-record):visible';
        await p.locator(".meetings-prep").waitFor({ state: "visible", timeout: 5000 });
        assert(await p.locator(record).count() === 1, "Meetings has one Record button, not two");
        assert(await p.locator(".meetings-status-chip").isHidden(), "the status of the header folds away while the strip says what is missing");
        for (let visit = 0; visit < 2; visit++) {
          await p.locator('.sidebar [data-view="tools"]').click();
          await p.waitForTimeout(500);
          await p.locator('.sidebar [data-view="meetings"]').click();
          await p.locator(".meetings-prep").waitFor({ state: "visible", timeout: 5000 });
          assert(await p.locator(".meetings-prep-box").getAttribute("inert") === null, "the strip shows again when Meetings opens while anything is missing");
        }
      });
      // The microphone is named in the strip with its Allow, which explains first and then asks.
      await open("?first-use", async p => {
        // The first use opens the window of the summary jobs once; it can come after a slow boot, so wait for it, not a time.
        const jobs = p.locator("#meetings-jobs-window[data-open]");
        if (await jobs.waitFor({ state: "visible", timeout: 3000 }).then(() => true, () => false)) {
          await p.keyboard.press("Escape");
          await jobs.waitFor({ state: "detached", timeout: 3000 });
          // The light of a row belongs to its window and goes with it, so it never stays over what opens next.
          assert(await p.locator("body > .spotlight-around").count() === 0, "no light of a closed window stays over the page");
        }
        const mic = p.locator(".meetings-prep-mic");
        await mic.waitFor({ state: "visible", timeout: 5000 });
        assert((await mic.innerText()).includes("Microphone: not allowed yet"), "the strip names the missing permission in words");
        await mic.locator("button").click();
        await p.locator("#permission-window .action-footer button").waitFor({ state: "visible", timeout: 5000 });
        await p.locator("#permission-window .action-footer button").click();
        await p.waitForFunction(() => document.querySelector(".meetings-prep-mic")?.hasAttribute("inert"), null, { timeout: 6000 });
        assert(await p.locator(".meetings-prep-box").getAttribute("inert") === null, "the strip stays while the downloads and the summaries are still missing");
      });
      // A vault that exists and is locked shows its unlock screen: the header Record stands in, and the strip does not.
      await open("?meetings=locked", async p => {
        await p.waitForTimeout(800);
        assert(await p.locator('[data-module-view="meetings"] :is([data-meetings-record], .lib-record):visible').count() === 1, "a locked vault keeps one Record button");
        assert(await p.locator(".meetings-prep:visible").count() === 0, "the strip waits behind the unlock screen");
      });
      // The lock that an older version turned on goes off with the first unlock, and the bell leads to its switch.
      await open("?meetings=locked&lock-older&bell-empty", async p => {
        await p.locator(".lib-lock .lib-unlock:visible").first().click();
        await p.locator("[data-meeting-row]").first().waitFor({ state: "visible", timeout: 5000 });
        assert(await p.evaluate(() => !JSON.parse(localStorage.getItem("lazy-worker-preview-preferences")).meetings.requireTouchId), "the first unlock turns the old lock off");
        await p.locator("#bell-button").click();
        await p.getByText("Meetings now opens without asking").first().click();
        const row = p.locator("[data-lock-row]");
        await row.waitFor({ state: "visible", timeout: 5000 });
        assert(!(await row.locator("input").isChecked()), "the switch shows that it is off");
        await p.locator(".spotlight-around").waitFor({ state: "visible", timeout: 3000 });
        const room = await p.evaluate(() => {
          const light = document.querySelector(".spotlight-around").getBoundingClientRect();
          const lit = document.querySelector("[data-lock-row]").getBoundingClientRect();
          return Math.min(lit.left - light.left, light.right - lit.right);
        });
        assert(room >= 8, `the light leaves room beside the icon and the switch (got ${room})`);
        await p.waitForFunction(() => !document.querySelector(".spotlight-around, [data-spotlight]"), null, { timeout: 4000 });
      });
      // Behind the lock, the settings say so, the lock is not turned off without answering, and opening it brings every row back.
      await open("?meetings=locked", async p => {
        await p.locator(".meetings-gear").click();
        await p.locator("#meetings-settings-tab-voice").click();
        const glossary = p.locator(".meetings-glossary");
        await glossary.getByText("Meetings are locked. Open them first.").waitFor({ state: "visible", timeout: 5000 });
        assert(await p.locator(".meetings-glossary-chip").count() === 0, "no word shows while the vault is locked");
        assert(await p.locator(".meetings-my-voice").getByText("Meetings are locked").count() === 1, "the voice row does not say that no voice is kept");
        await p.locator("#meetings-settings-tab-privacy").click();
        const asks = p.getByRole("checkbox", { name: "Ask for Touch ID to open Meetings" }).or(p.getByRole("switch", { name: "Ask for Touch ID to open Meetings" })).filter({ visible: true });
        assert(await asks.isChecked(), "the sample device asks for Touch ID");
        await asks.click({ force: true });
        const explained = p.locator("#permission-window .action-footer button");
        await explained.waitFor({ state: "visible", timeout: 5000 });
        await p.keyboard.press("Escape");
        await p.waitForFunction(() => !document.querySelector("#permission-window[data-open]"), null, { timeout: 3000 });
        assert(await asks.isChecked(), "declining leaves the lock on");
        await asks.click({ force: true });
        await explained.waitFor({ state: "visible", timeout: 5000 });
        await explained.click();
        await p.waitForTimeout(600);
        assert(!(await asks.isChecked()), "opening the meetings turns the lock off");
        assert(await p.getByRole("button", { name: "Lock meetings" }).filter({ visible: true }).count() === 0, "with no lock there is no button to lock");
        await p.locator("#meetings-settings-tab-voice").click();
        await p.locator(".meetings-glossary-chip").first().waitFor({ state: "visible", timeout: 5000 });
      });
      // A lock that comes by itself takes the notes off the page and keeps what was not saved: the unlock saves it, or offers it again.
      const unlock = async p => {
        await p.locator(".lib-lock .lib-unlock:visible").first().click();
        await p.locator("[data-meeting-row]").first().waitFor({ state: "visible", timeout: 5000 });
      };
      const takeNotes = async (p, text) => {
        await unlock(p);
        await p.locator('[data-module-view="meetings"] :is([data-meetings-record], .lib-record):visible').first().click();
        await p.getByRole("button", { name: "Take notes without recording" }).click();
        // The page gives the keyboard to its title a moment after it opens, but never takes it from who already writes.
        await p.locator("textarea.meeting-notes-only:visible").focus();
        await p.waitForTimeout(400);
        await p.keyboard.type(text);
        assert(await p.locator("textarea.meeting-notes-only:visible").inputValue() === text, "what is typed as the notes open is kept");
      };
      const anywhere = (p, text) => p.evaluate(words => document.body.textContent.includes(words) || [...document.querySelectorAll("textarea")].some(area => area.value.includes(words)), text);
      const lockByItself = async (p, text) => {
        await p.evaluate(() => window.dispatchEvent(new Event("vault-locked")));
        await p.locator(".lib-lock .lib-unlock:visible").first().waitFor({ state: "visible", timeout: 8000 });
        assert(!(await anywhere(p, text)), "no unsaved note stays on a page while the vault is locked");
      };
      const recover = p => p.getByRole("button", { name: "Recover notes" }).filter({ visible: true });
      await open("?meetings=locked&multiple-sources&notes-failure=persistent", async p => {
        const text = "Order the blue tiles";
        await takeNotes(p, text);
        await p.getByText("Some meeting notes have not been saved.").filter({ visible: true }).first().waitFor({ state: "visible", timeout: 5000 });
        await lockByItself(p, text);
        await unlock(p);
        await recover(p).first().click();
        await p.waitForFunction(words => [...document.querySelectorAll("textarea")].some(area => area.offsetParent && area.value === words), text, { timeout: 5000 });
        // The person locks and gives them up: nothing waits.
        await p.getByRole("button", { name: "Back to your meetings" }).filter({ visible: true }).first().click();
        await p.locator(".meetings-gear").click();
        await p.locator("#meetings-settings-tab-privacy").click();
        await p.getByRole("button", { name: "Lock meetings" }).filter({ visible: true }).first().click();
        await p.getByRole("button", { name: "Discard changes and lock" }).filter({ visible: true }).first().click();
        await unlock(p);
        await p.waitForTimeout(600);
        assert(await recover(p).count() === 0 && !(await anywhere(p, text)), "notes that the person gave up do not come back");
      });
      await open("?meetings=locked&multiple-sources", async p => {
        const text = "Call the tile shop";
        await takeNotes(p, text);
        await lockByItself(p, text);
        await unlock(p);
        assert(await recover(p).count() === 0, "notes that could be saved after the unlock ask for nothing");
        // The only untitled meeting is the one we just created. Sample meetings later today can sort above it.
        await p.locator("[data-meeting-row]").getByText("Meeting", { exact: true }).click();
        await p.getByRole("tab", { name: "My notes", exact: true }).click();
        await p.waitForFunction(words => document.body.textContent.includes(words) || [...document.querySelectorAll("textarea")].some(area => area.value.includes(words)), text, { timeout: 5000 });
        assert(await p.locator("textarea.doc-notes:visible").inputValue({ timeout: 5000 }) === text, "the unlocked meeting shows the saved note");
      });
      // "Lock meetings" in Settings asks the vault, not what the hidden library showed last: it locks after an unlock from another row.
      await open("?meetings=locked", async p => {
        await p.locator(".meetings-gear").click();
        await p.locator("#meetings-settings-tab-voice").click();
        await p.locator(".meetings-glossary").getByRole("button").filter({ visible: true }).first().click();
        await p.locator("#permission-window .action-footer button").click();
        await p.locator(".meetings-glossary-chip").first().waitFor({ state: "visible", timeout: 5000 });
        await p.locator("#meetings-settings-tab-privacy").click();
        const lock = p.getByRole("button", { name: "Lock meetings" }).filter({ visible: true }).first();
        await lock.click();
        await p.waitForFunction(() => [...document.querySelectorAll("button")].some(button => button.offsetParent && button.disabled && button.textContent.includes("Lock meetings")), null, { timeout: 5000 });
        await p.locator("#meetings-settings-tab-voice").click();
        await p.locator(".meetings-glossary").getByText("Meetings are locked. Open them first.").waitFor({ state: "visible", timeout: 5000 });
      });
      // The document too: a lock that comes by itself keeps what was typed a moment before, and the unlock saves it in its own meeting.
      const writeInDocument = async (p, id, name, text) => {
        await p.locator(`[data-meeting-row="${id}"]`).first().click();
        const title = p.locator("textarea.doc-title:visible");
        await title.waitFor({ state: "visible", timeout: 5000 });
        await p.waitForTimeout(500);
        if (name) await title.fill(name);
        await p.getByRole("tab", { name: "Notes" }).filter({ visible: true }).first().click();
        const notes = p.getByPlaceholder("Write your own notes.").filter({ visible: true });
        await notes.waitFor({ state: "visible", timeout: 5000 });
        await notes.fill(text);
        return notes;
      };
      await open("?meetings=locked", async p => {
        const [name, text] = ["Tiles for the kitchen", "Ask for two more boxes"];
        await unlock(p);
        await writeInDocument(p, "0000000000000001", name, text);
        await lockByItself(p, text);
        assert(!(await anywhere(p, name)), "no unsaved title stays on a page while the vault is locked");
        await unlock(p);
        assert(await recover(p).count() === 0, "edits that could be saved after the unlock ask for nothing");
        await p.locator('[data-meeting-row="0000000000000001"]').first().click();
        await p.waitForFunction(words => words.every(word => [...document.querySelectorAll("textarea")].some(area => area.value === word)), [name, text], { timeout: 5000 });
        assert(await p.evaluate(words => [...document.querySelectorAll("textarea")].filter(area => area.value.includes(words)).length, text) === 1, "the notes are in one place");
      });
      // A vault that does not take them offers them, and the Lock button asks before it gives them up.
      await open("?meetings=locked&notes-failure=persistent", async p => {
        const text = "Ask for two more boxes";
        await unlock(p);
        await writeInDocument(p, "0000000000000001", "", text);
        await lockByItself(p, text);
        await unlock(p);
        await p.getByText("Some changes to a meeting have not been saved.").filter({ visible: true }).first().waitFor({ state: "visible", timeout: 5000 });
        await recover(p).first().click();
        await p.waitForFunction(words => [...document.querySelectorAll("textarea")].some(area => area.offsetParent && area.value === words), text, { timeout: 5000 });
        await p.getByRole("button", { name: "Back to your meetings" }).filter({ visible: true }).first().click();
        await p.locator(".meetings-gear").click();
        await p.locator("#meetings-settings-tab-privacy").click();
        await p.getByRole("button", { name: "Lock meetings" }).filter({ visible: true }).first().click();
        await p.getByText("Locking now will discard everything that is not saved.").filter({ visible: true }).first().waitFor({ state: "visible", timeout: 5000 });
        await checkNoHorizontalOverflow(p, "unsaved edits");
        await p.getByRole("button", { name: "Discard changes and lock" }).filter({ visible: true }).first().click();
        await unlock(p);
        await p.waitForTimeout(600);
        assert(await recover(p).count() === 0 && !(await anywhere(p, text)), "edits that the person gave up do not come back");
      });
      await open("", async p => {
        await p.locator('[data-meeting-row="0000000000000001"]').click();
        const you = p.locator('.summary-card[data-card="you"]').filter({ visible: true });
        await you.waitFor({ state: "visible", timeout: 5000 });
        const parts = () => p.evaluate(() => [...document.querySelectorAll(".summary-page")].find(page => page.offsetParent !== null)
          && [...[...document.querySelectorAll(".summary-page")].find(page => page.offsetParent !== null).children].filter(part => part.offsetParent !== null).map(part => part.className.split(" ").pop()));
        // This meeting is a planning: what was decided goes before the people.
        assert((await parts()).join() === "summary-lead,summary-you,summary-decided,summary-others,summary-topics", `the parts of the summary, in order: ${await parts()}`);
        assert(await p.locator(".summary-topics-trigger:visible").getAttribute("aria-expanded") === "false", "the detail by topic starts folded");
        assert(!/@\{/.test(await p.locator(".summary-page:visible").first().innerText()), "no token of a person shows");
        // A task is written in the card of the person, Enter leaves it on one line, and a new owner takes it to their card.
        const tasksOf = card => card.locator(".doc-task-text textarea").evaluateAll(fields => fields.map(field => field.value));
        await you.locator(".doc-add-task").click();
        await p.keyboard.type("Send the report");
        await p.keyboard.press("Enter");
        assert((await tasksOf(you)).at(-1) === "Send the report", "the new task is in the card of the person");
        await you.locator(".doc-task-owner").last().focus();
        await p.keyboard.press("Enter");
        await p.locator(".doc-owner-panel:visible .menu-item").filter({ hasText: "Pedro" }).first().click();
        await p.waitForFunction(() => [...document.querySelectorAll('.summary-card[data-card="person"]')].some(card => card.innerText.includes("Pedro") && [...card.querySelectorAll("textarea")].some(field => field.value === "Send the report")), null, { timeout: 3000 });
        assert(!(await tasksOf(you)).includes("Send the report"), "a task is in one card only");
        // The bar stays under the pointer when a shorter tab opens on a page that is scrolled, so the next click is never lost.
        const place = () => p.evaluate(() => {
          const page = [...document.querySelectorAll(".doc")].find(doc => doc.offsetParent !== null);
          const bar = page.querySelector(".doc-tab-bar").getBoundingClientRect();
          return { bar: Math.round(bar.top), below: Math.round(page.querySelector(".tab-panels").getBoundingClientRect().top - bar.bottom), left: page.scrollHeight - page.clientHeight };
        });
        const openTab = async (index, scroll) => {
          if (scroll !== undefined) await p.evaluate(top => { [...document.querySelectorAll(".doc")].find(doc => doc.offsetParent !== null).scrollTop = top; }, scroll);
          const before = await place();
          await p.locator(".doc-tabs button").nth(index).click();
          await p.waitForFunction(at => [...document.querySelectorAll(".doc-page .tab-panel")].filter(panel => panel.offsetParent !== null).map(panel => panel.id.split("-").pop()).join() === ["summary", "notes", "transcript"][at], index, { timeout: 3000 });
          return { before, after: await place() };
        };
        const near = await openTab(1, 40);
        assert(near.after.bar === near.before.bar, `the tabs stay in place on a shorter tab: ${JSON.stringify(near)}`);
        await openTab(2);
        const far = await openTab(1, 100000);
        assert(far.after.bar === far.before.bar && far.after.below >= -1, `from the end of a long tab, a shorter one shows from its start: ${JSON.stringify(far)}`);
        const top = await openTab(0, 0);
        assert((await openTab(1)).after.left < top.after.left, "a page that is not scrolled keeps no empty room");
        await openTab(0);
        // One copy button beside the tabs: it copies what the open tab shows, and nothing on the notes.
        const copies = p.locator(".doc-copy");
        assert(await copies.getAttribute("aria-label") === "Copy summary", "the copy button of the summary says what it copies");
        await copies.click();
        await p.waitForFunction(() => document.querySelector(".doc-copy")?.hasAttribute("data-copied"), null, { timeout: 3000 });
        await p.locator(".doc-tabs button").nth(1).click();
        await p.waitForFunction(() => !!document.querySelector(".doc-copy")?.closest("[inert]"), null, { timeout: 3000 });
        await p.locator(".doc-tabs button").nth(2).click();
        await p.waitForFunction(() => { const copy = document.querySelector(".doc-copy"); return copy?.getAttribute("aria-label") === "Copy transcript" && !copy.closest("[inert]"); }, null, { timeout: 4000 });
        await p.locator(".doc-tabs button").nth(0).click();
        const folded = p.locator(".doc-details-trigger");
        assert(await folded.getAttribute("aria-expanded") === "false", "the document details start folded");
        await folded.click();
        await p.waitForFunction(() => document.querySelector(".doc-details-trigger")?.getAttribute("aria-expanded") === "true", null, { timeout: 3000 });
        await p.locator(".doc-tabs button").nth(2).click();
        const answers = p.locator(".turn-answers >> visible=true");
        await answers.first().waitFor({ state: "visible", timeout: 5000 });
        assert(await p.locator(".turn-answers button").count() >= 2, "a suggested name offers confirm and reject in the transcript");
        await checkNoHorizontalOverflow(p, "meetings document");
        // A name that another voice has: ✓ answers at the button and never sends the person to the panel of the voice.
        const popover = p.locator(".voice-popover[data-open]");
        const head = name => p.locator(".turn-head", { hasText: name }).first();
        const rename = async (from, to) => {
          await head(from).click();
          await popover.locator(".voice-search input").fill(to);
          await popover.locator(".voice-option", { hasText: to }).last().click();
          await popover.waitFor({ state: "hidden", timeout: 4000 });
        };
        // Pedro is only a guess by the sound of v3, so the name is free: no question, and no wait for the other voice.
        await rename("Carlos Vega", "Pedro Ruiz");
        // Now a confirmed voice has it, so the ✓ of the guess asks to merge, and Cancel leaves both as they were.
        const guess = p.locator(".turn-head[data-answerable]", { hasText: "Pedro Ruiz" }).locator(".turn-yes");
        await guess.click();
        const card = p.locator(".confirm-card >> visible=true");
        await card.waitFor({ state: "visible", timeout: 4000 });
        assert(await popover.count() === 0, "the check of a name that another voice has never opens the panel");
        assert((await card.innerText()).includes("into Pedro Ruiz?"), `the card names the merge: ${await card.innerText()}`);
        await card.locator(".confirm-no").click();
        await card.waitFor({ state: "hidden", timeout: 4000 });
        await guess.click();
        await card.locator(".confirm-yes").click();
        await p.waitForFunction(() => ![...document.querySelectorAll(".turn-head[data-answerable]")].some(node => node.textContent.includes("Pedro Ruiz")), null, { timeout: 4000 });
        assert(await popover.count() === 0, "the merge finishes without the panel");
        // A title that the AI gave is the title: its mark goes with ✓, and also when the person leaves the meeting.
        const mark = p.locator(".doc-title-mark");
        const suggested = async leave => {
          await p.locator(".doc-back").click();
          await p.locator('[data-meeting-row="0000000000000002"]').click();
          await p.waitForFunction(() => document.querySelector(".doc-title")?.value === "Revisión de precios del plan básico", null, { timeout: 5000 });
          if (leave) await mark.waitFor({ state: "visible", timeout: 4000 });
          else assert(await mark.isHidden(), "a suggested title stands once the person closes the meeting");
        };
        await suggested(true);
        await suggested(false);
      });
      // Going straight to another meeting keeps the suggested title too, and ✓ keeps what the person typed over it.
      const priced = "Revisión de precios del plan básico";
      const atTitle = (p, value) => p.waitForFunction(value => document.querySelector(".doc-title")?.value === value, value, { timeout: 5000 });
      await open("?meetings=ready", async p => {
        await p.setViewportSize({ width: 1440, height: 900 }); // The folders show beside the document.
        const mark = p.locator(".doc-title-mark");
        const row = p.locator('[data-meeting-row="0000000000000002"]');
        await row.click();
        await atTitle(p, priced);
        await mark.waitFor({ state: "visible", timeout: 4000 });
        await p.getByRole("button", { name: "Show the side column", exact: true }).click();
        const other = p.locator('.lib-leaf:not([data-leaf="0000000000000002"]) >> visible=true').first();
        await other.click();
        await p.waitForFunction(value => !["", value].includes(document.querySelector(".doc-title")?.value ?? ""), priced, { timeout: 5000 });
        await p.locator(".doc-back").click();
        await row.click();
        await atTitle(p, priced);
        assert(await mark.isHidden(), "a suggested title stands once the person goes on to another meeting");
      });
      await open("?meetings=ready", async p => {
        const row = p.locator('[data-meeting-row="0000000000000002"]');
        await row.click();
        await atTitle(p, priced);
        await p.locator(".doc-title").fill("Precios de enero");
        await p.locator(".doc-title-mark button").first().click();
        await p.locator(".doc-back").click();
        await row.filter({ hasText: "Precios de enero" }).waitFor({ state: "visible", timeout: 5000 });
      });
      // Reported case: zero controlled devices, only a Hub sharing Shared internet (direct + bridged).
      // Verifies header connection pill, modal, bidirectional sync with Settings, persistence, drop/recovery without direct fallback, and narrow layout.
      await open("?hub-only&hub-bridge", async p => {
        const pill = p.locator(".meetings-exit-indicator");
        await pill.waitFor({ state: "visible", timeout: 5000 });
        assert(await pill.getAttribute("data-state") === "direct", "initial header indicator is direct");
        assert((await pill.innerText()).includes("This device"), "initial header indicator names This device");

        // Open modal directly from header indicator.
        await pill.click();
        const modal = p.locator("#meetings-exit-window[data-open]");
        await modal.waitFor({ state: "visible", timeout: 5000 });
        assert(await p.locator("#meetings-exit-none").isHidden(), "empty paired-device notice hides when a Hub shares Shared internet");
        const hubCards = p.locator('#meetings-exit-list [data-exit-kind="hub"]');
        assert(await hubCards.count() === 2, "modal lists both direct Hub and bridged Hub pass-through without controlled devices");
        assert(await hubCards.first().locator("button.route-power").count() === 0, "receiver gets no power button over the Hub");

        // Pick direct Hub -> header turns green, Settings matches, persists across reload.
        await hubCards.first().click();
        await p.waitForFunction(() => document.querySelector(".meetings-exit-indicator")?.getAttribute("data-state") === "ready", null, { timeout: 3000 });
        assert((await pill.innerText()).includes("Via "), "header indicator shows Via <Hub> when verified ready");
        await p.locator("#meetings-exit-close").click();
        await modal.waitFor({ state: "hidden", timeout: 3000 });

        // Check Settings › AI › Way out matches and change to bridged Hub from there.
        await p.locator(".meetings-gear").click();
        await p.locator("#meetings-settings-tab-summaries").click();
        const settingsExit = p.locator(".meetings-exit-button");
        await settingsExit.waitFor({ state: "visible", timeout: 3000 });
        assert((await settingsExit.innerText()).includes("Connection:"), "Settings exit button shows selected Hub");
        await settingsExit.click();
        await modal.waitFor({ state: "visible", timeout: 3000 });
        await p.locator('#meetings-exit-list [data-exit-kind="hub"]').nth(1).click();
        await p.locator("#meetings-exit-close").click();
        assert((await settingsExit.innerText()).includes("Office iMac via"), "Settings exit button reflects bridged Hub route");

        // Return to library: header indicator updated immediately and tooltip names intermediary + Change connection.
        await p.keyboard.press("Escape");
        await pill.waitFor({ state: "visible", timeout: 3000 });
        assert(await pill.getAttribute("data-state") === "ready", "bridged Hub indicator is ready");
        assert((await pill.innerText()).includes("Via Office iMac"), "bridged Hub indicator shows destination name");
        const tipText = (await p.locator(".meetings-exit-tip").getAttribute("data-tip")) ?? "";
        assert(tipText.includes("Office iMac via") && tipText.includes("Change connection"), `tooltip includes intermediary and action: ${tipText}`);

        // Persists across reload.
        await p.reload({ waitUntil: "domcontentloaded" });
        await p.locator('.sidebar [data-view="meetings"]').click();
        await pill.waitFor({ state: "visible", timeout: 5000 });
        await p.waitForFunction(() => document.querySelector(".meetings-exit-indicator")?.getAttribute("data-state") === "ready", null, { timeout: 5000 });
        assert((await pill.innerText()).includes("Via Office iMac"), "Hub exit persists across reload");

        // Live drop / revoke: switches to red offline state, never auto-switches to direct, recovers when share returns.
        await p.evaluate(() => {
          window.__lwPreviewHubShares = [];
          window.dispatchEvent(new Event("hub-shares-changed"));
        });
        await p.waitForFunction(() => document.querySelector(".meetings-exit-indicator")?.getAttribute("data-state") === "offline", null, { timeout: 3000 });
        assert((await pill.innerText()).includes("Offline"), "lost Hub shows Offline in red");
        await p.locator(".meetings-prep-exit").waitFor({ state: "visible", timeout: 3000 });
        await p.evaluate(() => {
          delete window.__lwPreviewHubShares;
          window.dispatchEvent(new Event("hub-shares-changed"));
        });
        await p.waitForFunction(() => document.querySelector(".meetings-exit-indicator")?.getAttribute("data-state") === "ready", null, { timeout: 3000 });

        // Narrow and wide widths: indicator truncates cleanly and never overlaps or hides Record.
        for (const width of [1040, 1440]) {
          await p.setViewportSize({ width, height: 640 });
          await p.waitForTimeout(150);
          const layout = await p.evaluate(() => {
            const indicator = document.querySelector(".meetings-exit-indicator")?.getBoundingClientRect();
            const record = document.querySelector(".lib-record")?.getBoundingClientRect();
            return { indicator, record };
          });
          assert(layout.indicator && layout.record && layout.indicator.width > 60 && layout.record.width > 50, `indicator and Record visible at ${width}px`);
          assert(layout.indicator.right <= layout.record.left + 1, `indicator stays to the left of Record without overlap at ${width}px`);
          await checkNoHorizontalOverflow(p, `meetings hub exit ${width}px`);
        }

        // Switch back to This device from header indicator -> neutral direct state.
        await pill.click();
        await modal.waitFor({ state: "visible", timeout: 3000 });
        await p.locator("#meetings-exit-list .choice-card").first().click();
        await p.locator("#meetings-exit-close").click();
        await p.waitForFunction(() => document.querySelector(".meetings-exit-indicator")?.getAttribute("data-state") === "direct", null, { timeout: 3000 });
      });
    }
    console.log("  ok  Meetings: preparation strip, compact header with Details, tasks on top, inline voice answer");

    // 5. Floating meeting window renders sample lines cleanly.
    const floatCtx = await browser.newContext({ viewport: { width: 700, height: 460 } });
    const floatPage = await floatCtx.newPage();
    attachErrorGuards(floatPage);
    await floatPage.goto(`${base}/floating.html?preview&lang=es&names`);
    await floatPage.waitForFunction(() => (document.body.textContent ?? "").trim().length > 20, { timeout: 15000 });
    // What becomes of a shared screen after the panel opened reaches its line too: the sample keeps a capture at 14 s.
    await floatPage.evaluate(() => { const now = Date.now; Date.now = () => now() + 14_000; });
    await floatPage.locator(".float-screen[data-open='true']", { hasText: "1 captura guardada" }).waitFor({ timeout: 5000 });
    // A suggested name that another voice has is answered in this window too: a card at ✓, and the app does not open.
    for (const [lang, size, viewport] of [["es", "compact", { width: 340, height: 400 }], ["en", "expanded", { width: 660, height: 420 }]]) {
      await floatPage.setViewportSize(viewport);
      await floatPage.goto(`${base}/floating.html?preview&lang=${lang}&size=${size}&chips=same`);
      await floatPage.evaluate(() => { const now = Date.now; Date.now = () => now() + 14_000; });
      const yes = floatPage.locator(".turn-head[data-answerable] .turn-yes").first();
      await yes.waitFor({ state: "visible", timeout: 8000 });
      await yes.click();
      const card = floatPage.locator(".confirm-card >> visible=true");
      await card.waitFor({ state: "visible", timeout: 4000 });
      const box = await card.boundingBox();
      const view = floatPage.viewportSize();
      assert(box.x >= 0 && box.y >= 0 && box.x + box.width <= view.width && box.y + box.height <= view.height, `the merge card stays inside the floating window (${size})`);
      if (process.env.SHOTS) await floatPage.screenshot({ path: `${process.env.SHOTS}/float-join-${lang}.png` });
      await card.locator(".confirm-yes").click();
      await floatPage.waitForFunction(() => !document.querySelector(".turn-head[data-answerable]"), null, { timeout: 4000 });
    }
    // Audio that was lost and is over says nothing here: the person can do nothing about it. A transcription that stopped does.
    for (const [state, open] of [["partial", "false"], ["interrupted", "true"]]) {
      await floatPage.goto(`${base}/floating.html?preview&lang=en&size=compact&${state}`);
      await floatPage.waitForTimeout(1500);
      assert(await floatPage.locator(".float-warning").getAttribute("data-open") === open, `the notice of a recording that is ${state}`);
    }
    // The text switch marks what shows: the words as heard until a line has its corrected text, and then the corrected one.
    const pressed = value => floatPage.waitForFunction(value => document.querySelector(".format-switch [aria-pressed='true']")?.dataset.format === value, value, { timeout: 6000 });
    await floatPage.goto(`${base}/floating.html?preview&lang=es&size=compact`);
    await pressed("raw");
    // Off, "Aa" is a button that does nothing, so Playwright would wait for it to turn on.
    await floatPage.locator(".format-switch [data-format='neat']").click({ force: true });
    await pressed("raw");
    await floatPage.evaluate(() => { const now = Date.now; Date.now = () => now() + 21_000; });
    await pressed("neat");
    // The tip of the mark button never widens the text, which would slide the button from under the press.
    await floatPage.locator('.turn-line[data-segment]:not([data-layer="partial"])').first().hover();
    await floatPage.locator(".turn-mark-button").hover();
    assert(await floatPage.locator(".float-scroll").first().evaluate(area => area.scrollWidth <= area.clientWidth), "the tip of the mark button never scrolls the text sideways");
    // The standard size shows the summary in place of the text, with its own age and button, and the text comes back.
    const showing = (inside, outside) => floatPage.waitForFunction(([inside, outside]) => {
      const box = selector => document.querySelector(selector).getBoundingClientRect();
      return box(inside).width > 250 && box(outside).width < 40;
    }, [inside, outside], { timeout: 4000 });
    const [textColumn, summaryColumn] = [".float-body > :first-child", ".float-summary-column"];
    await showing(textColumn, summaryColumn);
    await floatPage.locator('.float-pane-segments [data-pane="summary"]').click();
    await showing(summaryColumn, textColumn);
    assert(await floatPage.locator(".float-summary .summary-section").count() > 0, "the summary shows in the standard size");
    assert(await floatPage.locator(".float-bar").evaluate(bar => bar.scrollWidth <= bar.clientWidth), "the bar holds its three panes");
    await floatPage.locator('.float-pane-segments [data-pane="text"]').click();
    await showing(textColumn, summaryColumn);
    // The title that the first summary gave is the title, and ✓ takes its mark away. With no AI, the name of the call waits.
    const mark = floatPage.locator(".float-title-mark");
    await mark.waitFor({ state: "visible", timeout: 6000 });
    assert((await floatPage.locator(".float-title strong").textContent()).startsWith("Plan de lanzamiento"), "the suggested title is the title of the floating window");
    await mark.locator("button").first().click();
    await mark.waitFor({ state: "hidden", timeout: 4000 });
    await floatPage.locator(".format-switch [data-format='raw']").click();
    await pressed("raw");
    // The tip of a button goes with the press, and the focus that the button keeps does not bring it back: only the pointer does.
    const pause = floatPage.locator(".float-pause");
    const tipShown = shown => floatPage.waitForFunction(([shown]) => {
      const style = getComputedStyle(document.querySelector(".float-pause"), "::after");
      return shown ? style.opacity === "1" : style.visibility === "hidden";
    }, [shown], { timeout: 3000 });
    await pause.hover();
    await tipShown(true);
    await pause.click();
    await tipShown(false);
    await pause.focus();
    await floatPage.mouse.move(300, 400);
    await floatPage.waitForTimeout(700);
    await tipShown(false);
    await pause.hover();
    await tipShown(true);
    await floatPage.setViewportSize({ width: 700, height: 460 });
    // Each window reads its system, or it says the words of a Mac on the others.
    for (const page of ["floating", "floating-menu", "floating-card", "launcher"]) {
      await floatPage.goto(`${base}/${page}.html?preview&lang=es&system=linux`);
      await floatPage.waitForFunction(() => document.documentElement.dataset.system === "linux", { timeout: 5000 });
    }
    await floatCtx.close();
    console.log("  ok  floating window preview renders cleanly and hears of new captures");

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
    // Warp runs commands, and its device has Terminal off: the search stays and says what to turn on. Opening it there says so too.
    await launchPage.locator(".ln-input").fill("Warp");
    await launchPage.waitForTimeout(100);
    await launchPage.keyboard.press("Enter");
    const said = launchPage.locator('.ln-feedback[data-tone="error"]');
    await said.waitFor({ state: "visible", timeout: 5000 });
    const why = await said.innerText();
    assert(/Warp.*MacBook Trabajo.*Terminal/s.test(why) && !/[{}]/.test(why), `the search says why a terminal app does not open here (${why})`);
    await launchPage.locator(".ln-row").first().locator(".ln-act").nth(1).click();
    await launchPage.locator('.ln-feedback[data-tone="ok"]', { hasText: "Warp" }).waitFor({ state: "visible", timeout: 5000 });
    await launchPage.locator(".ln-input").fill("open");
    await launchPage.waitForTimeout(100);
    const openRows = await launchPage.locator(".ln-row").count();
    assert(openRows >= 4, `expected openable apps when typing 'open', got ${openRows}`);
    await launchCtx.close();
    console.log("  ok  quick launcher preview filters, promotes verbs, and cycles inline actions");

    // 7. Awake: both tools on one page, one-press times, apps by name, and 30 min / 1 h from Home and Quick launcher.
    const awakeCtx = await browser.newContext({ viewport: { width: 1040, height: 640 }, locale: "en-US" });
    const awakePage = await awakeCtx.newPage();
    attachErrorGuards(awakePage);
    await awakePage.goto(`${base}/`);
    await waitForBoot(awakePage);
    await awakePage.locator('.sidebar [data-section="awake"]').click();
    await awakePage.locator('[data-tool-card="caffeinate"]').waitFor({ state: "visible", timeout: 5000 });
    assert(await awakePage.locator("[id^='awake-tab-']").count() === 0, "Awake still has tabs");
    const lines = await awakePage.locator(".awake-line").allTextContents();
    assert(lines.length === 2 && lines.every(text => text.trim().length > 10), `each Awake card needs a visible line, got ${JSON.stringify(lines)}`);
    // When to stay awake and the screen are two choices: one never moves the other, and both come back after a reload.
    const energy = () => awakePage.evaluate(() => ({
      power: document.querySelector('input[name="caffeinate-power"]:checked').value,
      screen: document.querySelector('#caffeinate-form [data-caffeinate-option="d"]').checked,
      command: document.querySelector("#caffeinate-preview").textContent,
    }));
    const expectEnergy = async (power, screen, command) => {
      const now = await energy();
      assert(now.power === power && now.screen === screen && now.command === `/usr/bin/caffeinate ${command}`, `Keep awake should be ${power}, screen ${screen}, ${command}; got ${JSON.stringify(now)}`);
    };
    await expectEnergy("charger", false, "-s");
    await awakePage.locator('#caffeinate-form [data-caffeinate-option="d"]').click({ force: true });
    await expectEnergy("charger", true, "-d -s");
    await awakePage.locator('input[name="caffeinate-power"][value="always"]').click({ force: true });
    await expectEnergy("always", true, "-i -d");
    await awakePage.waitForFunction(() => JSON.parse(localStorage.getItem("lazy-worker-preview-preferences") ?? "{}").caffeinate?.flags.i, null, { timeout: 5000 });
    await awakePage.reload();
    await waitForBoot(awakePage);
    await awakePage.locator('.sidebar [data-section="awake"]').click();
    await awakePage.locator('[data-tool-card="caffeinate"]').waitFor({ state: "visible", timeout: 5000 });
    await expectEnergy("always", true, "-i -d");
    await awakePage.locator('[data-tool-card="activity"] [data-tool-power="activity"]').scrollIntoViewIfNeeded();
    assert(await awakePage.locator('[data-tool-card="activity"] [data-tool-power="activity"]').isVisible(), "Appear active card is not on the page");
    // A schedule with a lunch break: two ranges, the break between them, and both back after a reload.
    await awakePage.locator("#activity-run-mode-schedule").click({ force: true });
    await awakePage.locator("#schedule-ranges input").nth(1).fill("13:00");
    await awakePage.locator("#schedule-range-add").click();
    await awakePage.waitForFunction(() => JSON.parse(localStorage.getItem("lazy-worker-preview-preferences") ?? "{}").schedule?.more?.length === 1, null, { timeout: 5000 });
    await awakePage.reload();
    await waitForBoot(awakePage);
    await awakePage.locator('.sidebar [data-section="awake"]').click();
    await awakePage.locator("#schedule-range-add").waitFor({ state: "visible", timeout: 5000 });
    const ranges = await awakePage.locator("#schedule-ranges input").evaluateAll(fields => fields.map(field => field.value).join(" "));
    assert(ranges === "09:00 13:00 14:00 18:00", `the schedule should keep its two ranges, got ${ranges}`);
    assert(await awakePage.locator(".schedule-range .collapse[data-open]").count() === 1, "one break shows between two ranges");
    await checkNoHorizontalOverflow(awakePage, "awake with a schedule of two ranges");
    await awakePage.locator("#caffeinate-run-mode-timer").click({ force: true });
    await awakePage.locator("#caffeinate-run-preset-3600").click({ force: true });
    await awakePage.waitForTimeout(200);
    const preset = await awakePage.evaluate(() => ({
      amount: document.querySelector("#caffeinate-run-duration").value, unit: document.querySelector("#caffeinate-run-unit").value,
      custom: document.querySelector(".run-for-custom-row").closest(".collapse").hasAttribute("data-open"),
    }));
    assert(preset.amount === "1" && preset.unit === "hours" && !preset.custom, `1 h preset should fill 1 hour and keep Other closed, got ${JSON.stringify(preset)}`);
    await awakePage.locator("#caffeinate-run-preset-other").click({ force: true });
    await awakePage.locator("#caffeinate-run-duration").waitFor({ state: "visible", timeout: 5000 });
    assert(await awakePage.locator("#caffeinate-run-unit option").count() === 3, "the custom time needs minutes, hours and seconds");
    await awakePage.locator("#caffeinate-run-mode-process").click({ force: true });
    await awakePage.locator("#caffeinate-run-process").click();
    await awakePage.locator("#caffeinate-run-processes li[data-kind='app']").first().waitFor({ state: "visible", timeout: 5000 });
    assert(await awakePage.locator("#caffeinate-run-pid").evaluate(node => !node.closest(".collapse").hasAttribute("data-open") && node.closest(".collapse").inert),
      "the manual PID must wait in a closed Advanced");
    await checkNoHorizontalOverflow(awakePage, "awake with apps");
    await awakePage.keyboard.press("Escape");
    await awakePage.locator('.sidebar [data-view="tools"]').click();
    const thirty = awakePage.locator('[data-home-tool="caffeinate"] [data-awake-for="1800"]');
    await thirty.waitFor({ state: "visible", timeout: 5000 });
    await awakePage.waitForFunction(() => !document.querySelector('[data-awake-for="1800"]').disabled, null, { timeout: 5000 });
    await thirty.click();
    await awakePage.waitForSelector('[data-home-tool="caffeinate"] .power[aria-checked="true"]', { timeout: 8000 });
    assert(!(await thirty.isVisible()), "30 min should leave the row while Keep awake is on");
    await awakeCtx.close();
    const quickCtx = await browser.newContext({ viewport: { width: 760, height: 560 } });
    const quickPage = await quickCtx.newPage();
    attachErrorGuards(quickPage);
    await quickPage.goto(`${base}/launcher.html?preview`);
    await quickPage.locator(".ln-input").fill("keep awake");
    await quickPage.waitForTimeout(150);
    // The sample has Keep awake on: turn it off, and the timed starts appear beside Turn on.
    await quickPage.locator(".ln-row").first().locator(".ln-act", { hasText: "Turn off" }).click();
    await quickPage.locator(".ln-row").first().locator(".ln-act", { hasText: "Turn on" }).waitFor({ state: "visible", timeout: 5000 });
    const awakeActions = await quickPage.locator(".ln-row").first().locator(".ln-act").allTextContents();
    assert(awakeActions.some(text => text.includes("30 min")) && awakeActions.some(text => text.includes("1 h")),
      `Keep awake in Quick launcher should offer 30 min and 1 h while off, got ${JSON.stringify(awakeActions)}`);
    await quickCtx.close();
    console.log("  ok  Awake: one page, one-press times, apps by name, 30 min / 1 h in Home and Quick launcher");

    // 8. Home: "At open" is a bolt button on every row (no manage mode), the power is the only switch, and a first step can be skipped on its own.
    {
      const ctx = await browser.newContext({ viewport: { width: 1040, height: 640 }, locale: "en-US" });
      const p = await ctx.newPage();
      attachErrorGuards(p);
      await p.addInitScript(() => localStorage.removeItem("lazy-worker-first-steps-skipped"));
      await p.goto(`${base}/?accessibility=required`);
      await waitForBoot(p);
      await p.locator(".home-column-label").waitFor({ state: "visible", timeout: 5000 });
      const dot = p.locator("#settings-permission-dot");
      await dot.waitFor({ state: "visible", timeout: 5000 });
      for (const state of ["expanded", "collapsed", "expanded"]) {
        if (await p.locator(".workspace").getAttribute("data-sidebar") !== state) await p.locator("#sidebar-toggle").click();
        await p.waitForTimeout(320);
        const pinned = await dot.evaluate(node => {
          const mark = node.getBoundingClientRect();
          const gear = document.querySelector("#settings-button svg").getBoundingClientRect();
          return Math.abs(mark.x + mark.width / 2 - gear.right) < 1 && Math.abs(mark.y + mark.height / 2 - gear.top - 1) < 1;
        });
        assert(pinned, "Settings permission indicator moved away from its icon in " + state);
      }
      assert(await p.locator(".home").getAttribute("data-manage") === null, "Home starts without its manage mode");
      for (const id of ["caffeinate", "activity", "proxy"]) {
        const bolt = p.locator(`[data-home-tool="${id}"] button.bolt-toggle`);
        assert(await bolt.isVisible(), `the At open bolt of ${id} shows without a manage mode`);
        assert(await bolt.getAttribute("aria-pressed") !== null, `the At open bolt of ${id} is a toggle button (aria-pressed)`);
        assert(await p.locator(`[data-home-tool="${id}"] .catalog-switch`).count() === 0, `${id} has no second switch beside its power`);
      }
      // The bolt marks and unmarks at once, and its state is what the tool list groups by.
      {
        const bolt = p.locator('[data-home-tool="caffeinate"] button.bolt-toggle');
        const before = await bolt.getAttribute("aria-pressed");
        await bolt.click();
        await p.waitForFunction(was => document.querySelector('[data-home-tool="caffeinate"] button.bolt-toggle')?.getAttribute("aria-pressed") !== was, before, { timeout: 3000 });
        await bolt.click();
        await p.waitForFunction(was => document.querySelector('[data-home-tool="caffeinate"] button.bolt-toggle')?.getAttribute("aria-pressed") === was, before, { timeout: 3000 });
      }
      assert(await p.locator('[data-home-tool="meetings"] [data-tool-include]').count() === 0, "Detect meetings has no At open bolt");
      assert(await p.locator('[data-home-tool="activity"] [data-permission-missing="activity"]').isVisible(), "a tool that waits for a permission says so on its row");
      await checkNoHorizontalOverflow(p, "home with At open");
      // The two-column Home can leave less room for the tool name than the minimum window.
      await p.setViewportSize({ width: 1280, height: 1050 });
      const activity = p.locator('[data-home-tool="activity"]');
      assert(await activity.locator("strong").evaluate(el => el.scrollWidth <= el.clientWidth), "Appear active must display its full name");
      assert(await activity.locator(".permission-missing-label").innerText() === "Accessibility", "the prompt names the required permission");
      await p.setViewportSize({ width: 1040, height: 640 });
      const steps = await p.locator(".home-start-step").count();
      assert(steps >= 3, `Home leads with first steps (got ${steps})`);
      await p.locator(".home-start-step").first().hover();
      assert(await p.locator(".home-start-skip").first().evaluate(skip =>
        skip.previousElementSibling.getBoundingClientRect().right <= skip.getBoundingClientRect().left),
      "Skip has its own space beside the step");
      await p.locator(".home-start-skip").first().click();
      assert(await p.locator(".home-start-step").count() === steps - 1, "skipping a step removes only that step");
      const warning = activity.locator("[data-permission-details]");
      await warning.hover();
      await p.waitForFunction(() => {
        const tip = document.querySelector('[data-tip-text="homeAccessibilityTip"]');
        return tip?.dataset.tip?.includes("Accessibility") && getComputedStyle(tip, "::after").opacity === "1";
      }, null, { timeout: 4000 });
      await warning.click();
      await p.locator('[data-permission-row="accessibility"][data-spotlight]').waitFor({ state: "visible", timeout: 5000 });
      await ctx.close();
    }
    console.log("  ok  Home: At open bolts without a manage mode, permission on its row, a step can be skipped");

    // 9. One search that executes, on both surfaces: same rows, no "This device" chip, no "Open in" pill, Enter runs.
    for (const [locale, language] of [["en-US", "en"], ["es-ES", "es"]]) {
      const ctx = await browser.newContext({ viewport: { width: 1040, height: 640 }, locale });
      const p = await ctx.newPage();
      attachErrorGuards(p);
      await p.goto(`${base}/`);
      await waitForBoot(p);
      const boards = p.locator('#home-tools [data-home-tool="whiteboard"]');
      assert(await boards.locator("strong").textContent() === (language === "es" ? "Pizarras" : "Boards"), "Home offers the local board library");
      assert(await boards.locator(".power, [data-tool-include]").count() === 0, "Boards has no power switch or startup setting");
      await boards.locator(".home-tool-link").click();
      await p.locator('[data-module-view="whiteboard"]').waitFor({ state: "visible", timeout: 5000 });
      await p.locator('.sidebar [data-view="tools"]').click();
      await p.keyboard.press("Meta+k");
      await p.locator("#jump-window").waitFor({ state: "visible", timeout: 5000 });
      await p.locator("#jump-results .ln-row").first().waitFor({ state: "visible", timeout: 5000 });
      assert(await p.locator("#jump-input").getAttribute("placeholder") === (language === "es" ? "Buscar o ejecutar…" : "Search or run…"), "the search says it also runs");
      assert(await p.locator("#jump-window .ln-hint").count() === 5, "the keys sit under the rows");
      assert(await p.locator("#jump-results .ln-origin").evaluateAll(nodes => nodes.every(node => node.dataset.kind === "remote")), "only a row about another device names a device");
      const pillTexts = await p.locator("#jump-results .ln-act").allTextContents();
      assert(!pillTexts.some(text => /Lazy Worker/.test(text)), `no row repeats "Open in Lazy Worker" as a pill, got ${JSON.stringify(pillTexts)}`);
      assert(await p.locator("#jump-results .ln-row[aria-selected='true'] .ln-open").isVisible(), "the selected row has its open icon");
      await p.locator("#jump-input").fill("pizarra");
      await p.locator('#jump-results .ln-act[data-active="true"]', { hasText: language === "es" ? "Biblioteca" : "Library" }).waitFor();
      // Search adds meeting results asynchronously, after the user can already press Tab.
      await p.keyboard.press("Tab");
      await p.waitForTimeout(400);
      assert(await p.locator("#jump-input").evaluate(input => input === document.activeElement), "Home transition preserves search focus");
      const activeAction = p.locator('#jump-results .ln-act[data-active="true"]');
      assert(await activeAction.textContent() === (language === "es" ? "Abrir pizarra" : "Open board"), "late results must preserve Tab");
      await p.keyboard.press("Shift+Tab");
      assert(await activeAction.textContent() === (language === "es" ? "Biblioteca" : "Library"), "Shift+Tab returns to the library");
      await p.keyboard.press("Enter");
      await p.locator('[data-module-view="whiteboard"]').waitFor({ state: "visible", timeout: 5000 });
      await p.keyboard.press("Meta+k");
      await p.locator("#jump-input").waitFor({ state: "visible" });
      // Enter runs the main action of the first row: Keep awake, on in the sample, turns off.
      await p.locator("#jump-input").fill(language === "es" ? "mantener despierto" : "keep awake");
      await p.waitForTimeout(150);
      const first = p.locator("#jump-results .ln-row").first();
      await first.locator(".ln-act", { hasText: language === "es" ? "Apagar" : "Turn off" }).waitFor({ state: "visible", timeout: 5000 });
      await p.keyboard.press("Enter");
      await first.locator(".ln-act", { hasText: language === "es" ? "Encender" : "Turn on" }).waitFor({ state: "visible", timeout: 5000 });
      assert(await p.locator("#jump-window").evaluate(node => node.hasAttribute("data-open")), "running a tool keeps the search open");
      const title = first.locator(".ln-title");
      assert(await title.evaluate(node => node.scrollWidth <= node.clientWidth), `${language}: the name of Keep awake is cut by its pills`);
      // A place of the panel is a row too, and choosing it goes there.
      await p.locator("#jump-input").fill(language === "es" ? "idioma" : "language");
      await p.waitForTimeout(150);
      const place = p.locator("#jump-results .ln-row", { hasText: language === "es" ? /Ajustes/ : /Settings/ }).first();
      await place.waitFor({ state: "visible", timeout: 5000 });
      await place.click();
      await p.locator("#jump-window").waitFor({ state: "hidden", timeout: 5000 });
      await p.locator('[data-module-view="settings"]').waitFor({ state: "visible", timeout: 5000 });
      await checkNoHorizontalOverflow(p, `search ${language}`);
      await ctx.close();

      const launch = await browser.newContext({ viewport: { width: 760, height: 560 }, locale });
      const lp = await launch.newPage();
      attachErrorGuards(lp);
      await lp.goto(`${base}/launcher.html?preview`);
      await lp.locator(".ln-row").first().waitFor({ state: "visible", timeout: 10000 });
      assert(await lp.locator(".ln-origin").evaluateAll(nodes => nodes.every(node => node.dataset.kind === "remote")), "the launcher names only other devices");
      assert(!(await lp.locator(".ln-act").allTextContents()).some(text => /Lazy Worker/.test(text)), "the launcher has no Open in Lazy Worker pill");
      for (const query of ["screen", "scren", "pantala", "anotar pantalla", "annotate screen"]) {
        await lp.locator(".ln-input").fill(query);
        const screen = lp.locator('.ln-row[aria-selected="true"]');
        assert(await screen.locator(".ln-title").textContent() === (language === "es" ? "Anotar pantalla" : "Annotate screen"), query);
        assert(await screen.locator(".ln-act").count() === 1, "screen annotation should have its own row");
        assert(await screen.locator('.ln-act[data-active="true"]').textContent() === (language === "es" ? "Dibujar" : "Draw"), query);
      }
      for (const query of ["pizarra", "pizzarra", "board"]) {
        await lp.locator(".ln-input").fill(query);
        const board = lp.locator('.ln-row[aria-selected="true"]');
        assert(await board.locator(".ln-title").textContent() === (language === "es" ? "Pizarras" : "Boards"), query);
        assert(await board.locator('.ln-act[data-active="true"]').textContent() === (language === "es" ? "Biblioteca" : "Library"), query);
        if (query === "pizarra") {
          const actions = board.locator(".ln-act");
          assert(await actions.locator("svg").count() === await actions.count(), "each Board action needs an icon");
          for (const [key, expanded] of [["Tab", 1], ["Shift+Tab", 0]]) {
            await lp.keyboard.press(key);
            await lp.waitForFunction(index => {
              const buttons = document.querySelectorAll('.ln-row[aria-selected="true"] .ln-act');
              return buttons.length === 3 && [...buttons].every((button, i) => {
                const label = button.querySelector(".ln-act-label");
                return i === index ? label.offsetWidth > 0 && getComputedStyle(label).opacity === "1" : label.offsetWidth === 0;
              });
            }, expanded, { timeout: 3000 });
          }
        }
        const labels = await board.locator(".ln-act").allTextContents();
        const expected = language === "es"
          ? ["Biblioteca", "Abrir pizarra", "Nueva pizarra"]
          : ["Library", "Open board", "New board"];
        assert(expected.every(label => labels.includes(label)), `${language}: missing Board actions for ${query}`);
      }
      // A misspelled word is taken for the nearest one, and a line over the rows says which.
      for (const [typed, taken, title] of language === "es"
        ? [["laips", "lápiz", "Anotar pantalla"], ["apagr", "apaga", "Mantener despierto"]]
        : [["pencli", "pencil", "Annotate screen"], ["keep awkae", "keep awake", "Keep awake"]]) {
        await lp.locator(".ln-input").fill(typed);
        await lp.locator(".ln-corrected", { hasText: taken }).waitFor({ state: "visible", timeout: 3000 });
        assert(await lp.locator(".ln-row", { hasText: title }).count() > 0, `${language}: ${typed} should find ${title}`);
        assert(await lp.locator('.ln-act[data-tone="danger"][data-active="true"]').count() === 0, `${language}: Enter on ${typed} must not turn anything off`);
      }
      await lp.locator(".ln-input").fill("");
      await lp.locator(".ln-corrected").waitFor({ state: "detached", timeout: 3000 });
      await lp.locator(".ln-input").fill(language === "es" ? "mantener despierto" : "keep awake");
      await lp.waitForTimeout(150);
      await lp.locator(".ln-row").first().locator(".ln-act", { hasText: language === "es" ? "Apagar" : "Turn off" }).click();
      await lp.locator(".ln-row").first().locator(".ln-act", { hasText: language === "es" ? "Encender" : "Turn on" }).waitFor({ state: "visible", timeout: 5000 });
      const launcherTitle = lp.locator(".ln-row").first().locator(".ln-title");
      assert(await launcherTitle.evaluate(node => node.scrollWidth <= node.clientWidth), `${language}: the launcher cuts the name of Keep awake`);
      assert(await lp.locator(".ln-hint").count() === 5, "the launcher shows the same keys");
      await launch.close();
    }
    console.log("  ok  one search that executes: Cmd+K and the Quick launcher share rows, keys and actions (EN, ES)");

    // Exercise both shipped editor entry points with real pointer input.
    for (const surface of ["board", "overlay"]) {
      const boards = await browser.newContext({ viewport: { width: 1040, height: 640 }, locale: "en-US" });
      const editor = await boards.newPage();
      attachErrorGuards(editor);
      editor.setDefaultTimeout(5000);
      await editor.goto(`${base}/whiteboard-${surface}.html`);
      await editor.locator("#surface").waitFor({ state: "visible" });
      // The preview Screen strip is at the top, the Board toolbar at the bottom.
      await editor.keyboard.press("l");
      const quick = editor.locator("#quick");
      await quick.locator("[data-hint-text]").nth(1).hover();
      const hint = editor.locator(".control-hint");
      await hint.waitFor({ state: "visible" });
      const strip = await quick.boundingBox();
      const tip = await hint.boundingBox();
      if (!strip || !tip || (surface === "overlay" ? tip.y < strip.y + strip.height : tip.y + tip.height > strip.y)) {
        throw new Error(`${surface}: laser tooltip must open away from the main toolbar`);
      }
      await editor.mouse.move(100, 180);
      await editor.keyboard.press("p");
      const drag = async (x, y, x2, y2) => {
        await editor.mouse.move(x, y);
        await editor.mouse.down();
        await editor.mouse.move(x2, y2, { steps: 12 });
        await editor.mouse.up();
      };
      await drag(120, 170, 230, 210);
      await drag(560, 170, 680, 210);
      const marks = editor.locator("#surface [data-object]");
      await marks.nth(1).waitFor({ state: "attached" });
      await editor.keyboard.press("Control+n");
      const playback = editor.locator("#wb-narration");
      const add = playback.locator('button[aria-label="Add area"]');
      await add.click();
      await drag(90, 130, 270, 250);
      await add.click();
      await drag(510, 130, 740, 250);
      const areas = editor.locator(".wb-playback-frame");
      await areas.nth(1).waitFor({ state: "attached" });
      await add.click();
      await drag(240, 140, 530, 235);
      assert(await areas.count() === 1, `${surface}: overlapping playback areas should merge`);
      const move = editor.getByRole("button", { name: /^Move area \d+$/ });
      assert(await move.count() === 1, `${surface}: a playback area handle should say what it does`);
      await playback.locator('button[aria-label="Pause"]').click();
      await editor.keyboard.press("Escape");
      await playback.waitFor({ state: "hidden" });
      assert(await marks.count() === 2, `${surface}: exiting narration should restore the scene`);
      await editor.keyboard.press("Meta+z");
      assert(await marks.count() === 1, `${surface}: narration should not write to undo history`);

      // A held arrow key moves the selection as a single undo step.
      const left = node => node.evaluate(el => el.getBoundingClientRect().left);
      const start = await left(marks.first());
      await editor.keyboard.press("s");
      await editor.mouse.click(175, 190);
      for (let i = 0; i < 25; i++) await editor.keyboard.press("ArrowRight");
      assert(Math.abs(await left(marks.first()) - start - 25) < 1, `${surface}: arrow keys should move the selection`);
      await editor.keyboard.press("Meta+z");
      assert(await marks.count() === 1 && Math.abs(await left(marks.first()) - start) < 1, `${surface}: one undo should take back the whole move`);

      // Text always fits its box, both on the canvas and while it is being written.
      await editor.keyboard.press("t");
      await drag(300, 300, 700, 340);
      const field = editor.locator(".wb-write-field");
      await field.waitFor({ state: "visible" });
      await editor.keyboard.type("one two three four five six seven eight nine ten");
      if (surface === "board") {
        const anchor = () => editor.evaluate(() => {
          const box = document.querySelector(".wb-write-field").getBoundingClientRect();
          return box.left - document.querySelector("#surface").getBoundingClientRect().width / 2;
        });
        const before = await anchor();
        await editor.setViewportSize({ width: 900, height: 600 });
        await editor.waitForTimeout(200);
        assert(Math.abs(await anchor() - before) < 1, "board: the text field should follow its text when the window changes size");
        await editor.setViewportSize({ width: 1040, height: 640 });
        await editor.waitForTimeout(200);
      }
      await editor.mouse.click(60, 420);
      await field.waitFor({ state: "detached" });
      const label = editor.locator("#surface [data-lettering]");
      await editor.keyboard.press("s");
      await editor.mouse.click(320, 318);
      const grip = await editor.locator('#surface [data-handle="right"]').boundingBox();
      await drag(grip.x + grip.width / 2, grip.y + grip.height / 2, 440, grip.y + grip.height / 2);
      const fit = await label.evaluate(node => {
        const lines = [...node.querySelectorAll("tspan")];
        return { lines: lines.length, room: node.querySelector("svg").height.baseVal.value, last: Number(lines.at(-1).getAttribute("y")) };
      });
      assert(fit.lines > 2 && fit.last < fit.room, `${surface}: a narrower text box should grow to show every line (${JSON.stringify(fit)})`);

      // A text without background has no fill to give, so a note keeps its own paper.
      await editor.keyboard.press("Meta+c");
      await editor.keyboard.press("n");
      await drag(720, 280, 880, 420);
      await field.waitFor({ state: "visible" });
      await editor.keyboard.type("note");
      await editor.mouse.click(60, 420);
      await field.waitFor({ state: "detached" });
      const notePaper = () => marks.last().locator("path").first().getAttribute("fill");
      const notePaperBefore = await notePaper();
      await editor.mouse.click(800, 350, { button: "right" });
      await editor.getByRole("menuitem", { name: "Paste style" }).or(editor.getByRole("button", { name: "Paste style" })).first().click();
      assert(/^#/.test(notePaperBefore) && await notePaper() === notePaperBefore, `${surface}: pasting a text style should keep the note paper`);
      await editor.keyboard.press("s");

      if (surface === "board") {
        const pinch = await editor.evaluate(async () => {
          const canvas = document.querySelector("#surface");
          const zoom = () => Number(/scale\(([\d.]+)\)/.exec(document.querySelector(".wb-objects").getAttribute("transform"))[1]);
          const before = zoom();
          const fire = (type, scale) => canvas.dispatchEvent(Object.assign(new Event(type, { bubbles: true, cancelable: true }), { scale, clientX: 400, clientY: 320 }));
          fire("gesturestart", 1);
          fire("gesturechange", 1.4);
          // The same pinch can also arrive as a wheel turn, which must not zoom twice.
          canvas.dispatchEvent(new WheelEvent("wheel", { deltaY: -40, ctrlKey: true, bubbles: true, cancelable: true }));
          fire("gestureend", 1.4);
          await new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)));
          return zoom() / before;
        });
        assert(Math.abs(pinch - 1.4) < 0.001, `board: a trackpad pinch should zoom once (${pinch})`);
      }

      // On a board, Clear asks at its row, with the shared question: the menu waits and Escape keeps the marks. On Screen it
      // acts at once, for a person who presents. One undo brings the marks back on both.
      const total = await marks.count();
      const question = editor.locator(".confirm-card");
      const clearRow = editor.locator('#options [data-command="clear"]');
      const askClear = async () => {
        await clearRow.click();
        await question.waitFor({ state: "visible" });
      };
      await editor.keyboard.press("?");
      await editor.getByRole("searchbox", { name: "Search action or shortcut" }).fill("clear");
      if (surface === "board") {
        await askClear();
        assert(await question.locator("svg").count() === 3, "board: the question should draw its icons");
        await editor.keyboard.press("Escape");
        await question.waitFor({ state: "hidden" });
        assert(await marks.count() === total, "board: Escape should keep the marks");
        await askClear();
        await question.getByRole("button", { name: "Clear", exact: true }).click();
      } else {
        await clearRow.click();
        assert(await question.count() === 0, "screen: Clear should ask nothing");
      }
      await editor.locator("#options").waitFor({ state: "hidden" });
      assert(await marks.count() === 0, `${surface}: Clear should take every mark away`);
      await editor.keyboard.press("Meta+z");
      assert(await marks.count() === total, `${surface}: undo should bring the marks back`);
      await boards.close();
    }
    console.log("  ok  Boards and Screen draw, narrate, merge areas, exit, undo, move with the keyboard, fit text, pinch and clear");

    await checkBoards({ browser, base, assert, waitForBoot, attachErrorGuards });
    console.log("  ok  Boards library and board window: focus, single sends, deleted, renamed and failed boards (EN, ES)");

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
