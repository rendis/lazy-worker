// Refuses a piece of the interface built by hand outside the component library (src/ui.ts).
// A view composes `actionButton`, `recordButton`, `iconButton`, `textLink`, `infoTip`, `confirmInline`, `statusLabel`,
// `powerButton`, `quickStartSwitch`, `copyButton`, `chip`, `countBadge`, `notice`, `emptyState`, `textField`, `selectField`,
// `switchControl`, `segments` and `settingRow`; it never writes their classes on an element of its own. A piece that is
// missing is added to src/ui.ts first.
//
// index.html holds the static markup of the page. It is checked too, but it may keep what a builder cannot make before
// the page loads, which is the markup that a view finds by its id and wires at start (and the templates that a view clones):
// `access-action`, `icon-button`, `switch`, `segments`, `setting-row`, `notice-wash`, `power`, `quick-switch` and `status`.
// Every other piece of the library is made by its builder at start (`mountInfoTips`, or a slot that its module replaces), so
// index.html never writes the classes of `text-link`, `option-info`, `confirm-inline`, `copy-button`, `chip` or `count-badge`.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const src = join(root, "src");
/** The modules that own a piece: only they may write its class. */
const OWNERS = new Set(["ui.ts"]);
/** An element opening, whatever its lines: `h("tag", { ... class: "..." })`. */
const cls = name => String.raw`(?<![\w-])(?:${name})(?![\w-])`;
const el = tag => String.raw`\bh\(\s*${tag}\s*,\s*\{[^}]*?class:\s*[\x60"][^\x60"]*`;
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
  [new RegExp(el('"div"') + cls("confirm-inline")), "confirmInline"],
  [/class:\s*[`"][^`"]*\bnotice-wash\b/, "notice"],
  [/class:\s*[`"](empty-state|meetings-empty)\b/, "emptyState"],
  [new RegExp(el('"span"') + cls("switch")), "switchControl"],
  [new RegExp(el('"(input|textarea)"') + cls("field")), "textField"],
  [new RegExp(el('"select"') + cls("field")), "selectField"],
  [new RegExp(el('"div"') + cls("segments")), "segments"],
  [new RegExp(String.raw`\bh\(\s*(tag|"(div|label|button)")\s*,\s*\{[^}]*?class:\s*[\x60"]setting-row\b`), "settingRow"],
  [/class:\s*[`"]option-text\b/, "settingRow with note"],
  // A group of choices is made whole by `segments`, never filled in afterwards.
  [/\bsegments\(\{[^)]*\bchoices:\s*\[\s*\]/, "segmentsGroup and fillSegments (a list that comes with the data), or the choices of `segments`"],
  // Adding a library class later is the same as building the piece by hand.
  [/classList\.(add|toggle)\(\s*"(access-action|record-button|icon-button|notice-wash|empty-state|meetings-empty|setting-row|option-text|switch|field|segments|text-link|option-info|confirm-inline|count-badge|chip|copy-button)"/, "the builder of that class"],
];

/** Classes that were retired. They stay out of every file, markup and styles included. */
const RETIRED = [
  "add-device-button", "onboarding-button", "open-button", "text-button", "accessibility-button", "round-button", "round-action",
  "provider-chip", "device-confirm", "device-pill", "device-pills", "menu-ask-buttons", "menu-yes", "menu-no", "lib-count",
  "install-button-legacy", "copy-confirm", "play-idle", "play-busy",
];
const retired = new RegExp(String.raw`(?<![\w-])(${RETIRED.join("|")})(?![\w-])`);

/** What index.html may not hold: a piece whose builder runs at start. */
const STATIC_BANNED = [
  /class="[^"]*(?<![\w-])(text-link|option-info|confirm-inline|copy-button|count-badge|chip)(?![\w-])/,
];

const problems = [];
const lineOf = (text, index) => text.slice(0, index).split("\n").length;

for (const name of readdirSync(src).sort()) {
  const isTs = name.endsWith(".ts") && !name.endsWith(".test.ts");
  const isCss = name.endsWith(".css");
  if (!isTs && !isCss) continue;
  const text = readFileSync(join(src, name), "utf8");
  if (isTs && !OWNERS.has(name)) {
    for (const [pattern, builder] of PIECES) {
      const found = new RegExp(pattern.source, pattern.flags.replace("g", "") + "g");
      for (const match of text.matchAll(found)) problems.push(`src/${name}:${lineOf(text, match.index)}: build it with ${builder} (src/ui.ts)`);
    }
  }
  for (const match of text.matchAll(new RegExp(retired.source, "g"))) {
    problems.push(`src/${name}:${lineOf(text, match.index)}: "${match[1]}" is retired. Use actionButton, textLink, confirmInline, chip or countBadge`);
  }
}

const html = readFileSync(join(root, "index.html"), "utf8");
for (const match of html.matchAll(new RegExp(retired.source, "g"))) {
  problems.push(`index.html:${lineOf(html, match.index)}: "${match[1]}" is retired. Use access-action (outline for a secondary one)`);
}
for (const pattern of STATIC_BANNED) {
  for (const match of html.matchAll(new RegExp(pattern.source, "g"))) {
    problems.push(`index.html:${lineOf(html, match.index)}: "${match[1]}" is made by its builder at start. Leave a slot (see mountInfoTips)`);
  }
}

if (problems.length > 0) {
  console.error(problems.join("\n"));
  console.error(`check-ui: ${problems.length} pieces built by hand. Use the component library in src/ui.ts.`);
  process.exit(1);
}
console.log("check-ui: ok");
