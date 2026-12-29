#!/usr/bin/env node
// Builds the static landing page into _site/ by combining site/ with the
// shared screenshots, Miga clips, and app icon already stored in the repo.
//
// Usage:
//   npm run site:build    # assemble _site/
//   npm run site:preview  # assemble _site/ and serve locally

import { createServer } from "node:http";
import { copyFileSync, cpSync, createReadStream, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { platformsSection } from "./site-platforms.mjs";

const root = resolve(fileURLToPath(new URL("..", import.meta.url)));
const siteSrc = join(root, "site");
const out = join(root, "_site");
const SITE_URL = "https://rendis.github.io/lazy-worker/";

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".webp": "image/webp",
  ".mp4": "video/mp4",
  ".ico": "image/x-icon",
};

function build() {
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  cpSync(siteSrc, out, { recursive: true });
  writeFileSync(join(out, ".nojekyll"), "");

  // One-URL sitemap for Search Console. No robots.txt: crawlers only read it at the
  // domain root (rendis.github.io), never under a project path.
  const lastmod = new Date().toISOString().slice(0, 10);
  writeFileSync(
    join(out, "sitemap.xml"),
    `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n  <url>\n    <loc>${SITE_URL}</loc>\n    <lastmod>${lastmod}</lastmod>\n  </url>\n</urlset>\n`,
  );

  // Public downloads follow the published channel. Local previews use the working version.
  const version = process.env.SITE_VERSION ?? JSON.parse(readFileSync(join(root, "package.json"), "utf8")).version;
  const indexPath = join(out, "index.html");
  if (existsSync(indexPath) && version) {
    const html = readFileSync(indexPath, "utf8").replaceAll("{{VERSION}}", `v${version}`).replace("{{SYSTEMS}}", () => platformsSection());
    writeFileSync(indexPath, html, "utf8");
  }

  const assets = join(out, "assets");
  const screensOut = join(assets, "screens");
  const clipsOut = join(assets, "clips");
  mkdirSync(screensOut, { recursive: true });
  mkdirSync(clipsOut, { recursive: true });

  const screensSrc = join(root, "docs", "images", "screens");
  if (existsSync(screensSrc)) {
    for (const file of readdirSync(screensSrc)) {
      if (file.endsWith(".png") || file.endsWith(".jpg") || file.endsWith(".webp")) {
        copyFileSync(join(screensSrc, file), join(screensOut, file));
      }
    }
  }

  const clipsSrc = join(root, "src", "assets", "clips");
  if (existsSync(clipsSrc)) {
    for (const file of readdirSync(clipsSrc)) {
      if (file.endsWith(".mp4") || file.endsWith(".jpg") || file.endsWith(".webp")) {
        copyFileSync(join(clipsSrc, file), join(clipsOut, file));
      }
    }
  }

  const hero = join(root, "docs", "images", "hero.jpg");
  if (existsSync(hero)) copyFileSync(hero, join(assets, "hero.jpg"));

  const icon = join(root, "src-tauri", "icons", "icon.png");
  if (existsSync(icon)) copyFileSync(icon, join(assets, "icon.png"));

  console.log(`site: built ${out}`);
}

function serve(port) {
  const server = createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://127.0.0.1");
    let rel = decodeURIComponent(url.pathname);
    if (rel === "/" || rel === "") rel = "/index.html";
    const target = resolve(out, rel.slice(1));
    if (!target.startsWith(out) || !existsSync(target) || !statSync(target).isFile()) {
      res.writeHead(404, { "content-type": "text/plain; charset=utf-8" }).end("Not found");
      return;
    }
    const stat = statSync(target);
    const type = MIME[extname(target)] ?? "application/octet-stream";

    // Support Range requests so Safari/Chrome can seek MP4 clips cleanly.
    const range = req.headers.range;
    if (range && extname(target) === ".mp4") {
      const match = /bytes=(\d*)-(\d*)/.exec(range);
      if (match) {
        const start = match[1] ? Number.parseInt(match[1], 10) : 0;
        const end = match[2] ? Math.min(Number.parseInt(match[2], 10), stat.size - 1) : stat.size - 1;
        if (start <= end && start < stat.size) {
          res.writeHead(206, {
            "content-type": type,
            "content-range": `bytes ${start}-${end}/${stat.size}`,
            "accept-ranges": "bytes",
            "content-length": String(end - start + 1),
          });
          createReadStream(target, { start, end }).pipe(res);
          return;
        }
      }
    }

    res.writeHead(200, {
      "content-type": type,
      "accept-ranges": "bytes",
      "content-length": String(stat.size),
    });
    createReadStream(target).pipe(res);
  });

  server.listen(port, "127.0.0.1", () => {
    const bound = server.address().port;
    console.log(`site: preview at http://127.0.0.1:${bound}/`);
  });
}

build();
if (process.argv.includes("--serve")) {
  const idx = process.argv.indexOf("--port");
  const port = idx >= 0 ? Number.parseInt(process.argv[idx + 1] ?? "4173", 10) : 4173;
  serve(Number.isFinite(port) ? port : 4173);
}
