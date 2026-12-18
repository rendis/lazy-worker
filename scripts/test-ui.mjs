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
    if (target.view === "proxy") {
      // Each app card shows how it connects without expanding anything.
      const rows = await page.locator(".proxy-app-card:visible").count();
      assert(rows > 0, `${lang}/${target.name}: no app row is in view`);
      const chips = await page.locator(".proxy-app-card .route-chip:visible").count();
      assert(chips > 0, `${lang}/${target.name}: no row says its connection`);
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
        // The first run is one screen: language, appearance and one button. No steps, no skip, no progress.
        assert(await p.locator("#onboarding [data-step], #onboarding-skip, #onboarding-back, #onboarding-progress").count() === 0, "the first run must be a single screen");
        assert(await p.locator('#onboarding [data-language], #onboarding [data-theme-choice]').count() >= 6, "the first run offers language and appearance");
        assert(await p.locator("#onboarding-launcher-line").isVisible(), "the first run says which shortcut opens the Quick launcher");
        // One row asks whether to tell about meetings: on by default, and it says it only asks.
        assert(await p.locator("input[data-onboarding-detect]").isChecked(), "Tell me when a meeting starts is on by default where it is supported");
        assert((await p.locator("#onboarding-detect-row").innerText()).includes("It only asks. It never records by itself."), "the detection row says it only asks");
        await p.locator("#onboarding-next").click();
        await p.locator("#onboarding").waitFor({ state: "hidden", timeout: 5000 });
        await p.waitForTimeout(450);
        // No tour starts by itself: the guide opens only from its button.
        assert(await p.locator("#guide-window[data-open]").count() === 0, "no tour may open after the first run");
        assert(await p.locator("#home-start, .home-start-fold").count() > 0, "Home leads with the first steps");
      }
      await checkNoHorizontalOverflow(p, check.label);
      await ctx.close();
    }
    console.log("  ok  preview URL states (onboarding on one screen, key-missing, accessibility)");

    // 4a. The Quick launcher shortcut, now only in Settings: presets, recording, clearing and a stable toggle.
    {
      const ctx = await browser.newContext({ viewport: { width: 1040, height: 640 } });
      const p = await ctx.newPage();
      attachErrorGuards(p);
      await p.goto(`${base}/`);
      await waitForBoot(p);
      await p.locator('[data-view="settings"]').first().click();
      await p.locator("#launcher-shortcut-button").waitFor({ state: "visible", timeout: 5000 });
      const presets = await p.locator("#launcher-shortcut-setting .shortcut-preset").count();
      assert(presets === 4, `expected 4 shortcut presets in Settings, got ${presets}`);
      await p.locator("#launcher-shortcut-button").click();
      const recording = await p.locator("#launcher-shortcut-setting [data-launcher-field]").getAttribute("data-recording");
      assert(recording === "true", `expected shortcut field to enter recording mode (got ${recording})`);
      await p.keyboard.press("Escape");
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
      await p.locator('[data-permission-row="microphone"]').waitFor({ state: "visible", timeout: 5000 });
      const state = id => p.locator(`[data-permission-state="${id}"]`).getAttribute("data-state");
      await p.waitForFunction(() => document.querySelector('[data-permission-state="accessibility"]')?.getAttribute("data-state") === "missing", { timeout: 5000 });
      assert((await state("microphone")) === "missing", "the microphone that was never asked shows as missing");
      assert((await state("accessibility")) === "missing", "Accessibility that is required shows as missing");
      assert((await p.locator('[data-permission-state="systemAudio"]').isHidden()), "a permission macOS cannot report shows no state");
      assert((await p.locator('[data-permission-state="localNetwork"]').isHidden()), "Local network shows no state");
      assert(await p.locator("#hide-while-sharing").isDisabled(), "the hide while sharing switch waits for Accessibility");
      assert(await p.locator('#sharing-missing [data-permission-missing]').isVisible(), "the switch says why it is off");
      // Allow explains first, and closing the window asks nothing.
      await p.locator('[data-permission-action="microphone:allow"]').click();
      await p.locator("#permission-window").waitFor({ state: "visible", timeout: 5000 });
      assert((await p.locator("#permission-title").textContent())?.length, "the window names what is asked");
      await p.locator("#permission-close").click();
      await p.locator("#permission-window").waitFor({ state: "hidden", timeout: 5000 });
      assert((await state("microphone")) === "missing", "closing the explanation asks nothing");
      // Asking from the window turns the row to allowed.
      await p.locator('[data-permission-action="microphone:allow"]').click();
      await p.locator("#permission-window .action-footer button").last().click();
      await p.waitForFunction(() => document.querySelector('[data-permission-state="microphone"]')?.getAttribute("data-state") === "allowed", { timeout: 5000 });
      await checkNoHorizontalOverflow(p, "permissions tab");
      // The permission missing where it bites: Appear active in Home and Meetings own status.
      await p.locator('.sidebar [data-view="tools"]').click();
      await p.locator('[data-permission-missing="activity"]').first().waitFor({ state: "visible", timeout: 5000 });
      await ctx.close();
    }
    console.log("  ok  permissions and privacy: rows, states, and explanations");

    // 4c. A device you control: four tabs, Screen/Files/Mailbox and Open its Lazy Worker in its header, an offline
    // device that keeps its page, Ask for access where a control is off, and the pairing questions and result.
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
      assert(tabs.join() === "tools,apps,actions,share", `a controlled device has four tabs, got ${tabs.join()}`);
      const head = pane.locator(".device-actions button");
      assert(await head.count() >= 5, "the header holds Screen, Files, Mailbox, Open its Lazy Worker and the menu");
      assert(await pane.locator(".device-open").isEnabled(), "Open its Lazy Worker is on for an online device");
      // Files, Terminal and Screen are off on that device: each row offers Ask for access, and a note says it was sent.
      const ask = pane.locator(".ask-access button, button.ask-access");
      await ask.first().waitFor({ state: "attached", timeout: 5000 });
      assert(await ask.count() >= 3, `expected Ask for access on the off rows, got ${await ask.count()}`);
      await checkNoHorizontalOverflow(p, "controlled device");
      // An offline device keeps its page, says so once with Try again, and What I share with it stays usable.
      await p.locator(".text-link:visible", { hasText: "All devices" }).first().click();
      await p.locator(".device-pane[data-open]").waitFor({ state: "hidden", timeout: 5000 });
      await p.locator("#device-list .device-toggle").nth(1).evaluate(node => node.click());
      const offline = p.locator(".device-pane[data-open] .device-offline");
      await offline.waitFor({ state: "visible", timeout: 5000 });
      assert(await offline.locator("button").count() === 1, "the offline notice has one Try again");
      const shareTab = p.locator('.device-pane[data-open] [data-tab="share"]');
      assert(await shareTab.isEnabled(), "What I share with it stays usable while offline");
      assert(await p.locator(".device-pane[data-open] .device-open").isDisabled(), "Open its Lazy Worker waits while offline");
      // The pairing window asks whose device it is, and its result stays open with the way back.
      await p.locator(".text-link:visible", { hasText: "All devices" }).first().click();
      await p.locator("#allow-control").click();
      const owner = p.locator("#pair-device-window .owner-choice");
      await owner.waitFor({ state: "visible", timeout: 8000 });
      assert(await owner.locator("button, label").count() === 2, "Is this device yours? has two answers");
      await p.locator("#pair-device-window .pair-result .guide-actions").waitFor({ state: "visible", timeout: 15000 });
      await p.waitForTimeout(9000);
      assert(await p.locator("#pair-device-window .pair-result .guide-actions").isVisible(), "the pairing result does not close by itself");
      assert(await p.locator("#pair-device-window .pair-result .guide-actions button").count() === 3, "the result offers adjust, the other direction and done");
      await ctx.close();
    }
    console.log("  ok  Devices: four tabs, header actions, offline page, Ask for access, owner question, open result");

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
      // Downloads still running: the strip says what is missing, says it can record, and opens the picker directly.
      await open("?meetings=models-missing", async p => {
        const strip = p.locator(".meetings-prep");
        await strip.waitFor({ state: "visible", timeout: 5000 });
        await p.waitForFunction(() => document.querySelector(".meetings-prep")?.textContent?.includes("when this finishes"), null, { timeout: 5000 }).catch(() => {});
        assert((await strip.textContent())?.includes("You can record when this finishes"), "the strip says when recording will be possible");
        await p.locator(".meetings-prep-summaries button").click();
        await p.locator("#meetings-pick-window, .meetings-pick-window").first().waitFor({ state: "visible", timeout: 5000 });
        await checkNoHorizontalOverflow(p, "meetings strip");
      });
      // Only the summaries missing: the strip says you can record now and offers Choose.
      await open("", async p => {
        await p.locator(".meetings-prep").waitFor({ state: "visible", timeout: 5000 });
        await p.waitForFunction(() => document.querySelector(".meetings-prep")?.textContent?.includes("You can record now"), null, { timeout: 5000 }).catch(() => {});
        assert((await p.locator(".meetings-prep").textContent())?.includes("You can record now"), "the strip says You can record now");
      });
      // Everything ready: the strip is gone.
      await open("?meetings=models-ready", async p => {
        await p.waitForTimeout(600);
        await p.waitForFunction(() => document.querySelector(".lib-banner")?.getBoundingClientRect().height === 0, null, { timeout: 3000 }).catch(() => {});
        assert(await p.locator(".meetings-prep-box").getAttribute("inert") !== null, "nothing is missing, so the preparation strip is folded away");
        assert((await p.locator(".lib-banner").boundingBox())?.height === 0, "the folded strip takes no room");
      });
      await open("", async p => {
        await p.locator('[data-meeting-row="0000000000000001"]').click();
        await p.locator(".doc-section-tasks").waitFor({ state: "visible", timeout: 5000 });
        const order = await p.evaluate(() => {
          const tasks = document.querySelector(".doc-section-tasks");
          const summary = document.querySelector(".doc-section-summary");
          return !!tasks && !!summary && !!(tasks.compareDocumentPosition(summary) & Node.DOCUMENT_POSITION_FOLLOWING);
        });
        assert(order, "the tasks card comes before the summary");
        const folded = p.locator(".doc-details-trigger");
        assert(await folded.getAttribute("aria-expanded") === "false", "the document details start folded");
        await folded.click();
        await p.waitForFunction(() => document.querySelector(".doc-details-trigger")?.getAttribute("aria-expanded") === "true", null, { timeout: 3000 });
        await p.locator(".doc-tabs button").nth(2).click();
        const answers = p.locator(".turn-answers >> visible=true");
        await answers.first().waitFor({ state: "visible", timeout: 5000 });
        assert(await p.locator(".turn-answers button").count() >= 2, "a suggested name offers confirm and reject in the transcript");
        await checkNoHorizontalOverflow(p, "meetings document");
      });
    }
    console.log("  ok  Meetings: preparation strip, compact header with Details, tasks on top, inline voice answer");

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
    await awakePage.locator('[data-tool-card="activity"] [data-tool-power="activity"]').scrollIntoViewIfNeeded();
    assert(await awakePage.locator('[data-tool-card="activity"] [data-tool-power="activity"]').isVisible(), "Appear active card is not on the page");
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
      const steps = await p.locator(".home-start-step").count();
      assert(steps >= 3, `Home leads with first steps (got ${steps})`);
      await p.locator(".home-start-step").first().hover();
      await p.locator(".home-start-skip").first().click();
      assert(await p.locator(".home-start-step").count() === steps - 1, "skipping a step removes only that step");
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
      await p.keyboard.press("Meta+k");
      await p.locator("#jump-window").waitFor({ state: "visible", timeout: 5000 });
      await p.locator("#jump-results .ln-row").first().waitFor({ state: "visible", timeout: 5000 });
      assert(await p.locator("#jump-input").getAttribute("placeholder") === (language === "es" ? "Buscar o ejecutar…" : "Search or run…"), "the search says it also runs");
      assert(await p.locator("#jump-window .ln-hint").count() === 5, "the keys sit under the rows");
      assert(await p.locator("#jump-results .ln-origin").evaluateAll(nodes => nodes.every(node => node.dataset.kind === "remote")), "only a row about another device names a device");
      const pillTexts = await p.locator("#jump-results .ln-act").allTextContents();
      assert(!pillTexts.some(text => /Lazy Worker/.test(text)), `no row repeats "Open in Lazy Worker" as a pill, got ${JSON.stringify(pillTexts)}`);
      assert(await p.locator("#jump-results .ln-row[aria-selected='true'] .ln-open").isVisible(), "the selected row has its open icon");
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
