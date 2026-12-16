import assert from "node:assert/strict";
import test from "node:test";
import { getSchema, Node, type JSONContent } from "@tiptap/core";
import StarterKit from "@tiptap/starter-kit";
import { assemble, disassemble, type Titles } from "./summary-doc.ts";

// The last published release (v1.0.0-beta.43, `src/meetings/meeting-editor.ts` lines 100-115, 150-165) reads a saved summary
// with this schema (no heading, no mention) and finds three sections by the order of the headings of the raw JSON.
const Source = Node.create({ name: "source", group: "inline", inline: true, atom: true, addAttributes: () => ({ ids: { default: [] }, unsourced: { default: false } }) });
const oldSchema = getSchema([StarterKit.configure({ heading: false, blockquote: false, codeBlock: false, code: false, horizontalRule: false, orderedList: false, strike: false, underline: false, link: { openOnClick: false } }), Source]);
const SECTIONS = ["decisions", "questions", "keyPoints"] as const;

function oldDisassemble(saved: string): Record<(typeof SECTIONS)[number], JSONContent[]> {
  const sections: Record<(typeof SECTIONS)[number], JSONContent[]> = { decisions: [], questions: [], keyPoints: [] };
  let at = -1;
  for (const node of (JSON.parse(saved) as JSONContent).content ?? []) {
    if (node.type === "heading") at += 1;
    else if (at >= 0 && at < SECTIONS.length) sections[SECTIONS[at]].push(node);
  }
  return sections;
}

const textOf = (node: JSONContent): string => node.text ?? (node.content ?? []).map(textOf).join("");

const titles: Titles = { overview: "Overview", topic: "Topic", sections: { decisions: "Decisions", questions: "Questions", keyPoints: "Key points" } };
const names = new Map([["v3", "Laura"]]);
const name = (voice: string) => names.get(voice) ?? voice;
const person = (voice: string): JSONContent => ({ type: "mention", attrs: { voice } });
const item = (...content: JSONContent[]): JSONContent => ({ type: "listItem", attrs: { kind: "point" }, content: [{ type: "paragraph", content }] });
const topic = (title: string, startMs: number, ...points: JSONContent[]): JSONContent[] => [
  { type: "heading", attrs: { level: 3, startMs, endMs: startMs + 1000 }, content: [{ type: "text", text: title }] },
  { type: "bulletList", content: points },
];

const edited: JSONContent[] = [
  { type: "heading", attrs: { level: 2 }, content: [{ type: "text", text: "Overview" }] },
  { type: "paragraph", content: [person("v3"), { type: "text", text: " closes the plan." }] },
  ...topic("Prices", 1000, item({ type: "text", text: "Prices rise, said " }, person("v3"))),
  ...topic("Hiring", 2000, item({ type: "text", text: "Two hires." })),
  ...topic("Budget", 3000, item({ type: "text", text: "Fixed." })),
  ...topic("Launch", 4000, item({ type: "text", text: "In May, with " }, person("you"), { type: "source", attrs: { ids: [4], unsourced: false } })),
];

test("the last published release finds every word of an edited layout 2 summary", () => {
  const saved = assemble(2, edited, titles, name);
  const old = oldDisassemble(saved);
  // Every node and mark of the saved document is one that its schema knows: nothing is dropped, and nothing throws.
  for (const section of SECTIONS) oldSchema.nodeFromJSON({ type: "doc", content: old[section].length > 0 ? old[section] : [{ type: "paragraph" }] }).check();
  const seen = SECTIONS.flatMap(section => old[section]).map(textOf).join(" ");
  for (const word of ["closes the plan", "Prices rise, said Laura", "Prices", "Hiring", "Budget", "Launch", "In May, with"]) assert.ok(seen.includes(word), `${word} in ${seen}`);
  assert.ok(seen.includes("Laura closes"), "the name is text");
});

test("the layout 2 summary comes back the same, with chips and headings", () => {
  const back = disassemble(assemble(2, edited, titles, name), titles);
  assert.equal(back.layout, 2);
  // The overview heading has no time range, so it reads back with empty ones.
  const expected = edited.map((block): JSONContent => (block.type === "heading" && block.attrs?.startMs === undefined ? { ...block, attrs: { level: 2, startMs: null, endMs: null } } : block));
  assert.deepEqual(back.blocks, expected);
});

test("a layout 1 summary keeps its people for the last published release, and for us", () => {
  const blocks: JSONContent[] = [
    { type: "heading", attrs: { level: 2, section: "decisions" }, content: [{ type: "text", text: "Decisions" }] },
    { type: "bulletList", content: [item(person("v3"), { type: "text", text: " approves." })] },
  ];
  const saved = assemble(1, blocks, titles, name);
  const old = oldDisassemble(saved);
  oldSchema.nodeFromJSON({ type: "doc", content: old.decisions }).check();
  assert.equal(old.decisions.map(textOf).join(""), "Laura approves.");
  assert.deepEqual(disassemble(saved, titles).blocks[1], blocks[1]);
});
