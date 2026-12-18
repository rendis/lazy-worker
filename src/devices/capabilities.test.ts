import assert from "node:assert/strict";
import { test } from "node:test";
import type { AccessLevel, CapabilityId } from "../bridge/desktop";
import { levelWord, ownerOf, sameList, type OwnerLevels } from "./level-words.ts";

const control: CapabilityId[] = ["tools", "awake", "passThrough", "providers", "hub"];
// What the app offers: the same lists as `Level::recommended()` and `Level::pairing_default()` in capabilities.rs.
const offered: OwnerLevels = {
  recommended: { kind: "custom", capabilities: [...control, "applications", "actions", "mailbox", "screen"] },
  other: { kind: "custom", capabilities: control },
};
const t = (key: string): string => ({
  levelCustomCount: "Custom · {n} of {m}", levelRecommendedCount: "Recommended · {n} of {m}", levelFull: "Full control", levelPaired: "Paired only",
}[key] ?? key);

test("two capability lists are the same in any order", () => {
  assert.ok(sameList(["tools", "mailbox"], ["mailbox", "tools"]));
  assert.ok(!sameList(["tools"], ["tools", "mailbox"]));
  assert.ok(!sameList(["tools", "awake"], ["tools", "hub"]));
});

test("the answer to Is this device yours? is read from the level in force, and Full control answers neither", () => {
  assert.equal(ownerOf(offered.recommended, offered), "mine");
  assert.equal(ownerOf(offered.other, offered), "other");
  const reordered: AccessLevel = { kind: "custom", capabilities: [...(offered.recommended as { capabilities: CapabilityId[] }).capabilities].reverse() };
  assert.equal(ownerOf(reordered, offered), "mine");
  assert.equal(ownerOf({ kind: "full" }, offered), undefined);
  assert.equal(ownerOf({ kind: "paired" }, offered), undefined);
  // One capability more or less is a custom list of the person's own.
  assert.equal(ownerOf({ kind: "custom", capabilities: [...control, "mailbox"] }, offered), undefined);
});

test("only the recommended list is named Recommended; any other list is Custom", () => {
  const list = (offered.recommended as { capabilities: CapabilityId[] }).capabilities;
  assert.equal(levelWord(t as never, offered.recommended, "custom", 11, undefined, list), "Recommended · 9 of 11");
  assert.equal(levelWord(t as never, offered.other, "custom", 11, undefined, list), "Custom · 5 of 11");
  // Without the app's list the word stays Custom, so an older answer never claims a name it cannot check.
  assert.equal(levelWord(t as never, offered.recommended, "custom", 11), "Custom · 9 of 11");
  assert.equal(levelWord(t as never, { kind: "full" }, "full", 11, undefined, list), "Full control");
});

test("the recommended list never holds Files or Terminal, which are no capability of a level", () => {
  const list = (offered.recommended as { capabilities: CapabilityId[] }).capabilities;
  for (const id of ["meetings", "useApplications"] as CapabilityId[]) assert.ok(!list.includes(id), id);
  assert.ok(!list.some(id => (id as string) === "files" || (id as string) === "shell"));
});
