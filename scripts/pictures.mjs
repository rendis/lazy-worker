#!/usr/bin/env node
// Takes the pictures of the README, the site and Help again, and remembers the code that they show.
//
//   npm run pictures            takes every picture; Git then shows the ones that changed, to look at them
//   npm run pictures -- check   says whether they show the code of now, without taking any
//
// `docs/images/pictures.txt` holds the name of that code. A release compares it at the start and stops when the interface changed
// after the pictures, so taking them is part of the change of the interface and never of the release.

import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { sourceKey, workingTree } from "./source-state.mjs";

const root = path.resolve(import.meta.dirname, "..");
const file = "docs/images/pictures.txt";
const folders = ["docs/images/screens", "src/assets/help"];

/** What a picture can show: the pages, their code and the scripts that take them. What's new is in none. */
const shows = name => (/^(src|public)\//.test(name) || /^[^/]+\.html$|^vite\.config\./.test(name)
  || /^scripts\/(capture-(shots|help)|picture-clock|test-ui-boards)\.mjs$/.test(name))
  && !name.startsWith("src/assets/help/") && !/\.test\.ts$/.test(name) && name !== "src/app/changelog.ts";

/** Whether the pictures of `tree` show the code of `tree`. */
export function picturesAreCurrent(from, tree = "HEAD") {
  const held = execFileSync("git", ["ls-tree", tree, file], { cwd: from, encoding: "utf8" }).trim()
    && execFileSync("git", ["show", `${tree}:${file}`], { cwd: from, encoding: "utf8" }).trim();
  return held === sourceKey(from, tree, shows);
}

const npm = name => new Promise((resolve, reject) => {
  const child = spawn("npm", ["run", "--silent", name], { cwd: root, stdio: ["ignore", "ignore", "inherit"] });
  child.on("error", reject);
  child.on("exit", code => (code ? reject(new Error(`\`npm run ${name}\` failed.`)) : resolve()));
});

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  if (process.argv[2] === "check") {
    const current = picturesAreCurrent(root, workingTree(root));
    console.log(current ? "The pictures show the interface of now." : "The interface changed after the pictures. Run `npm run pictures`.");
    process.exit(current ? 0 : 1);
  }
  const key = sourceKey(root, workingTree(root), shows);
  // Help builds pages of its own, so its pictures do not wait for the ones of the README and the site.
  await Promise.all([npm("build").then(() => npm("shots")), npm("help:shots")]);
  if (sourceKey(root, workingTree(root), shows) !== key) throw new Error("the interface changed while the pictures were taken. Run it again.");
  fs.writeFileSync(path.join(root, file), `${key}\n`);
  const changed = execFileSync("git", ["status", "--short", "--", ...folders], { cwd: root, encoding: "utf8" }).trimEnd();
  console.log(changed ? `These pictures changed. Look at them:\n${changed}` : "No picture changed.");
}
