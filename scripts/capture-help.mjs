#!/usr/bin/env node
// Captures the pictures of Help (src/help/articles.ts) from the browser preview, in WebKit (the engine macOS uses),
// for both languages and both themes, and saves them as WebP under src/assets/help/. It follows the articles of Windows
// too (`?system=windows`), and keeps a picture of Windows (`launcher-1-windows-es-dark.webp`) only where it looks different.
//
// Each step with a `shot` names a scene: the page to open, what to press on the way, and the element to ring. The
// script follows it, rings that element where it really is, with the number of the step beside it, and keeps only
// the part of the window around it. Run it again after a change of the interface: `npm run help:shots`.
// It needs Playwright with its WebKit (as scripts/capture-shots.mjs) and `cwebp` (Homebrew: `brew install webp`).
//
//   npm run help:shots                 every picture
//   npm run help:shots -- record pair  the pictures of these articles only

import { execFile, execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, rmSync, statSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { promisify } from "node:util";
import { previewSystem } from "../src/bridge/preview/facts.ts";
import { articlesFor, shotName } from "../src/help/articles.ts";
import { messages } from "../src/i18n/messages.ts";
import { systemMessages } from "../src/i18n/systems.ts";
import { clockAt, passTime, stopClock, timezoneId } from "./picture-clock.mjs";

const root = resolve(fileURLToPath(new URL("..", import.meta.url)));
const outDir = join(root, "src", "assets", "help");
const work = join(tmpdir(), `lazy-worker-help-${process.pid}`);
const VIEWPORT = { width: 1040, height: 720 };
const SCALE = 2;
/** The widest picture kept, in pixels: twice the widest place Help shows it in. */
const MAX_WIDTH = 1040;
const RING = "#f08a3c";
/**
 * The fonts of macOS on a page of another system (`src/ui/fonts.css`). This Mac has no Ubuntu Sans, and the letters alone are no
 * reason for a picture of its own.
 */
const MAC_FONT = ":root[data-system] { --font-text: system-ui, sans-serif !important; --font-mono: ui-monospace, monospace !important; }";
/** How many pages share the pictures of a language, side by side. */
const PAGES = 6;
const languages = ["es", "en"];
const themes = ["dark", "light"];

async function loadPlaywright() {
  try {
    return await import("playwright");
  } catch { /* fall through */ }
  const candidates = process.env.PLAYWRIGHT_DIR ? [process.env.PLAYWRIGHT_DIR] : [];
  const npxRoot = join(homedir(), ".npm", "_npx");
  if (existsSync(npxRoot)) for (const entry of readdirSync(npxRoot)) candidates.push(join(npxRoot, entry, "node_modules", "playwright"));
  for (const dir of candidates) if (existsSync(join(dir, "index.mjs"))) return import(pathToFileURL(join(dir, "index.mjs")).href);
  return null;
}

function findWebkit() {
  if (process.env.PLAYWRIGHT_WEBKIT && existsSync(process.env.PLAYWRIGHT_WEBKIT)) return process.env.PLAYWRIGHT_WEBKIT;
  const cache = join(homedir(), "Library", "Caches", "ms-playwright");
  if (!existsSync(cache)) return undefined;
  for (const build of readdirSync(cache).filter(name => name.startsWith("webkit-")).sort().reverse()) {
    const runner = join(cache, build, "pw_run.sh");
    if (existsSync(runner)) return runner;
  }
  return undefined;
}

/** `{key}` in a selector becomes the words of that message in the language of the picture. */
function words(selector, language, system) {
  return selector.replace(/\{([A-Za-z0-9]+)\}/g, (_, key) => {
    const text = systemMessages[system]?.[language][key] ?? messages[language][key];
    if (text === undefined) throw new Error(`unknown message ${key} in ${selector}`);
    return text.replace(/"/g, '\\"');
  });
}

/**
 * Serves a build of its own of the pages, of the code of now, so editing the source during a capture changes nothing. The development
 * server sends each module of the source by itself, hundreds for each picture, and that took most of the time.
 */
async function serve() {
  const { build, preview } = await import("vite");
  const outDir = join(work, "pages");
  await build({ root, logLevel: "error", build: { outDir, reportCompressedSize: false } });
  const server = await preview({ root, logLevel: "error", build: { outDir }, preview: { port: 0, strictPort: false, host: "127.0.0.1", headers: { "cache-control": "max-age=3600" } } });
  return { server, base: `http://127.0.0.1:${server.httpServer.address().port}/` };
}

/** Where an element is, when a person can see it: neither faded out, nor closed, nor under a window. */
async function seenAt(target) {
  const at = await target.evaluate(node => {
    const { x, y, width, height } = node.getBoundingClientRect();
    if (!node.checkVisibility({ opacityProperty: true, visibilityProperty: true })) return undefined;
    const hit = document.elementFromPoint(x + width / 2, y + height / 2);
    return hit && (node.contains(hit) || hit.contains(node)) ? [x, y, width, height].map(Math.round).join() : undefined;
  });
  if (!at) throw new Error("what the picture marks is not in sight");
  return at;
}

/**
 * A page for one picture, in a browser context of its own: nothing that another picture left is in it, and its clock does not play
 * again the time of the ones before, as it does on each page that a context opens.
 */
async function freshPage(browser, language, theme) {
  const context = await browser.newContext({ viewport: VIEWPORT, deviceScaleFactor: SCALE, reducedMotion: "reduce", locale: language === "es" ? "es-ES" : "en-US", timezoneId });
  await stopClock(context);
  await context.addInitScript(([language, theme]) => {
    localStorage.setItem("lazy-worker-preview-preferences", JSON.stringify({ language, theme, seenVersion: "9.9.9" }));
    localStorage.setItem("lazy-worker-theme", theme);
    localStorage.setItem("lazy-worker-tour", "seen");
    // The window that explains the search of the network already showed.
    localStorage.setItem("lazy-worker-localNetwork-explained", "1");
  }, [language, theme]);
  return context.newPage();
}

/** Makes the pictures of a step and gives the file of each theme. */
async function capture(browser, base, language, article, index, system) {
  const files = {};
  // Starting the app is most of the work, so its panel is opened once and changes its theme. The other windows choose theirs as they open.
  const loads = article.steps[index].shot.scene.page ? themes.map(theme => [theme]) : [themes];
  for (const load of loads) {
    const page = await freshPage(browser, language, load[0]);
    try {
      const target = await openScene(page, base, language, article, index, system);
      for (const theme of load) {
        if (theme !== load[0]) await page.evaluate(theme => {
          for (const ring of document.querySelectorAll("[data-help-ring]")) ring.remove();
          document.documentElement.dataset.theme = theme;
        }, theme);
        files[theme] = await picture(page, target, language, theme, article, index, system);
      }
    } finally {
      await page.context().close();
    }
  }
  return files;
}

/** Follows the scene of a step to what it marks. */
async function openScene(page, base, language, article, index, system) {
  const { scene } = article.steps[index].shot;
  const say = selector => words(selector, language, system);
  const address = new URL(`${scene.page ?? ""}${scene.query ?? ""}`, base);
  if (system !== "macos") address.search += `${address.search ? "&" : "?"}system=${system}`;
  await clockAt(page, 0);
  await page.goto(address.href);
  if (system !== "macos") await page.addStyleTag({ content: MAC_FONT });
  if (!scene.page) {
    await page.waitForFunction(() => !document.querySelector(".workspace")?.hasAttribute("data-booting"), null, { timeout: 20000 });
  }
  await passTime(page, 700);
  let waited = 0;
  for (const step of scene.open) {
    if ("stroke" in step) {
      const [start, ...points] = step.stroke;
      await page.mouse.move(...start);
      await page.mouse.down();
      for (const [x, y] of points) await page.mouse.move(x, y, { steps: 8 });
      await page.mouse.up();
      continue;
    }
    if ("type" in step) {
      await page.locator(say(step.in)).first().fill(step.type);
      if (step.wait) await clockAt(page, waited += step.wait);
      await passTime(page, step.wait ?? 550);
      continue;
    }
    const control = page.locator(say(step.click)).first();
    if (step.optional && !(await control.isVisible())) continue;
    // A row whose name runs long can sit over its own button; the press then goes to the button itself, never to what covers it.
    await control.click({ timeout: 4000 }).catch(() => control.dispatchEvent("click"));
    // What the scene waits for also goes by on its clock, always the same.
    if (step.wait) await clockAt(page, waited += step.wait);
    await passTime(page, step.wait ?? 550);
  }
  const target = page.locator(say(scene.target)).first();
  await target.waitFor({ state: "visible", timeout: 8000 });
  await target.evaluate(node => node.scrollIntoView({ block: "center", inline: "nearest" }));
  await passTime(page, 350);
  return target;
}

/** Rings what a step marks and keeps the part of the window around it. */
async function picture(page, target, language, theme, article, index, system) {
  const { scene } = article.steps[index].shot;
  const say = selector => words(selector, language, system);
  // Nothing should look pressed or hovered in the picture.
  await page.mouse.move(2, VIEWPORT.height - 2);
  await page.evaluate(() => (document.activeElement instanceof HTMLElement) && document.activeElement.blur());
  // A busy machine draws late, so what still opens or slides ends before anything is measured.
  await page.evaluate(() => Promise.race([
    Promise.allSettled(document.getAnimations().filter(({ effect }) => effect?.getComputedTiming().endTime !== Infinity).map(({ finished }) => finished)),
    new Promise(resolve => setTimeout(resolve, 3000)),
  ]).then(() => undefined));
  await passTime(page, 250);
  const seen = await seenAt(target);
  const box = await target.boundingBox();
  const also = scene.also ? await page.locator(say(scene.also)).first().boundingBox() : null;
  const frame = await page.locator(say(scene.frame ?? "main")).first().boundingBox();
  if (!box) throw new Error("target has no box");
  // What the target belongs to: the nearest row, card or list around it that is as wide as a picture (or as the frame
  // allows). The picture keeps it whole across, so no word is cut and the marked button keeps its row.
  // A scene can name it instead (`context`), where the nearest wide parent is the whole window.
  const context = scene.context ? await page.locator(say(scene.context)).first().boundingBox() : await target.evaluate((node, [minimum, edge]) => {
    const limit = Math.min(minimum, edge.width);
    let at = node.parentElement;
    let found = node.getBoundingClientRect();
    while (at && at !== document.body) {
      const rect = at.getBoundingClientRect();
      if (rect.width > edge.width + 1 || rect.x < edge.x - 1) {
        // Wider than the frame (a header in the title bar): the frame is its width.
        found = { x: edge.x, y: rect.y, width: edge.width, height: rect.height };
        break;
      }
      found = rect;
      if (rect.width >= limit && rect.height > 0) break;
      at = at.parentElement;
    }
    return { x: found.x, y: found.y, width: found.width, height: found.height };
  }, [scene.width ?? 560, frame ?? { x: 0, width: VIEWPORT.width }]);

  // The ring around each element, and the number of the step at its corner.
  await page.evaluate(({ rings, number, color }) => {
    for (const [at, rect] of rings.entries()) {
      const ring = document.createElement("div");
      ring.dataset.helpRing = "";
      Object.assign(ring.style, {
        position: "fixed", left: `${rect.x - 5}px`, top: `${rect.y - 5}px`, width: `${rect.width + 10}px`, height: `${rect.height + 10}px`,
        border: `2.5px solid ${color}`, borderRadius: "11px", boxShadow: `0 0 0 4px ${color}40`, zIndex: "2147483646", pointerEvents: "none",
      });
      document.body.append(ring);
      if (at > 0) continue;
      const badge = document.createElement("div");
      badge.dataset.helpRing = "";
      badge.textContent = String(number);
      Object.assign(badge.style, {
        // At the edge of the window the number goes just inside, so the picture never cuts it.
        position: "fixed", left: `${Math.max(2, rect.x - 16)}px`, top: `${Math.max(2, rect.y - 16)}px`, width: "22px", height: "22px", borderRadius: "50%",
        display: "grid", placeItems: "center", background: color, color: "#1d1b19", font: "700 13px/1 -apple-system, system-ui, sans-serif",
        boxShadow: "0 1px 3px rgba(0,0,0,.35)", zIndex: "2147483647", pointerEvents: "none",
      });
      document.body.append(badge);
    }
  }, { rings: [box, also].filter(Boolean), number: index + 1, color: RING });

  // The part of the window to keep: across, the whole of its context (at least `width`, inside the frame); down,
  // `height` around the target, and the whole context when it is not much taller. Never smaller than the ring and its
  // number. Help shows it at its own size, so its words read as in the app.
  const bounds = frame ?? { x: 0, y: 0, ...VIEWPORT };
  const inside = (start, size, low, length) => Math.min(Math.max(start, low), Math.max(low, low + length - size));
  const around = (start, length, size, low, room) => {
    const want = Math.min(Math.max(size, length), room);
    return { start: inside(start + length / 2 - want / 2, want, low, room), size: want };
  };
  const across = around(context.x - 12, context.width + 24, scene.width ?? 560, bounds.x, bounds.width);
  const fits = context.height + 24 <= Math.max(scene.height ?? 240, 360);
  const down = fits
    ? around(context.y - 12, context.height + 24, scene.height ?? 240, bounds.y, bounds.height)
    : around(box.y, box.height + 48, scene.height ?? 240, bounds.y, bounds.height);
  const left = Math.max(0, Math.min(across.start, box.x - 24));
  const top = Math.max(0, Math.min(down.start, box.y - 24));
  const right = Math.min(VIEWPORT.width, Math.max(across.start + across.size, box.x + box.width + 16));
  const bottom = Math.min(VIEWPORT.height, Math.max(down.start + down.size, box.y + box.height + 16));
  // No edge cuts through words: an edge that crosses a line of text moves to leave it out, never past the ring.
  const edges = await page.evaluate(({ edges, keep, limit }) => {
    const lines = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      if (!node.textContent.trim() || node.parentElement.closest("[data-help-ring]")) continue;
      if (!node.parentElement.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
      // Where scrolling or a window above hides part of a line, only what shows counts, and a half-shown line is left out.
      let view = { left: 0, top: 0, right: innerWidth, bottom: innerHeight };
      for (let at = node.parentElement; at; at = at.parentElement) {
        if (getComputedStyle(at).overflow === "visible") continue;
        const box = at.getBoundingClientRect();
        view = { left: Math.max(view.left, box.left), top: Math.max(view.top, box.top), right: Math.min(view.right, box.right), bottom: Math.min(view.bottom, box.bottom) };
      }
      const range = document.createRange();
      range.selectNodeContents(node);
      for (const rect of range.getClientRects()) {
        const shown = { left: Math.max(rect.left, view.left), top: Math.max(rect.top, view.top), right: Math.min(rect.right, view.right), bottom: Math.min(rect.bottom, view.bottom) };
        if (shown.right - shown.left < 1 || shown.bottom - shown.top < 1) continue;
        const hit = document.elementFromPoint((shown.left + shown.right) / 2, (shown.top + shown.bottom) / 2);
        // The top element there is the line's own, or a sibling laid over it in the same row (a row's button).
        let near = node.parentElement;
        for (let up = 0; up < 3 && near.parentElement && !near.contains(hit); up += 1) near = near.parentElement;
        if (!hit || !near.contains(hit)) continue;
        const partial = shown.top > rect.top + 1 || shown.bottom < rect.bottom - 1 || shown.left > rect.left + 1 || shown.right < rect.right - 1;
        lines.push({ ...shown, partial });
      }
    }
    // Small controls count as lines too: a picture never ends inside a button.
    for (const control of document.querySelectorAll("button, input, select, [role=button], [role=switch]")) {
      const rect = control.getBoundingClientRect();
      if (rect.width < 1 || rect.width > 220 || rect.height > 60 || control.closest("[data-help-ring]")) continue;
      if (!control.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
      const hit = document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2);
      if (!hit || !(control.contains(hit) || hit.contains(control))) continue;
      lines.push({ left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom, partial: false });
    }
    // An edge first moves out past the line (more context), at most `reach`; past that, or past the window, it moves in.
    const out = { ...edges };
    const reach = 140;
    for (let pass = 0; pass < 12; pass += 1) {
      let moved = false;
      for (const line of lines) {
        const across = line.right > out.left && line.left < out.right;
        const down = line.bottom > out.top && line.top < out.bottom;
        if (across && line.top < out.bottom && line.bottom > out.bottom) {
          out.bottom = !line.partial && line.bottom + 3 <= Math.min(limit.bottom, edges.bottom + reach) ? line.bottom + 3 : Math.max(keep.bottom, line.top - 3);
          moved = true;
        }
        if (across && line.top < out.top && line.bottom > out.top) {
          out.top = !line.partial && line.top - 3 >= Math.max(limit.top, edges.top - reach) ? line.top - 3 : Math.min(keep.top, line.bottom + 3);
          moved = true;
        }
        if (down && line.left < out.left && line.right > out.left) {
          out.left = !line.partial && line.left - 3 >= Math.max(limit.left, edges.left - reach) ? line.left - 3 : Math.min(keep.left, line.right + 3);
          moved = true;
        }
        if (down && line.left < out.right && line.right > out.right) {
          out.right = !line.partial && line.right + 3 <= Math.min(limit.right, edges.right + reach) ? line.right + 3 : Math.max(keep.right, line.left - 3);
          moved = true;
        }
      }
      if (!moved) break;
    }
    return out;
  }, { edges: { left, top, right, bottom }, keep: { left: box.x - 24, top: box.y - 24, right: box.x + box.width + 16, bottom: box.y + box.height + 16 },
    limit: { left: Math.max(0, bounds.x), top: 0, right: Math.min(VIEWPORT.width, bounds.x + bounds.width), bottom: VIEWPORT.height } });
  // A frame named by the scene keeps what lies behind it out, but for the points the rings and the number need.
  const marked = [box, also].filter(Boolean);
  const need = {
    left: Math.min(...marked.map(rect => rect.x)) - 18, top: Math.min(...marked.map(rect => rect.y)) - 18,
    right: Math.max(...marked.map(rect => rect.x + rect.width)) + 12, bottom: Math.max(...marked.map(rect => rect.y + rect.height)) + 12,
  };
  const slack = scene.frame ? 1 : Infinity;
  const cut = {
    left: Math.max(0, edges.left, Math.min(bounds.x - slack, need.left)),
    top: Math.max(0, edges.top, Math.min(bounds.y - slack, need.top)),
    right: Math.min(VIEWPORT.width, edges.right, Math.max(bounds.x + bounds.width + slack, need.right)),
    bottom: Math.min(VIEWPORT.height, edges.bottom, Math.max(bounds.y + bounds.height + slack, need.bottom)),
  };
  const clip = { x: Math.floor(cut.left), y: Math.floor(cut.top), width: Math.ceil(cut.right - cut.left), height: Math.ceil(cut.bottom - cut.top) };
  const png = join(work, `${article.id}-${index + 1}-${system}-${language}-${theme}.png`);
  await page.screenshot({ path: png, clip, omitBackground: scene.page === "whiteboard-controls.html" });
  if (await seenAt(target) !== seen) throw new Error("what the picture marks moved while it was taken");
  const webp = png.replace(/png$/, "webp");
  await promisify(execFile)("cwebp", ["-quiet", "-q", "72", "-m", "6", "-resize", String(Math.min(MAX_WIDTH, clip.width * SCALE)), "0", png, "-o", webp]);
  return webp;
}

/** The size and the pixels of a WebP. */
async function pixels(file) {
  const { stdout } = await promisify(execFile)("dwebp", ["-quiet", "-ppm", file, "-o", "-"], { encoding: "buffer", maxBuffer: 64 * 1024 * 1024 });
  const size = /^P6\s+(\d+)\s+(\d+)\s+255\s/.exec(stdout.subarray(0, 40).toString("latin1"));
  return { size: `${size[1]}x${size[2]}`, data: stdout.subarray(size[0].length) };
}

/** Whether nobody would tell two pictures apart: two takes of one screen can differ in the shade of a few edges. */
async function lookTheSame(one, other) {
  const [a, b] = await Promise.all([pixels(one), pixels(other)]);
  if (a.size !== b.size) return false;
  let seen = 0;
  for (let at = 0; at < a.data.length; at += 3) {
    const change = Math.max(Math.abs(a.data[at] - b.data[at]), Math.abs(a.data[at + 1] - b.data[at + 1]), Math.abs(a.data[at + 2] - b.data[at + 2]));
    if (change > 40 && (seen += 1) > 8) return false;
  }
  return true;
}

/** Keeps the picture under `name`. The one that is there stays when the new one looks the same, so Git only shows real changes. */
async function save(taken, name) {
  const out = join(outDir, `${name}.webp`);
  if (!existsSync(out) || !(await lookTheSame(taken, out))) copyFileSync(taken, out);
  return out;
}

const articles = articlesFor(previewSystem("macos"));
/** The systems whose pictures can differ from the ones of macOS, with their articles. */
const others = Object.keys(systemMessages).map(name => ({ name, articles: articlesFor(previewSystem(name)) }));

/** The step of another system with the title of this one, when its picture can differ. */
function twinOf(system, article, index) {
  const twin = system.articles.find(other => other.id === article.id);
  const at = twin?.steps.findIndex(step => step.title === article.steps[index].title) ?? -1;
  return at >= 0 && twin.steps[at].shot && !twin.steps[at].shot.there ? { article: twin, index: at } : undefined;
}

async function run() {
  const only = process.argv.slice(2);
  // The articles that only another system has.
  const own = others.flatMap(({ name, articles: list }) => list.filter(article => !articles.some(({ id }) => id === article.id)).map(article => ({ system: name, article })));
  const all = [...articles.map(article => ({ system: "macos", article })), ...own];
  const unknown = only.filter(id => !all.some(({ article }) => article.id === id));
  if (unknown.length) throw new Error(`no article ${unknown.join(", ")}`);
  try {
    execFileSync("cwebp", ["-version"], { stdio: "ignore" });
  } catch {
    throw new Error("cwebp is missing. Install it with `brew install webp`.");
  }
  const pw = await loadPlaywright();
  if (!pw) throw new Error("Playwright is not available.");
  mkdirSync(outDir, { recursive: true });
  mkdirSync(work, { recursive: true });
  const { server, base } = await serve();
  const browser = await pw.webkit.launch({ executablePath: findWebkit() });
  const jobs = all.filter(({ article }) => !only.length || only.includes(article.id))
    .flatMap(({ system, article }) => article.steps.flatMap((step, index) => step.shot ? [{ article, index, system }] : []));
  const made = new Set();
  const failed = [];
  try {
    // The pages of each language take the next picture of its list, side by side.
    await Promise.all(languages.flatMap(language => Array(PAGES).fill({ language, left: jobs.values() })).map(async ({ language, left }) => {
      for (const { article, index, system } of left) {
        // A busy machine can miss a step, so each picture has three tries.
        for (let attempt = 1; ; attempt += 1) {
          try {
            const pictures = await capture(browser, base, language, article, index, system);
            for (const theme of themes) made.add(await save(pictures[theme], `${shotName(article, index, system)}-${language}-${theme}`));
            for (const twin of system === "macos" ? others : []) {
              const other = twinOf(twin, article, index);
              if (!other) continue;
              const own = await capture(browser, base, language, other.article, other.index, twin.name);
              for (const theme of themes) {
                const name = `${shotName(other.article, other.index, twin.name)}-${language}-${theme}`;
                // The same picture under the same number serves every system: Help then shows the one of macOS.
                if (other.index === index && await lookTheSame(own[theme], pictures[theme])) rmSync(join(outDir, `${name}.webp`), { force: true });
                else made.add(await save(own[theme], name));
              }
            }
            break;
          } catch (error) {
            if (attempt < 3) continue;
            failed.push(`${shotName(article, index)} (${language}): ${String(error?.message ?? error).split("\n")[0]}`);
            break;
          }
        }
      }
    }));
  } finally {
    await browser.close();
    await server.close();
    rmSync(work, { recursive: true, force: true });
  }
  // A picture of a step that no longer has one goes, when every article was captured.
  if (!only.length && !failed.length) {
    for (const file of readdirSync(outDir)) if (!made.has(join(outDir, file))) rmSync(join(outDir, file));
  }
  const bytes = [...made].reduce((sum, file) => sum + statSync(file).size, 0);
  console.log(`capture-help: ${made.size} pictures, ${(bytes / 1024).toFixed(0)} KB`);
  if (failed.length) {
    console.error(`capture-help: ${failed.length} failed\n  ${failed.join("\n  ")}`);
    process.exit(1);
  }
}

run().catch(error => {
  console.error(`capture-help: FAILED\n${error?.stack ?? error}`);
  process.exit(1);
});
