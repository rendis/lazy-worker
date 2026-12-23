import assert from "node:assert/strict";
import { test } from "node:test";
import { previewSystem } from "../bridge/preview/facts.ts";
import { messages } from "../i18n/messages.ts";
import { windowsMessages } from "../i18n/windows.ts";
import { articles, articlesFor } from "./articles.ts";

const windows = previewSystem("windows");
const MAC = /macOS|Keychain|Llavero|Finder|Touch ID|menu bar|barra de menús|System Settings|Ajustes del Sistema|[⌘⌥⌃⇧]/;
/** Messages of what Windows does not offer, so nobody reads them there. */
const NOT_ON_WINDOWS: RegExp[] = [
  // Meetings, and the reason it gives for not being there, which names the Mac it needs.
  /^(meeting|prep|lib|primer|recovery|verifyUnavailable|permVault|homeLocked)/,
  // The permissions that macOS asks for.
  /^(perm(Row|Screen|Admin|Mic|Audio|Notify|Access|Network|Files|Mirror)|onboarding(Keychain|Permissions)|accessibilityRequestFailed)/,
  // The lid, the SSH server that lets another device in, and what opens the screen, the files and the apps of this one.
  /^(caffeinateLid|lidChange|remoteAccess|screen|openScreen|capScreen|appMirror|smoothMirror|useApps|filesDiskWarning|filesPrivacy)/,
  // The account of a Mac, seen from here.
  /^addAccount$/,
  // The exceptions of a capture, which need a signal that Windows does not give.
  /^sharing(Launcher|Boards|HidesIcon)/,
];
/** The messages of the articles of Help that Windows leaves out. */
const help = new Set<string>(JSON.stringify(articlesFor(windows)).match(/"help[A-Z]\w*"/g)!.map(key => key.slice(1, -1)));
const ofAnArticle = new Set<string>(JSON.stringify(articles).match(/"help[A-Z]\w*"/g)!.map(key => key.slice(1, -1)));
const notOnWindows = (key: string): boolean => NOT_ON_WINDOWS.some(rule => rule.test(key)) || (ofAnArticle.has(key) && !help.has(key));

test("no message that Windows shows names something of macOS", () => {
  const found = (["en", "es"] as const).flatMap(language => Object.entries({ ...messages[language], ...windowsMessages[language] })
    .filter(([key, text]) => MAC.test(text) && !notOnWindows(key))
    .map(([key]) => key));
  assert.deepEqual([...new Set(found)], []);
});

test("the Help of Windows has no article, step or link that needs what Windows lacks", () => {
  const shown = articlesFor(windows);
  const ids = new Set<string>(shown.map(article => article.id));
  for (const gone of ["record", "permissions-macos", "apps", "files"]) assert.ok(!ids.has(gone), gone);
  for (const kept of ["windows-limits", "permissions", "terminal"]) assert.ok(ids.has(kept), kept);
  assert.ok(!articlesFor(previewSystem("macos")).some(article => article.id === "windows-limits"));
  for (const article of shown) {
    assert.ok(article.steps.length > 0, article.id);
    for (const language of ["en", "es"] as const) for (const key of JSON.stringify(article).match(/"help[A-Z]\w*"/g)!) {
      const text = { ...messages[language], ...windowsMessages[language] }[key.slice(1, -1) as keyof typeof messages.en];
      for (const [, link] of text.matchAll(/\[\[([a-z-]+)\]\]/g)) assert.ok(ids.has(link), `${key} links to ${link}`);
    }
  }
});
