import assert from "node:assert/strict";
import { test } from "node:test";
import { messages } from "./messages.ts";
import { windowsMessages } from "./windows.ts";

test("the words of Windows replace real messages, in both languages", () => {
  assert.deepEqual(Object.keys(windowsMessages.en).sort(), Object.keys(windowsMessages.es).sort());
  assert.deepEqual(Object.keys(windowsMessages.en).filter(key => !(key in messages.en)), []);
});
