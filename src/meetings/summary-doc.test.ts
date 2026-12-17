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

// The release before this one (v1.0.0-beta.47) reads layout 2 with its editor: StarterKit with headings, the source and the
// mention, and the redesign's attributes. It turns our bold paragraphs that say a level back into headings and keeps every
// other block as it is. An attribute it does not know is dropped as it loads; a node it does not know would throw.
const Mention = Node.create({ name: "mention", group: "inline", inline: true, atom: true, addAttributes: () => ({ voice: { default: "" } }) });
const publishedSchema = getSchema([StarterKit.configure({ heading: { levels: [2, 3] }, blockquote: false, codeBlock: false, code: false, horizontalRule: false, orderedList: false, strike: false, underline: false, link: { openOnClick: false } }), Source, Mention]);
function publishedDisassemble(saved: string): JSONContent[] {
  const doc = JSON.parse(saved) as JSONContent & { version?: number };
  assert.equal(doc.version, 2);
  return (doc.content ?? []).filter(node => node.type !== "heading").map((node): JSONContent => {
    if (node.type !== "paragraph" || !node.attrs?.heading) return node;
    return { type: "heading", attrs: { level: node.attrs.heading }, content: node.content };
  });
}

const dailyTitles: Titles = { ...titles, absent: "Absent", byPerson: "By person", rows: { decisions: "Agreements", blockers: "Blockers", done: "Did", waiting: "Waiting on" } };
const row = (kind: string, ...items: JSONContent[]): JSONContent => ({ type: "summaryRow", attrs: { row: kind }, content: [{ type: "bulletList", content: items }] });
const shared = (text: string, people: string[]): JSONContent => ({ type: "listItem", attrs: { kind: "point", people }, content: [{ type: "paragraph", content: [{ type: "text", text }] }] });
const daily: JSONContent[] = [
  { type: "heading", attrs: { level: 2, startMs: null, endMs: null }, content: [{ type: "text", text: "Overview" }] },
  { type: "paragraph", attrs: { note: "overview" }, content: [{ type: "text", text: "The POS cannot reach the API." }] },
  { type: "summaryBox", content: [row("decisions", item({ type: "text", text: "Log every service." })), row("blockers", shared("The POS fails.", ["@{v3}", "@{you}"]))] },
  { type: "heading", attrs: { level: 2, startMs: null, endMs: null }, content: [{ type: "text", text: "By person" }] },
  { type: "personBlock", attrs: { person: "@{v3}" }, content: [row("done", item({ type: "text", text: "Fixed the antennas with " }, person("you"))), row("waiting", item({ type: "text", text: "The mail." }))] },
  { type: "personBlock", attrs: { person: "Jorge" }, content: [row("done", item({ type: "text", text: "Took the antenna." }))] },
  { type: "paragraph", attrs: { note: "absent" }, content: [{ type: "text", text: "David, at an interview" }] },
];

test("the last published release reads every word of a daily, and nothing it does not know", () => {
  const saved = assemble(2, daily, dailyTitles, name);
  const blocks = publishedDisassemble(saved);
  publishedSchema.nodeFromJSON({ type: "doc", content: blocks }).check();
  const seen = blocks.map(textOf).join(" | ");
  for (const word of ["The POS cannot reach", "Agreements", "Log every service.", "Blockers", "The POS fails.", "By person", "Laura", "Did", "Fixed the antennas with", "Waiting on", "The mail.", "Jorge", "Took the antenna.", "Absent: David, at an interview"]) {
    assert.ok(seen.includes(word), `${word} in ${seen}`);
  }
  // And the release before the redesign finds the same words under its sections.
  const old = oldDisassemble(saved);
  for (const section of SECTIONS) oldSchema.nodeFromJSON({ type: "doc", content: old[section].length > 0 ? old[section] : [{ type: "paragraph" }] }).check();
  assert.ok(SECTIONS.flatMap(section => old[section]).map(textOf).join(" ").includes("Took the antenna."));
});

test("a daily comes back with its box, its people, its shared points and its missing person", () => {
  const back = disassemble(assemble(2, daily, dailyTitles, name), dailyTitles);
  assert.equal(back.layout, 2);
  assert.deepEqual(back.blocks, daily);
});

test("a daily that an older release saved over keeps every word as plain blocks", () => {
  // What that release writes back: its own headings, our rows as bold paragraphs without their attributes.
  const saved = assemble(2, daily, dailyTitles, name);
  const stripped = JSON.parse(saved, (key, value) => (key === "attrs" && value && typeof value === "object" && !("level" in value) && !("ids" in value) && !("href" in value) && !("heading" in value) ? undefined : value)) as JSONContent;
  const back = disassemble(JSON.stringify(stripped), dailyTitles);
  const seen = back.blocks.map(textOf).join(" | ");
  for (const word of ["Agreements", "Log every service.", "Fixed the antennas with", "Absent: David"]) assert.ok(seen.includes(word), `${word} in ${seen}`);
});
