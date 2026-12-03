import assert from "node:assert/strict";
import { test } from "node:test";
import { joinText, paragraphsOf, type Line } from "./transcript-paragraphs.ts";

const line = (id: number, startMs: number, text: string, speaker: string | null = "you", length = 1000): Line => ({ id, startMs, endMs: startMs + length, speaker, text });
const shown = (lines: Line[]) => paragraphsOf(lines).map(p => p.texts.join(""));

test("a speaker change starts a paragraph", () => {
  const out = paragraphsOf([line(1, 0, "Hola a todos."), line(2, 1500, "Buenas.", "v1"), line(3, 3000, "Empezamos.", "v1")]);
  assert.deepEqual(out.map(p => [p.speaker, p.segments.map(s => s.id)]), [["you", [1]], ["v1", [2, 3]]]);
});

test("a long pause starts a paragraph, a short one does not", () => {
  assert.equal(paragraphsOf([line(1, 0, "Primera idea."), line(2, 3000, "Sigue aquí.")]).length, 1);
  assert.equal(paragraphsOf([line(1, 0, "Primera idea."), line(2, 9000, "Otra idea distinta.")]).length, 2);
});

test("a short fragment after a pause joins the open paragraph", () => {
  assert.deepEqual(shown([line(1, 0, "Lo dejamos así"), line(2, 9000, "sí.")]), ["Lo dejamos así sí."]);
});

test("lines join with spacing that respects punctuation", () => {
  assert.deepEqual(shown([line(1, 0, "Dijo que sí"), line(2, 1000, ", pero luego"), line(3, 2000, "(quizá) no.")]), ["Dijo que sí, pero luego (quizá) no."]);
  assert.equal(joinText("¿", "Qué tal?"), "Qué tal?");
});

test("a capital follows a sentence end only when the model gave a lowercase", () => {
  assert.equal(joinText("Eso es todo.", "entonces sigo"), " Entonces sigo");
  assert.equal(joinText("Eso es todo.", "Entonces"), " Entonces");
  assert.equal(joinText("Eso es todo,", "entonces sigo"), " entonces sigo");
  assert.equal(joinText("¿Listo?", "¿sí?"), " ¿Sí?");
});

test("a stream of one word per line is one paragraph", () => {
  const stream = "esto es una frase que llega palabra por palabra".split(" ").map((word, index) => line(index + 1, index * 400, word, "v2", 300));
  const out = paragraphsOf(stream);
  assert.equal(out.length, 1);
  assert.equal(out[0].texts.join(""), "esto es una frase que llega palabra por palabra");
  assert.deepEqual(out[0].segments.map(s => s.id), [1, 2, 3, 4, 5, 6, 7, 8, 9]);
});

test("empty lines are skipped and order follows the clock", () => {
  assert.deepEqual(shown([line(2, 1000, "mundo"), line(1, 0, "hola"), line(3, 2000, "  ")]), ["hola mundo"]);
});

test("a phrase keeps its paragraph and its line while it goes from provisional to final to formatted", () => {
  const before = line(1, 0, "Hola a todos.", "v1");
  // Provisional: a line with a slot of its own, after the line that was already final.
  const partial: Line = { ...line(-1, 2000, "empezamos con el", "v1"), slot: -1 };
  let out = paragraphsOf([before, partial]);
  assert.equal(out.length, 1);
  assert.deepEqual(out[0].segments.map(s => s.slot ?? s.id), [1, -1]);
  // A phrase of another speaker starts a paragraph whose key is the slot of its provisional line.
  const first: Line = { ...line(-2, 6000, "mm", "v2"), slot: -2 };
  out = paragraphsOf([before, partial, first]);
  assert.deepEqual(out.map(p => p.key), [1, -2]);
  // The final line takes the slot: the same paragraph key, the same line place, new text and a new id.
  const final: Line = { ...line(7, 6100, "Mmm, sí.", "v2"), slot: -2 };
  out = paragraphsOf([before, final]);
  assert.deepEqual(out.map(p => p.key), [1, -2]);
  assert.deepEqual(out[1].segments.map(s => s.slot ?? s.id), [-2]);
  // Formatting only changes the text: the key and the place stay.
  assert.equal(paragraphsOf([before, { ...final, text: "Mm, sí." }])[1].key, -2);
});

test("a provisional line is part of the paragraph of its speaker and never starts one by itself after a short pause", () => {
  const out = paragraphsOf([line(1, 0, "Lo dejamos así.", "you"), { ...line(-1, 3500, "y luego vemos", "you"), slot: -1 }]);
  assert.equal(out.length, 1);
  assert.equal(out[0].texts.join(""), "Lo dejamos así. Y luego vemos");
});
