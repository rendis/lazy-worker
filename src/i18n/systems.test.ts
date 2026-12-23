import assert from "node:assert/strict";
import { test } from "node:test";
import { linuxMessages } from "./linux.ts";
import { messages } from "./messages.ts";
import { pcMessages } from "./pc.ts";
import { windowsMessages } from "./windows.ts";

test("the words of each system replace real messages, in both languages", () => {
  for (const words of [pcMessages, windowsMessages, linuxMessages]) {
    assert.deepEqual(Object.keys(words.en).sort(), Object.keys(words.es).sort());
    assert.deepEqual(Object.keys(words.en).filter(key => !(key in messages.en)), []);
  }
});
