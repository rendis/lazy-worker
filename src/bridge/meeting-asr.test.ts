import assert from "node:assert/strict";
import { test } from "node:test";
import { migrateLanguages, spokenPairable } from "./meeting-asr.ts";

test("pairs of every language that the app lists are kept", () => {
  assert.deepEqual(spokenPairable, ["es", "en", "pt", "fr", "de", "it", "nl", "pl", "ja"]);
  for (const a of spokenPairable) for (const b of spokenPairable) {
    const settings = { spokenLanguage: "pair" as const, spokenPair: [a, b] as [string, string] };
    migrateLanguages(settings);
    assert.deepEqual(settings, { spokenLanguage: "pair", spokenPair: [a, b] });
  }
});

test("only an active unsupported pair moves to automatic Spanish and English", () => {
  for (const spokenLanguage of ["es", "en", "pair", "auto"] as const) {
    const settings = { spokenLanguage, spokenPair: ["es", "ca"] as [string, string] };
    migrateLanguages(settings);
    assert.deepEqual(settings, { spokenLanguage: spokenLanguage === "pair" ? "auto" : spokenLanguage, spokenPair: ["es", "en"] });
  }
});
