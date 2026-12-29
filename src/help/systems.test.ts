import assert from "node:assert/strict";
import { test } from "node:test";
import { previewSystem } from "../bridge/preview/facts.ts";
import { messages, type Language } from "../i18n/messages.ts";
import { systemMessages } from "../i18n/systems.ts";
import { articles, articlesFor } from "./articles.ts";

const MAC = /macOS|Keychain|Llavero|Finder|Touch ID|menu bar|barra de menús|System Settings|Ajustes del Sistema|Screen Recording|Grabación de pantalla|AirDrop|iCloud|[⌘⌥⌃⇧]/;
/** Messages of what Windows does not offer, so nobody reads them there. */
const NOT_ON_WINDOWS: RegExp[] = [
  // Meetings, and the reason it gives for not being there, which names the Mac it needs.
  /^(meeting|live|jobs|pictures|prep|primer|recovery)/,
  // The permissions that macOS asks for.
  /^(perm(Row|Screen|Admin|Mic|Audio|Notify|Access|Network|Files|Mirror)|onboarding(Keychain|Permissions)|accessibilityRequestFailed)/,
  // The lid, and what lets another device control this one or use its screen and its apps, and the folders that macOS closes.
  /^(caffeinateLid|lidChange|remoteAccess|screen|openScreen|capScreen|appMirror|smoothMirror|oldDisplays|useApps|files(DiskWarning|Privacy|Home|Place))/,
  // The exceptions of a capture, which need a signal that Windows does not give.
  /^sharing(Launcher|Boards|HidesIcon)/,
];
/** Messages of what Linux does not offer. */
const NOT_ON_LINUX: RegExp[] = [
  // The folders of a Mac that is controlled from here.
  /^(helpFilesTrouble1|filesPlaceICloud)$/,
  // The radio of a Mac, which its own services share, and the displays that a Mac keeps.
  /^(smoothMirror|oldDisplays)/,
  // The permissions that only macOS asks for, and what it needs for Meetings.
  /^(permRowScreen$|permRow(SystemAudio|LocalNetwork|Files)Why|perm(Mic|Audio|Notify|Network|Files)|onboardingPermissions|filesPrivacy(Ahead|Title|Ask)|screenGuideOpen|meetingsReasonSystem)/,
  // What a capture does not show, which needs a signal of the system.
  /^sharing/,
  // The account of a Mac, seen from here.
  /^addAccount$/,
];
const systems = [{ name: "windows", leavesOut: NOT_ON_WINDOWS }, { name: "linux", leavesOut: NOT_ON_LINUX }] as const;
const wordsOf = (name: "windows" | "linux", language: Language): Record<string, string> => ({ ...messages[language], ...systemMessages[name][language] });
const keysOf = (shown: unknown): string[] => (JSON.stringify(shown).match(/"help[A-Z]\w*"/g) ?? []).map(key => key.slice(1, -1));
const ofAnArticle = new Set(keysOf(articles));

for (const { name, leavesOut } of systems) {
  const shown = articlesFor(previewSystem(name));
  /** The messages of the articles of Help that this system leaves out. */
  const help = new Set(keysOf(shown));

  test(`no message that ${name} shows names something of macOS`, () => {
    const seen = (key: string): boolean => !leavesOut.some(rule => rule.test(key)) && (!ofAnArticle.has(key) || help.has(key));
    const found = (["en", "es"] as const).flatMap(language => Object.entries(wordsOf(name, language))
      .filter(([key, text]) => MAC.test(text) && seen(key))
      .map(([key]) => key));
    assert.deepEqual([...new Set(found)], []);
  });

  test(`the Help of ${name} has no step and no link that needs what it lacks`, () => {
    const ids = new Set<string>(shown.map(article => article.id));
    for (const article of shown) {
      assert.ok(article.steps.length > 0 || article.table, article.id);
      for (const language of ["en", "es"] as const) for (const key of keysOf(article)) {
        for (const [, link] of wordsOf(name, language)[key].matchAll(/\[\[([a-z-]+)\]\]/g)) assert.ok(ids.has(link), `${key} links to ${link}`);
      }
    }
  });
}

test("each system has the articles that are only its own", () => {
  const ids = (name: "macos" | "windows" | "linux"): string[] => articlesFor(previewSystem(name)).map(article => article.id);
  for (const gone of ["record", "permissions-macos", "apps", "files"]) assert.ok(!ids("windows").includes(gone), gone);
  for (const own of ["windows-limits", "windows-use"]) {
    assert.ok(ids("windows").includes(own), own);
    for (const name of ["macos", "linux"] as const) assert.ok(!ids(name).includes(own), name);
  }
  assert.deepEqual((["macos", "windows", "linux"] as const).filter(name => ids(name).includes("linux-use")), ["linux"]);
  for (const name of ["macos", "windows", "linux"] as const) for (const kept of ["platforms", "permissions", "terminal", "control-windows"]) assert.ok(ids(name).includes(kept), `${name} ${kept}`);
  assert.ok(!ids("linux").includes("permissions-macos"));
});
