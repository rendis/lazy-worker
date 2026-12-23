// Writes docs/platforms.md from src/help/platforms.ts, the list that Help shows too: `npm run docs:platforms`.
import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { topics } from "../src/help/articles.ts";
import { cells, features, onDevice, platforms, shared } from "../src/help/platforms.ts";
import { messages } from "../src/i18n/messages.ts";

const words = messages.en;

export function platformsDocument() {
  const lines = [
    "# What works on each system",
    "",
    "<!-- Written by `npm run docs:platforms` from src/help/platforms.ts. Change that file, not this one. -->",
    "",
    `${words.helpPlatformsSummary} ${words.helpPlatformsTip} The app shows this table in **Help → ${words.helpPlatformsTitle}**.`,
    "",
    Object.values(cells).map(cell => `${cell.sign} ${words[cell.label]}`).join(" · "),
  ];
  for (const topic of topics) {
    const own = features.filter(feature => feature.topic === topic.id);
    if (!own.length) continue;
    lines.push("", `## ${words[topic.title]}`, "",
      `| ${words.platformFeature} | ${platforms.map(platform => platform.label).join(" | ")} |`,
      `| --- |${" :-: |".repeat(platforms.length)}`,
      ...own.map(feature => `| ${words[feature.name]}${feature.note ? `<br><sub>${words[feature.note]}</sub>` : ""} | ${
        platforms.map(platform => cells[feature[platform.id]].sign).join(" | ")} |`));
  }
  lines.push("", `## ${words.platformBetweenTitle}`, "", `${words.platformBetweenText} A Windows device opens the connection to the one that controls it, so ${words.platformBetweenDials.split(": ")[1]}`);
  for (const from of platforms) {
    lines.push("", `### ${{ macos: "A Mac", windows: "A Windows device", linux: "An Ubuntu device" }[from.id]} controls`, "",
      `| ${words.platformFeature} | ${platforms.map(({ label }) => (label === from.label ? `Another ${label}` : label)).join(" | ")} |`,
      `| --- |${" :-: |".repeat(platforms.length)}`,
      ...shared.map(feature => `| ${words[feature.name]} | ${platforms.map(({ id }) => cells[onDevice(feature, from.id, id)].sign).join(" | ")} |`));
  }
  lines.push("", "Windows and Ubuntu together have not been tried between two real devices yet: Ubuntu was tried with a stand-in for the Windows one.");
  return `${lines.join("\n")}\n`;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  writeFileSync(new URL("../docs/platforms.md", import.meta.url), platformsDocument());
}
