import assert from "node:assert/strict";
import { test } from "node:test";
import { messages } from "./messages.ts";

const en = messages.en as Record<string, string>;
const es = messages.es as Record<string, string>;

test("every message key exists in English and Spanish", () => {
  assert.deepEqual(Object.keys(en).filter((k) => !(k in es)), [], "missing in Spanish");
  assert.deepEqual(Object.keys(es).filter((k) => !(k in en)), [], "missing in English");
});

test("Meetings sentences are translated, not copied from English", () => {
  const same = Object.keys(en).filter(
    (k) => /^(meeting|live|doc|float|voice|intel)/i.test(k) && en[k] === es[k] && /\s/.test(en[k]) && /[a-z]{4}/i.test(en[k].replace(/\{[^}]*\}/g, "")),
  );
  assert.deepEqual(same, []);
});
