// Refuses an import that crosses the layers of src/. One folder per feature (home, meetings, devices, ai, awake, settings, help), the shared
// component library in ui, the native bridge (and the types of what it carries) in bridge, the words in i18n, and the frame
// of the panel in app.
//
//   ui, bridge   import ui, bridge and i18n
//   i18n         imports i18n
//   a feature    imports its own folder, ui, bridge and i18n, and app/modules.ts (the registry of the tools)
//   app          imports every layer: it mounts the features
//
// Features never import each other. A piece that two features need goes to ui or bridge.
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";

const src = resolve(fileURLToPath(new URL("..", import.meta.url)), "src");
const SHARED = ["ui", "bridge", "i18n"];
const FEATURES = ["home", "meetings", "devices", "ai", "awake", "settings", "help", "whiteboard"];
const ALLOWED = {
  ui: ["ui", "bridge", "i18n"],
  bridge: ["bridge", "ui", "i18n"],
  i18n: ["i18n"],
  app: [...SHARED, "app", ...FEATURES],
  ...Object.fromEntries(FEATURES.map(feature => [feature, [feature, ...SHARED]])),
};
/** The one file of app that a feature may import. */
const REGISTRY = "app/modules.ts";

const files = (dir = src) => readdirSync(dir, { withFileTypes: true }).flatMap(entry => {
  const path = join(dir, entry.name);
  return entry.isDirectory() ? (entry.name === "assets" ? [] : files(path)) : /\.(ts|css)$/.test(entry.name) ? [path] : [];
});
const SPECIFIER = /(?:\bfrom\s*|\bimport\s*\(?\s*|@import\s*|import\.meta\.glob(?:<[^>]*>)?\(\s*)["'](\.{1,2}\/[^"']+)["']/g;

const problems = [];
for (const file of files().sort()) {
  const from = relative(src, file).split(sep).join("/");
  const layer = from.split("/")[0];
  if (!(layer in ALLOWED)) { problems.push(`src/${from}: sits outside the layers (${Object.keys(ALLOWED).join(", ")})`); continue; }
  const text = readFileSync(file, "utf8");
  for (const match of text.matchAll(SPECIFIER)) {
    const target = relative(src, resolve(dirname(file), match[1])).split(sep).join("/");
    const to = target.split("/")[0];
    if (to === "assets" || to === "..") continue;
    const line = text.slice(0, match.index).split("\n").length;
    if (!(to in ALLOWED)) { problems.push(`src/${from}:${line}: imports ${match[1]}, which is outside the layers`); continue; }
    if (ALLOWED[layer].includes(to)) continue;
    if (FEATURES.includes(layer) && target.replace(/\.ts$/, "") === REGISTRY.replace(/\.ts$/, "")) continue;
    problems.push(`src/${from}:${line}: ${layer} imports ${to} (${match[1]}). ${FEATURES.includes(layer) ? "A feature imports only ui, bridge, i18n, its own folder and app/modules" : `${layer} may import ${ALLOWED[layer].join(", ")}`}. Move the shared piece to ui or bridge.`);
  }
}

if (problems.length > 0) {
  console.error(problems.join("\n"));
  console.error(`check-layers: ${problems.length} imports cross the layers of src/.`);
  process.exit(1);
}
console.log("check-layers: ok");
