// Refuses a piece of the interface built by hand outside the component library (src/ui/ui.ts).
// A view composes `actionButton`, `recordButton`, `iconButton`, `textLink`, `infoTip`, `confirmCard`, `statusLabel`,
// `powerButton`, `quickStartSwitch`, `copyButton`, `chip`, `countBadge`, `notice`, `emptyState`, `textField`, `selectField`,
// `switchControl`, `segments` and `settingRow`; it never writes their classes on an element of its own. A piece that is
// missing is added to src/ui/ui.ts first.
//
// The pages (index.html, floating.html) write none of these pieces. A page leaves a slot (`data-ui="builder"`, or
// `<template data-ui="window">` for a window), and `mountUi` in src/ui/ui.ts replaces it with the builder's piece, so the
// structure of every piece, windows included (`windowShell`), is written in src/ui/ui.ts only. No class that the library
// owns may appear in a `class` attribute of a page, and no module may write `log-overlay` or `log-window` by hand.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const src = join(root, "src");
/** The modules that own a piece: only they may write its class. */
const OWNERS = new Set(["ui/ui.ts", "ui/dom.ts"]);
/** Every source file under src/, as a path relative to it. */
const sources = (dir = src) => readdirSync(dir, { withFileTypes: true }).flatMap(entry => entry.isDirectory() ? sources(join(dir, entry.name)).map(file => `${entry.name}/${file}`) : [entry.name]);
/** An element opening, whatever its lines: `h("tag", { ... class: "..." })`. */
const cls = name => String.raw`(?<![\w-])(?:${name})(?![\w-])`;
const el = tag => String.raw`\bh\(\s*${tag}\s*,\s*\{[^}]*?class:\s*[\x60"][^\x60"]*`;
/** The classes that only a builder of src/ui/ui.ts writes. A page never holds one: it leaves a slot. */
const OWNED = new Set([
  "log-overlay", "log-window", "access-action", "record-button", "icon-button", "switch", "catalog-switch", "segments", "segment-icons",
  "radio-segments", "segment-indicator", "setting-row", "option-name", "option-text", "option-info", "notice-wash", "power", "catalog-power",
  "route-power", "status", "tool-pills", "tool-pill", "field", "text-link", "confirm-card", "copy-button", "chip", "count-badge", "progress-bar", "empty-state",
  "tip", "help-button", "help-panel", "help-clip", "disclosure-row", "disclosure-link", "permission-warning", "selected-action", "selected-action-surface",
  "choice-card",
]);

