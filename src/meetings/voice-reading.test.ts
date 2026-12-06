import assert from "node:assert/strict";
import { test } from "node:test";
import { advance, heardWords, plain, reachedEnd, readEnough, same, textWords } from "./voice-reading.ts";

const text = textWords("Buenos días a todos. Hoy revisamos el plan de la próxima semana. Primero, la fecha del lanzamiento y quién se encarga de cada parte.");

/** Feeds the windows one after another, as the window of "Tu voz" does. */
const read = (...windows: string[]) => windows.reduce((place, heard) => advance(text, place, heardWords(heard)), 0);

test("words compare without case, accents or punctuation", () => {
  assert.equal(plain("Días,"), "dias");
  assert.equal(plain("«Tú»"), "tu");
  assert.deepEqual(textWords("Hola, mundo. —").map(word => word.shown), ["Hola,", "mundo."]);
});

test("a long word may differ by a letter or be cut while it is heard, a short one must be equal", () => {
  assert.ok(same("lanzamiento", "lanzamientos"));
  assert.ok(same("presupuesto", "presupues"));
  assert.ok(same("revisamos", "revisamo"));
  assert.ok(!same("la", "las"));
  assert.ok(!same("de", "del"));
});

test("the moving window marks each word once and the place only goes forward", () => {
  const first = read("Buenos días a todos");
  assert.equal(first, 4);
  // The next window hears the same words again and the new ones: only the new ones count.
  assert.equal(read("Buenos días a todos", "a todos hoy revisamos el plan"), 8);
  // A window that hears nothing new, or something else, never moves the place back.
  assert.equal(advance(text, 8, heardWords("buenos días")), 8);
  assert.equal(advance(text, 8, heardWords("")), 8);
});

test("a word the model missed is skipped when the next two words confirm the place", () => {
  // "el" was not heard: "plan de" confirms the place.
  assert.equal(read("Buenos días a todos hoy revisamos plan de la"), 10);
  // One stray word far ahead moves nothing.
  assert.equal(read("Buenos días a todos semana"), 4);
  // Two words far ahead move nothing either; three in a row do, so a skipped line or a late start goes on.
  assert.equal(read("Buenos días a todos fecha del"), 4);
  assert.equal(read("la fecha del lanzamiento"), 17);
});

test("the reading ends at the last word, or one before it while the model still hears it", () => {
  const all = read(
    "Buenos días a todos. Hoy revisamos el plan",
    "el plan de la próxima semana. Primero, la fecha",
    "la fecha del lanzamiento y quién se encarga de cada",
  );
  assert.ok(reachedEnd(text, all), `reached ${all} of ${text.length}`);
  assert.ok(!reachedEnd(text, read("Buenos días a todos")));
  assert.ok(readEnough(text, Math.ceil(text.length * 0.6)));
  assert.ok(!readEnough(text, 3));
});
