import assert from "node:assert/strict";
import { test } from "node:test";
import type { AccessLevel, CapabilityId } from "../bridge/desktop";
import { grantedBy, joinNames, levelCount, levelName, sameList, shortcutOf, withCapability, withScreen } from "./level-words.ts";

const offered: CapabilityId[] = ["tools", "awake", "passThrough", "providers", "hub", "applications", "actions", "mailbox", "meetings", "screen", "useApplications"];
// The same list as `Level::recommended()` in capabilities.rs.
const recommended: AccessLevel = { kind: "custom", capabilities: ["tools", "awake", "passThrough", "providers", "hub", "applications", "actions", "mailbox", "screen"] };
const paired: AccessLevel = { kind: "paired" };
const full: AccessLevel = { kind: "full" };
const custom = (...capabilities: CapabilityId[]): AccessLevel => ({ kind: "custom", capabilities });
const t = (key: string): string => ({ permsCount: "{n} of {m} on", permsCustomCount: "Custom · {n} of {m} on", permsAll: "All of them", permsAnd: "and" }[key] ?? key);

test("two capability lists are the same in any order", () => {
  assert.ok(sameList(["tools", "mailbox"], ["mailbox", "tools"]));
  assert.ok(!sameList(["tools"], ["tools", "mailbox"]));
  assert.ok(!sameList(["tools", "awake"], ["tools", "hub"]));
});

test("a level reads as the shortcut that gives the same, and as none when the person changed one permission", () => {
  assert.equal(shortcutOf(paired, recommended), "messages");
  assert.equal(shortcutOf(custom("mailbox"), recommended), "messages");
  assert.equal(shortcutOf(custom(...[...(recommended as { capabilities: CapabilityId[] }).capabilities].reverse()), recommended), "recommended");
  assert.equal(shortcutOf(withCapability(recommended, "meetings", true, offered), recommended), undefined);
  assert.equal(shortcutOf(full, recommended), undefined);
  // Without the list of the app no level claims a name that it cannot check.
  assert.equal(shortcutOf(recommended, undefined), undefined);
});

test("Messages only is never the name of a device that has Files or Terminal", () => {
  assert.equal(shortcutOf(paired, recommended, true), undefined);
  assert.equal(levelName(paired, recommended, true), "levelCustom");
  assert.equal(levelName(paired, recommended), "levelMessages");
  // The recommended one never spoke for those two, so it keeps its name.
  assert.equal(levelName(recommended, recommended, true), "levelRecommended");
  assert.equal(levelName(full, recommended), "levelFull");
});

test("the count leaves out what that device lends to this one", () => {
  assert.equal(levelCount(t as never, recommended, offered, recommended), "8 of 10 on");
  assert.equal(levelCount(t as never, paired, offered, recommended), "1 of 10 on");
  assert.equal(levelCount(t as never, withCapability(recommended, "screen", false, offered), offered, recommended), "Custom · 7 of 10 on");
  assert.equal(levelCount(t as never, full, offered, recommended), "All of them");
});

test("changing one permission of a level that is no list starts from what it gives now", () => {
  assert.deepEqual(withCapability(paired, "awake", true, offered), custom("awake", "hub", "mailbox"));
  assert.deepEqual(withCapability(full, "meetings", false, offered), custom(...offered.filter(id => id !== "meetings")));
  // What this device does not offer is never written.
  assert.deepEqual(grantedBy(custom("screen", "mailbox"), ["mailbox"]), ["mailbox"]);
});

test("using an application takes the list of them, and taking the list ends using them", () => {
  assert.deepEqual(withCapability(paired, "useApplications", true, offered), custom("hub", "applications", "mailbox", "useApplications"));
  assert.deepEqual(withCapability(custom("applications", "useApplications"), "applications", false, offered), custom());
});

test("what that device may offer comes with any permission but the mailbox, and goes with the last one", () => {
  assert.deepEqual(withCapability(custom("tools", "mailbox"), "awake", true, offered), custom("tools", "awake", "hub", "mailbox"));
  assert.deepEqual(withCapability(custom("tools", "hub", "mailbox"), "tools", false, offered), custom("mailbox"));
  assert.equal(shortcutOf(withCapability(custom("tools", "hub", "mailbox"), "tools", false, offered), recommended), "messages");
  // A device that offers no such thing never has it written.
  assert.deepEqual(withCapability(paired, "awake", true, ["awake", "mailbox"]), custom("awake", "mailbox"));
});

test("adding Screen grants nothing else", () => {
  assert.deepEqual(withScreen(paired), custom("mailbox", "screen"));
  assert.deepEqual(withScreen(custom("tools")), custom("tools", "screen"));
  assert.deepEqual(withScreen(full), full);
});

test("the recommended list never holds what reads private things or drives a window", () => {
  const list = (recommended as { capabilities: CapabilityId[] }).capabilities;
  for (const id of ["meetings", "useApplications"] as CapabilityId[]) assert.ok(!list.includes(id), id);
});

test("names join as one phrase", () => {
  assert.equal(joinNames(t as never, ["Kimi"]), "Kimi");
  assert.equal(joinNames(t as never, ["Kimi", "OpenRouter", "Groq"]), "Kimi, OpenRouter and Groq");
});
