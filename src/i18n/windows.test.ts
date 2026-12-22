import assert from "node:assert/strict";
import { test } from "node:test";
import { messages } from "./messages.ts";
import { windowsMessages } from "./windows.ts";

test("the words of Windows replace real messages, in both languages", () => {
  assert.deepEqual(Object.keys(windowsMessages.en).sort(), Object.keys(windowsMessages.es).sort());
  assert.deepEqual(Object.keys(windowsMessages.en).filter(key => !(key in messages.en)), []);
});

const MAC = /macOS|Keychain|Llavero|Finder|Touch ID|menu bar|barra de menús|System Settings|Ajustes del Sistema|[⌘⌥⌃⇧]/;
/** Messages of what Windows does not offer, so nobody reads them there. */
const NOT_ON_WINDOWS: RegExp[] = [
  // Meetings, and the reason it gives for not being there, which names the Mac it needs.
  /^(meeting|prep|lib|primer|recovery|verifyUnavailable|permVault|homeLocked)/,
  // The permissions that macOS asks for.
  /^(perm(Row|Screen|Admin|Mic|Audio|Notify|Access|Network|Files|Mirror)|onboarding(Keychain|Permissions)|accessibilityRequestFailed)/,
  // The lid, and what lets another device control this one or use its screen, its files and its apps.
  /^(caffeinateLid|lidChange|remoteAccess|screen|openScreen|capScreen|appMirror|smoothMirror|useApps|filesDiskWarning|filesPrivacy)/,
  // The account of a Mac, seen from here.
  /^addAccount$/,
  // Boards, and the exceptions of a capture, which need a signal that Windows does not give.
  /^(sharing(Launcher|Boards|HidesIcon)|wb)/,
  // Help says what is of macOS in each article.
  /^help/,
];

test("no message that Windows shows names something of macOS", () => {
  const found = (["en", "es"] as const).flatMap(language => Object.entries({ ...messages[language], ...windowsMessages[language] })
    .filter(([key, text]) => MAC.test(text) && !NOT_ON_WINDOWS.some(rule => rule.test(key)))
    .map(([key]) => key));
  assert.deepEqual([...new Set(found)], []);
});