/** The classes that only the library may put on an element, and the builder to use instead. */
const PIECES = [
  [new RegExp(el('"button"') + cls("access-action")), "actionButton or recordButton"],
  [new RegExp(el('"button"') + cls("icon-button")), "iconButton"],
  [new RegExp(el('"button"') + cls("text-link")), "textLink"],
  [new RegExp(el('"button"') + cls("power|catalog-power|route-power")), "powerButton"],
  [new RegExp(el('"button"') + cls("chip")), "chip"],
  [new RegExp(el('"label"') + cls("switch|catalog-switch")), "quickStartSwitch"],
  [new RegExp(el('"span"') + cls("option-info")), "infoTip"],
  [new RegExp(el('"span"') + cls("status")), "statusLabel"],
  [new RegExp(el('"span"') + cls("count-badge")), "countBadge"],
  [new RegExp(el('"span"') + cls("progress-bar")), "progressBar"],
  [new RegExp(el('"div"') + cls("confirm-card")), "confirmCard"],
  [/class:\s*[`"][^`"]*\bnotice-wash\b/, "notice"],
  [/class:\s*[`"](empty-state|meetings-empty)\b/, "emptyState"],
  [new RegExp(el('"span"') + cls("switch")), "switchControl"],
  [new RegExp(el('"(input|textarea)"') + cls("field")), "textField"],
  [new RegExp(el('"select"') + cls("field")), "selectField"],
  [new RegExp(el('"div"') + cls("segments")), "segments"],
  [new RegExp(el('"div"') + cls("log-overlay")), "windowShell"],
  [new RegExp(el('"section"') + cls("log-window")), "windowShell"],
  [new RegExp(String.raw`\bh\(\s*(tag|"(div|label|button)")\s*,\s*\{[^}]*?class:\s*[\x60"]setting-row\b`), "settingRow"],
  [/class:\s*[`"]option-text\b/, "settingRow with note"],
  // A group of choices is made whole by `segments`, never filled in afterwards.
  [/\bsegments\(\{[^)]*\bchoices:\s*\[\s*\]/, "segmentsGroup and fillSegments (a list that comes with the data), or the choices of `segments`"],
  // Adding a library class later is the same as building the piece by hand.
  [new RegExp(String.raw`classList\.(add|toggle)\(\s*"(${[...OWNED].join("|")}|meetings-empty|option-text)"`), "the builder of that class"],
  // Any string that sets the classes of an element: a class of the library is never written beside it.
  [new RegExp(String.raw`(?:class:|className\s*\+?=)\s*([\x60"'])(?:(?!\1).)*(?<![\w-])(?:${[...OWNED].join("|")})(?![\w-])`), "the builder of that class (src/ui/ui.ts, or dom.ts for a disclosure)"],
];

/** Classes that were retired. They stay out of every file, markup and styles included. */
const RETIRED = [
  "add-device-button", "onboarding-button", "open-button", "text-button", "accessibility-button", "round-button", "round-action",
  "provider-chip", "device-confirm", "device-pill", "device-pills", "menu-ask-buttons", "menu-yes", "menu-no", "lib-count",
  "install-button-legacy", "copy-confirm", "play-idle", "play-busy", "confirm-inline", "confirmInline", "menu-ask", "meetings-row-ask",
];
const retired = new RegExp(String.raw`(?<![\w-])(${RETIRED.join("|")})(?![\w-])`);

/** A direct write of `hidden`: an assignment, or an attribute call that sets or removes it. */
const HIDDEN_WRITE = /\.hidden\s*=(?!=)|\b(?:toggleAttribute|setAttribute|removeAttribute)\(\s*["']hidden["']/g;

/** Words written beside the code of Boards, once per language: `t("Copy", "Copiar")`, `{ en: "…", es: "…" }`, `lang… ? "…" : "…"`. */
const INLINE_WORDS = /\(en: string, es: string\)|\ben:\s*["'`]|startsWith\("es"\)\s*\?\s*["'`](?!es")/g;

const problems = [];
const lineOf = (text, index) => text.slice(0, index).split("\n").length;

for (const name of sources().sort()) {
  const isTs = name.endsWith(".ts") && !name.endsWith(".test.ts");
  const isCss = name.endsWith(".css");
  if (!isTs && !isCss) continue;
  const text = readFileSync(join(src, name), "utf8");
  if (isTs && !OWNERS.has(name)) {
    for (const [pattern, builder] of PIECES) {
      const found = new RegExp(pattern.source, pattern.flags.replace("g", "") + "g");
      for (const match of text.matchAll(found)) problems.push(`src/${name}:${lineOf(text, match.index)}: build it with ${builder} (src/ui/ui.ts)`);
    }
  }
  // Nothing appears or goes at once: only src/ui/motion.ts writes `hidden`, through setHidden, swap, only, or hideNow.
  if (isTs && name !== "ui/motion.ts") {
    for (const match of text.matchAll(HIDDEN_WRITE)) {
      problems.push(`src/${name}:${lineOf(text, match.index)}: a direct hidden toggle. Fade it with setHidden, swap or only (src/ui/motion.ts); hideNow only where the content already faded`);
    }
  }
  if (isTs && name.startsWith("whiteboard/")) {
    for (const match of text.matchAll(INLINE_WORDS)) {
      problems.push(`src/${name}:${lineOf(text, match.index)}: words belong in src/i18n/messages.ts. Read them with tr("wb…") (src/whiteboard/words.ts)`);
    }
  }
  for (const match of text.matchAll(new RegExp(retired.source, "g"))) {
    problems.push(`src/${name}:${lineOf(text, match.index)}: "${match[1]}" is retired. Use actionButton, textLink, confirmCard, chip or countBadge`);
  }
}

for (const name of readdirSync(root).filter(file => file.endsWith(".html")).sort()) {
  const html = readFileSync(join(root, name), "utf8");
  for (const match of html.matchAll(new RegExp(retired.source, "g"))) {
    problems.push(`${name}:${lineOf(html, match.index)}: "${match[1]}" is retired. Use a slot of src/ui/ui.ts`);
  }
  for (const match of html.matchAll(/\bclass="([^"]*)"/g)) {
    for (const token of match[1].split(/\s+/)) {
      if (OWNED.has(token)) problems.push(`${name}:${lineOf(html, match.index)}: "${token}" belongs to the component library. Leave a slot (data-ui, see mountUi in src/ui/ui.ts)`);
    }
  }
}

if (problems.length > 0) {
  console.error(problems.join("\n"));
  console.error(`check-ui: ${problems.length} pieces built by hand. Use the component library in src/ui/ui.ts.`);
  process.exit(1);
}
console.log("check-ui: ok");
