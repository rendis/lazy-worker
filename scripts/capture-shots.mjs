#!/usr/bin/env node
// Captures Retina (2x) screenshots of the built Lazy Worker webview in WebKit
// (the same engine macOS uses) and saves them to docs/images/screens/.
//
// Run: npm run build && node scripts/capture-shots.mjs

import { createServer } from "node:http";
import { createReadStream, existsSync, mkdirSync, readdirSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { extname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = resolve(fileURLToPath(new URL("..", import.meta.url)));
const dist = join(root, "dist");
const outDir = join(root, "docs", "images", "screens");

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

async function waitForBoot(page) {
  await page.waitForFunction(() => {
    const ws = document.querySelector(".workspace");
    return ws && !ws.hasAttribute("data-booting");
  }, { timeout: 15000 });
  await page.waitForTimeout(350);
}

async function openView(page, selector, view) {
  await page.locator(selector).first().click();
  await page.waitForFunction(
    v => {
      const panel = document.querySelector(`[data-module-view="${v}"]`);
      return panel && !panel.hasAttribute("hidden");
    },
    view,
    { timeout: 5000 },
  );
  await page.waitForTimeout(350);
}

async function run() {
  const pw = await loadPlaywright();
  if (!pw) {
    console.error("capture-shots: Playwright is not available.");
    process.exit(1);
  }
  mkdirSync(outDir, { recursive: true });
  const executablePath = findWebkitBinary();
  const server = await serveDist();
  const port = server.address().port;
  const base = `http://127.0.0.1:${port}`;
  const browser = await pw.webkit.launch({ executablePath });

  try {
    const context = await browser.newContext({
      viewport: { width: 1160, height: 720 },
      deviceScaleFactor: 2,
      locale: "en-US",
      reducedMotion: "reduce",
    });
    const page = await context.newPage();

    await page.addInitScript(() => {
      localStorage.setItem("lazy-worker-tour", "seen");
    });

    await page.goto(`${base}/`);
    await waitForBoot(page);

    // Dismiss the First steps checklist so Home shows Tools, To do, Recent meetings, and Devices.
    const hideStart = page.locator(".home-start-hide, [aria-label='Hide first steps']").first();
    if (await hideStart.isVisible().catch(() => false)) {
      await hideStart.click();
      await page.waitForTimeout(250);
    }

    // Turn Keep awake on so Active tools and live status show clearly, then wait for the toast to clear.
    const caffeinatePower = page.locator('[data-home-tool="caffeinate"] [data-tool-power="caffeinate"]').first();
    if (await caffeinatePower.isVisible().catch(() => false)) {
      await caffeinatePower.click();
      await page.waitForTimeout(1600);
    }

    // 1. Home (light)
    await page.screenshot({ path: join(outDir, "home.png") });
    console.log("  saved docs/images/screens/home.png");

    // 2. Meetings — open "Revisión del plan Q1" via the sidebar favorite and enable Transcript beside
    await openView(page, '[data-view="meetings"]', "meetings");
    const favoriteMeeting = page.locator(".sidebar").getByText("Revisión del plan Q1").first();
    if (await favoriteMeeting.isVisible().catch(() => false)) {
      await favoriteMeeting.click();
      await page.waitForTimeout(450);
    }
    const besideBtn = page.locator('[data-module-view="meetings"]').getByText("Transcript beside").first();
    if (await besideBtn.isVisible().catch(() => false)) {
      await besideBtn.click();
      await page.waitForTimeout(350);
    }
    await page.screenshot({ path: join(outDir, "meetings.png") });
    console.log("  saved docs/images/screens/meetings.png");

    // 3. Devices — open "iMac del estudio" inside the Devices view
    await openView(page, '[data-view="devices"]', "devices");
    const studioMac = page.locator('[data-module-view="devices"]').getByText("iMac del estudio").first();
    if (await studioMac.isVisible().catch(() => false)) {
      await studioMac.click();
      await page.waitForTimeout(450);
    }
    await page.screenshot({ path: join(outDir, "devices.png") });
    console.log("  saved docs/images/screens/devices.png");

    // 4. AI apps
    await openView(page, '[data-section="ai"], [data-view="proxy"]', "proxy");
    await page.screenshot({ path: join(outDir, "ai.png") });
    console.log("  saved docs/images/screens/ai.png");

    // 5. Awake
    await openView(page, '[data-section="awake"], [data-view="activity"]', "activity");
    await page.screenshot({ path: join(outDir, "awake.png") });
    console.log("  saved docs/images/screens/awake.png");

    // 6. Dark mode (Home)
    const themeToggle = page.locator("#home-appearance, [aria-label='Switch between light and dark mode']").first();
    if (await themeToggle.isVisible().catch(() => false)) {
      await themeToggle.click();
      await page.waitForTimeout(350);
    }
    await openView(page, '[data-view="tools"]', "tools");
    await page.screenshot({ path: join(outDir, "home-dark.png") });
    console.log("  saved docs/images/screens/home-dark.png");

    // 7. Dark mode (Meetings document)
    await openView(page, '[data-view="meetings"]', "meetings");
    await page.screenshot({ path: join(outDir, "meetings-dark.png") });
    console.log("  saved docs/images/screens/meetings-dark.png");

    await context.close();

    // 8. Floating meeting window (side-by-side live transcript + summary)
    const floatCtx = await browser.newContext({
      viewport: { width: 820, height: 480 },
      deviceScaleFactor: 2,
      locale: "en-US",
      reducedMotion: "reduce",
    });
    const floatPage = await floatCtx.newPage();
    await floatPage.goto(`${base}/floating.html?preview&lang=en&names&mode=both&size=expanded&theme=light`);
    const splitBtn = floatPage.locator('[aria-label="Show transcript and summary together"]').first();
    await splitBtn.waitFor({ state: "visible", timeout: 10000 }).catch(() => {});
    if (await splitBtn.isVisible().catch(() => false)) {
      await splitBtn.click();
      await floatPage.mouse.move(10, 10);
    }
    await floatPage.waitForFunction(() => {
      const text = (document.body.textContent ?? "").trim();
      return !text.includes("The summary appears here as the meeting goes on.") && text.length > 500;
    }, { timeout: 22000 }).catch(() => {});
    await floatPage.waitForTimeout(350);
    await floatPage.screenshot({ path: join(outDir, "floating.png") });
    console.log("  saved docs/images/screens/floating.png");
    await floatCtx.close();

    console.log("capture-shots: ok");
  } finally {
    await browser.close();
    server.close();
  }
}

run().catch(err => {
  console.error(`capture-shots: FAILED\n${err?.stack ?? err}`);
  process.exit(1);
});
