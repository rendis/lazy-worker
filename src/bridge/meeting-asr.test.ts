import assert from "node:assert/strict";
import { test } from "node:test";
import { speechModels } from "./meeting-asr.ts";

test("Whisper never needs a second engine", () => {
  for (const spokenLanguage of ["auto", "pair", "es", "en"] as const) {
    assert.deepEqual(speechModels({ transcriptionEngine: "whisper", spokenLanguage }), ["transcription"]);
  }
});

test("Cohere needs the language detector only for automatic and paired languages", () => {
  for (const spokenLanguage of ["es", "en"] as const) {
    assert.deepEqual(speechModels({ transcriptionEngine: "cohereNano", spokenLanguage }), ["cohereNano"]);
  }
  for (const spokenLanguage of ["auto", "pair"] as const) {
    assert.deepEqual(speechModels({ transcriptionEngine: "cohereNano", spokenLanguage }), ["cohereNano", "transcription"]);
  }
});
