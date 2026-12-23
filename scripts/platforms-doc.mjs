// Writes docs/platforms.md and the summary of the README from src/help/platforms.ts, the list that Help shows too:
// `npm run docs:platforms`.
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { topics } from "../src/help/articles.ts";
import { cells, efforts, features, missing, onDevice, platforms, shared, waitBetween, waitOf, waits } from "../src/help/platforms.ts";
import { messages } from "../src/i18n/messages.ts";

const words = messages.en;
const cell = (support, wait) => `${cells[support].sign}${support === "todo" && wait ? `<br><sub>${words[waits[wait]]}</sub>` : ""}`;
const named = { macos: "A Mac", windows: "A Windows device", linux: "An Ubuntu device" };

/** What is still to do, with how much work each part is. */
const pending = [
  "| On Windows | Effort | What it takes |",
  "| --- | --- | --- |",
  ...Object.values(missing).map(({ name, takes, effort }) => `| ${words[name]} | ${words[efforts[effort]].split(" ")[0]} | ${words[takes]} |`),
];

/** The part of the README between its two marks. */
export function platformsSummary() {
  return [
    "One device controls and the other is controlled. This is how much of what two devices do together works today:",
    "",
    `| | ${platforms.map(({ label }) => `${label} is controlled`).join(" | ")} |`,
    `| --- |${" :-: |".repeat(platforms.length)}`,
    ...platforms.map(from => `| **${named[from.id]} controls** | ${platforms.map(to => {
      const ready = shared.filter(feature => onDevice(feature, from.id, to.id) === "yes").length;
      return ready ? `${ready} of ${shared.length}` : "Not yet";
    }).join(" | ")} |`),
    "",
    `**What is pending.** ${words.platformPendingText}`,
    "",
    ...pending,
  ].join("\n");
}
const marks = /(<!-- platforms: written by `npm run docs:platforms` -->\n\n)[\s\S]*?(\n\n<!-- \/platforms -->)/;
export const withSummary = readme => readme.replace(marks, (_, open, close) => `${open}${platformsSummary()}${close}`);

export function platformsDocument() {
  const lines = [
    "# What works on each system",
    "",
    "<!-- Written by `npm run docs:platforms` from src/help/platforms.ts. Change that file, not this one. -->",
    "",
    `${words.helpPlatformsSummary} ${words.helpPlatformsTip} The app shows this table in **Help → ${words.helpPlatformsTitle}**.`,
    "",
    Object.values(cells).map(({ sign, label }) => `${sign} ${words[label]}`).join(" · "),
  ];
  for (const topic of topics) {
    const own = features.filter(feature => feature.topic === topic.id);
    if (!own.length) continue;
    lines.push("", `## ${words[topic.title]}`, "",
      `| ${words.platformFeature} | ${platforms.map(platform => platform.label).join(" | ")} |`,
      `| --- |${" :-: |".repeat(platforms.length)}`,
      ...own.map(feature => `| ${words[feature.name]}${feature.note ? `<br><sub>${words[feature.note]}</sub>` : ""} | ${
        platforms.map(platform => cell(feature[platform.id], waitOf(feature))).join(" | ")} |`));
  }
  lines.push("", `## ${words.platformBetweenTitle}`, "", `${words.platformBetweenText} A Windows device opens the connection to the one that controls it, so ${words.platformBetweenDials.split(": ")[1]}`);
  for (const from of platforms) {
    lines.push("", `### ${named[from.id]} controls`, "",
      `| ${words.platformFeature} | ${platforms.map(({ label }) => (label === from.label ? `Another ${label}` : label)).join(" | ")} |`,
      `| --- |${" :-: |".repeat(platforms.length)}`,
      ...shared.map(feature => `| ${words[feature.name]} | ${platforms.map(({ id }) => cell(onDevice(feature, from.id, id), waitBetween(feature, from.id, id))).join(" | ")} |`));
  }
  lines.push("", `## ${words.platformPendingTitle}`, "", words.platformPendingText, "",
    "**Low** is one piece that Windows already offers. **Medium** is several pieces. **High** is a whole part to build and to try on real devices. A feature that says *with* another part comes when that one is done.", "", ...pending);
  lines.push("", "Windows and Ubuntu together have not been tried between two real devices yet: Ubuntu was tried with a stand-in for the Windows one.");
  return `${lines.join("\n")}\n`;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  writeFileSync(new URL("../docs/platforms.md", import.meta.url), platformsDocument());
  const readme = new URL("../README.md", import.meta.url);
  writeFileSync(readme, withSummary(readFileSync(readme, "utf8")));
}
