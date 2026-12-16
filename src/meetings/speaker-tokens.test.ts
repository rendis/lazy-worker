import assert from "node:assert/strict";
import test from "node:test";
import { canonVoice, chipState, speakerWords, splitSpeakers, tokenOf, voiceOfToken } from "./speaker-tokens.ts";

const kinds = (text: string, options = {}) => splitSpeakers(text, options).map(part => (part.kind === "text" ? part.text : `<${part.voice}>`));

test("tokens are speakers wherever they stand, and the text around them is kept", () => {
  assert.deepEqual(kinds("@{v3} revisa los precios; @{you} avisa."), ["<v3>", " revisa los precios; ", "<you>", " avisa."]);
  assert.deepEqual(kinds("sin nadie"), ["sin nadie"]);
  assert.deepEqual(kinds("@{v3}"), ["<v3>"]);
  // A brace that is no token stays text.
  assert.deepEqual(kinds("usa @{ y } o @{} aquí"), ["usa @{ y } o @{} aquí"]);
});

test("a legacy text finds the labels the engine read, whatever the spelling", () => {
  assert.deepEqual(kinds("Person 3 decide; Persona 12 duda y hablante 2 calla.", { legacy: true }), ["<v3>", " decide; ", "<v12>", " duda y ", "<v2>", " calla."]);
  assert.deepEqual(kinds("You send the minutes; Tú revisas.", { legacy: true }), ["<you>", " send the minutes; ", "<you>", " revisas."]);
  // Without `legacy` the labels are only words.
  assert.deepEqual(kinds("Person 3 decide"), ["Person 3 decide"]);
});

test("a legacy label is a whole word with its number", () => {
  assert.deepEqual(kinds("Personal 3 y Person three y Person", { legacy: true }), ["Personal 3 y Person three y Person"]);
  assert.deepEqual(kinds("Person 3a", { legacy: true }), ["Person 3a"]);
  assert.deepEqual(kinds("Youtube, you y Tutú", { legacy: true }), ["Youtube, you y Tutú"]);
});

test("a legacy text finds the names that voices have now, longest first", () => {
  const names = new Map([["v1", "Laura"], ["v2", "Laura Méndez"], ["v3", "Li"]]);
  assert.deepEqual(kinds("Laura Méndez decide y Laura calla; Lisa no.", { legacy: true, names }), ["<v2>", " decide y ", "<v1>", " calla; Lisa no."]);
  assert.deepEqual(kinds("Li duda", { legacy: true, names }), ["<v3>", " duda"]);
});

test("tokens and legacy labels mix, and joining the parts gives the text again", () => {
  const text = "@{v1} y Person 2 hablan con Laura.";
  const parts = splitSpeakers(text, { legacy: true, names: new Map([["v5", "Laura"]]) });
  assert.equal(parts.map(part => (part.kind === "text" ? part.text : part.raw)).join(""), text);
  assert.deepEqual(parts.filter(part => part.kind === "speaker").map(part => part.kind === "speaker" && part.voice), ["v1", "v2", "v5"]);
});

test("a text with the names in place of the speakers", () => {
  const words = speakerWords("@{v3} y @{you}", voice => (voice === "v3" ? "Pedro" : "Tú"));
  assert.equal(words, "Pedro y Tú");
  assert.equal(tokenOf("v3"), "@{v3}");
  assert.equal(voiceOfToken(" @{v3} "), "v3");
  assert.equal(voiceOfToken("@{v3} y"), undefined);
});

test("a chip is confirmed, suggested, in progress, or plainly unnamed", () => {
  const voice = (extra: Partial<Parameters<typeof chipState>[0]>) => chipState({ voice: "v2", named: false, proposed: false, tentative: false, ...extra });
  assert.equal(voice({ named: true }), "confirmed");
  assert.equal(voice({ named: true, tentative: true }), "confirmed", "a name that was given is settled whatever the guess of the speaker");
  assert.equal(voice({ proposed: true }), "suggested");
  assert.equal(voice({ proposed: true, tentative: true }), "suggested");
  assert.equal(voice({ tentative: true }), "progress");
  assert.equal(voice({}), "unnamed");
  assert.equal(voice({ voice: "you", tentative: true }), "confirmed");
});

test("a merged voice shows as the voice it was merged into", () => {
  assert.equal(canonVoice("v4", { v4: "v2", v2: "v1" }), "v1");
  assert.equal(canonVoice("v4", undefined), "v4");
  assert.equal(canonVoice("v1", { v1: "v2", v2: "v1" }).length > 0, true, "a loop ends");
});
