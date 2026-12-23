import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import type { JSONContent } from "@tiptap/core";
import type { LiveSummary } from "../bridge/meeting-types.ts";
import { centerOf, fromSummary, joinParts, saysTheSame, splitParts, topicNames } from "./summary-blocks.ts";
import { assemble, disassemble, type Titles } from "./summary-doc.ts";

const titles: Titles = { overview: "Overview", topic: "Topic", byPerson: "By person", absent: "Absent", sections: { decisions: "Decisions", questions: "Questions", keyPoints: "Key points" }, rows: {} };
const none = new Map<string, string>();
// The exports read the same file (`src-tauri/src/meetings/summary/decided.rs`), so the document and a copy say the same.
const fixture = JSON.parse(readFileSync(new URL("./summary-decided.fixture.json", import.meta.url), "utf8")) as { summary: LiveSummary; box: { kind: string; text: string; owner: string | null; people: string[] }[] };
const words = (block: JSONContent): string => block.text ?? (block.type === "mention" ? `@{${block.attrs?.voice}}` : (block.content ?? []).map(words).join(""));
const ROW: Record<string, string> = { decisions: "decision", blockers: "blocker", questions: "question", team: "point" };

test("every agreement, blocker and open question is in the box once, with who sees to it", () => {
  const { box } = splitParts(fromSummary(fixture.summary, titles, none).blocks);
  const items = (box[0].content ?? []).flatMap(row => (row.content?.[0].content ?? []).map(item => ({
    kind: ROW[row.attrs?.row as string], text: words(item.content![0]), owner: (item.content![0].attrs?.owner as string | undefined) ?? null, people: (item.attrs?.people as string[] | undefined) ?? [],
  })));
  assert.deepEqual(items, fixture.box);
});

test("the detail by topic has only plain points, and a person's card only what no task or box says", () => {
  const { topics, people, lead } = splitParts(fromSummary(fixture.summary, titles, none).blocks);
  assert.deepEqual(topicNames(topics, voice => voice), ["Station"]);
  assert.deepEqual(topics.map(words), ["Station", "The locks close well."]);
  assert.deepEqual(people.map(person => [person.attrs?.person, (person.content ?? []).map(row => row.attrs?.row)]), [["@{v1}", ["done"]], ["@{you}", ["waiting"]]]);
  assert.deepEqual(lead.map(words), ["The season opened early."]);
});

test("the parts come back the same after the vault kept them", () => {
  const { layout, blocks } = fromSummary(fixture.summary, titles, none);
  const back = disassemble(assemble(layout, blocks, titles, voice => voice), titles);
  assert.equal(back.layout, 2);
  const before = splitParts(blocks);
  const after = splitParts(back.blocks);
  for (const part of ["lead", "people", "box", "topics"] as const) assert.deepEqual(after[part].map(words), before[part].map(words), part);
  const boxItem = (parts: ReturnType<typeof splitParts>) => parts.box[0].content?.[0].content?.[0].content?.[0].content?.[0].attrs?.owner;
  assert.equal(boxItem(after), "@{you}", "who sees to an agreement is kept");
  assert.deepEqual(joinParts(after, titles).map(words), joinParts(before, titles).map(words));
});

test("nothing that the person wrote is lost, wherever they wrote it", () => {
  const text = (value: string): JSONContent => ({ type: "paragraph", content: [{ type: "text", text: value }] });
  const { blocks } = fromSummary(fixture.summary, titles, none);
  const parts = splitParts([text("first"), ...blocks, text("last")]);
  assert.equal(words(parts.lead[0]), "first");
  assert.equal(words(parts.topics.at(-1)!), "last");
  // A document of before pointed at an agreement of the box with a line that had no words of its own.
  const old = splitParts([{ type: "personBlock", attrs: { person: "@{v1}" }, content: [{ type: "summaryRow", attrs: { row: "done" }, content: [{ type: "bulletList", content: [{ type: "listItem", content: [text("did"), { type: "paragraph", attrs: { note: "outcome-ref", ref: "a" } }] }] }] }] }]);
  assert.equal(JSON.stringify(old).includes("outcome-ref"), false);
  // An editor that was left empty adds nothing.
  assert.deepEqual(joinParts({ lead: [{ type: "paragraph" }], people: [], box: [], topics: [] }, titles), []);
});

test("a client's requests show even when a task answers them", () => {
  const summary = { ...fixture.summary, byPerson: [{ person: "@{v1}", items: [{ kind: "asks", text: "The weekly report.", sources: [1], unsourced: false, people: [], boxed: true }] }] } as unknown as LiveSummary;
  assert.equal(splitParts(fromSummary(summary, titles, none).blocks).people.length, 0);
  assert.equal(splitParts(fromSummary(summary, titles, none, true).blocks).people.length, 1);
});

test("the type of the meeting says what comes first, and any other type is by person", () => {
  assert.deepEqual(["daily", "one-to-one", "client", "x-custom", null, "planning", "refinement", "interview"].map(centerOf), ["people", "people", "people", "people", "people", "box", "box", "topics"]);
});

test("two sentences are one when they share a line and most words, never by the words of another subject", () => {
  const said = (text: string, ...sources: number[]) => ({ text, sources });
  assert.ok(saysTheSame(said("Close the plan.", 1), said("close  the plan", 9)));
  assert.ok(saysTheSame(said("El GPS no alcanza el mapa.", 2), said("El GPS no alcanza el mapa, aunque las bicis responden.", 2, 3)));
  assert.ok(!saysTheSame(said("El GPS no alcanza el mapa.", 2), said("El GPS no alcanza el mapa de rutas.", 7)), "no line in common");
  assert.ok(!saysTheSame(said("Suben los precios.", 2), said("Falta el contrato.", 2)), "another subject");
});
