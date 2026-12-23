/**
 * The summary that the model wrote as the blocks that the page shows, without any DOM. Every summary has the same five
 * parts: what matters most, what is on the person at the device, what is on everyone else, what was decided and what is
 * left (the box), and the detail by topic. The tasks live outside the text (`meeting-tasks.ts`): the page puts each one in
 * the card of its owner.
 *
 * Each agreement, blocker and open question shows once, in the box, whatever the number of places the model wrote it in: a
 * topic, the updates of a person, or what came of another point. So the detail by topic holds only its plain points.
 */
import type { JSONContent } from "@tiptap/core";
import type { LiveContribution, LiveItem, LiveOutcome, LivePoint, LiveReport, LiveSummary } from "../bridge/meeting-types";
import { splitSpeakers } from "./speaker-tokens";
import { heading, SECTIONS, type Layout, type RowKind, type Titles } from "./summary-doc";
import { isVersionTwo } from "./summary-version";

/** What a text becomes in the editor: its words, and a mention for each person in it. */
export type Mentions = { legacy: boolean; names?: ReadonlyMap<string, string> };

/** The inline nodes of a text: text nodes and mentions. An empty text has none. */
export function inlineOf(text: string, mentions: Mentions): JSONContent[] {
  return splitSpeakers(text, { legacy: mentions.legacy, names: mentions.names }).map((part): JSONContent => (part.kind === "text" ? { type: "text", text: part.text } : { type: "mention", attrs: { voice: part.voice } }));
}

// --- The type of a meeting -------------------------------------------------------------------------------------------

/** The part that carries a meeting, by its type (`organize::kinds`): it comes first after what is on the person. */
export type Center = "people" | "box" | "topics";

export function centerOf(kind: string | null | undefined): Center {
  if (kind === "planning" || kind === "refinement") return "box";
  return kind === "interview" ? "topics" : "people";
}

/** With a client, what they ask for is as much the meeting as what was promised: it shows even when a task answers it. */
export const showsAsks = (kind: string | null | undefined): boolean => kind === "client";

// --- What is said once -----------------------------------------------------------------------------------------------

/** A sentence as it compares with another: the same words, whatever the case, spacing or final stop. */
const sameText = (text: string): string => text.trim().replace(/\s+/g, " ").replace(/[.;:]+$/, "").toLowerCase();

/** How the common words of both languages start (`stems`): they say nothing about what a sentence is about. */
const COMMON = new Set(["about", "como", "cuand", "desde", "entre", "esta", "estan", "este", "esto", "from", "hasta", "have", "para", "pero", "porqu", "sobre", "that", "their", "there", "they", "this", "tiene", "until", "when", "will", "with"]);

/** The words of substance of a sentence (long ones, and initials like "GPS"), by how they start: "servicio" and "servicios" are one. */
const stems = (text: string): Set<string> => new Set(text.normalize("NFD").replace(/\p{M}/gu, "").split(/[^\p{L}\p{N}]+/u).filter(word => word.length >= 4 || /^[\p{Lu}\p{N}]{2,}$/u.test(word)).map(word => word.toLowerCase().slice(0, 5)).filter(stem => !COMMON.has(stem)));

/** How much of the shorter sentence the other one repeats, for two that cite a same line, to be the same thing in other words. */
const SAME_SHARE = 0.6;

type Said = { text: string; sources: readonly number[] };

/** Whether two sentences say the same: the same words, or a line in common and most of the words of the shorter one. */
export function saysTheSame(one: Said, other: Said): boolean {
  if (sameText(one.text) === sameText(other.text)) return true;
  if (!one.sources.some(id => other.sources.includes(id))) return false;
  const [short, long] = [stems(one.text), stems(other.text)].sort((a, b) => a.size - b.size);
  return short.size >= 2 && [...short].filter(word => long.has(word)).length / short.size >= SAME_SHARE;
}

/** The box as the running summary shows it: what each item is, and its words. */
export const decidedOf = (summary: LiveSummary): { kind: "point" | "decision" | "blocker" | "question"; text: string }[] => {
  const items = boxOf(summary);
  return BOX_ORDER.flatMap(([kind]) => items.filter(item => item.kind === kind).map(item => ({ kind: kind === "team" ? "point" as const : kind, text: item.text })));
};

type BoxKind = "decision" | "blocker" | "question" | "team";
type BoxItem = { kind: BoxKind; text: string; sources: number[]; unsourced: boolean; /** Who sees to it. */ owner: string | null; /** Who a blocker stops. */ people: string[]; contributions: LiveContribution[]; outcome: LiveOutcome | null };

const BOX_ORDER: readonly (readonly [BoxKind, RowKind])[] = [["decision", "decisions"], ["blocker", "blockers"], ["question", "questions"], ["team", "team"]];

/** The agreements, blockers and open questions of the summary, each one once, with who sees to it. */
function boxOf(summary: LiveSummary): BoxItem[] {
  const items: BoxItem[] = [];
  /** Adds an item, or gives what it brings to the one that already says it. */
  const put = (next: BoxItem, listed = false): BoxItem => {
    // The app found that the box already lists it (`boxed`): by the same line, in any words.
    const known = items.find(item => item.kind === next.kind && saysTheSame(item, next)) ?? (listed ? items.find(item => item.kind === next.kind && item.sources.some(id => next.sources.includes(id))) : undefined);
    if (!known) {
      items.push(next);
      return next;
    }
    known.owner ??= next.owner;
    for (const person of next.people) if (!known.people.includes(person)) known.people.push(person);
    if (known.contributions.length === 0) known.contributions = next.contributions;
    known.outcome ??= next.outcome;
    return known;
  };
  const item = (kind: BoxKind, from: LivePoint | LiveReport, people: string[] = []): BoxItem => ({
    kind, text: from.text, sources: from.sources, unsourced: from.unsourced, owner: null, people, contributions: (from.contributions ?? []).filter(reply => reply.text.trim()), outcome: from.outcome?.text.trim() ? from.outcome : null,
  });
  const points = (summary.topics ?? []).flatMap(topic => topic.points);
  for (const point of points) if (point.kind !== "point") put(item(point.kind, point));
  for (const point of summary.team ?? []) put(item(point.kind === "point" ? "team" : point.kind, point));
  for (const person of summary.byPerson ?? []) for (const report of person.items) if (report.kind === "blocker") put(item("blocker", report, [person.person]), report.boxed);

  // What came of an item: who does an agreement goes beside it, and words that the box already says are not said again.
  for (const known of [...items]) {
    const outcome = known.outcome;
    if (!outcome) continue;
    const own = known.kind === "decision" || known.kind === "question";
    const settled = outcome.kind === "agreed" ? items.find(other => other !== known && other.kind === "decision" && saysTheSame(other, outcome)) : undefined;
    if (settled) {
      settled.owner ??= outcome.owner ?? null;
      known.outcome = null;
    } else if (own && saysTheSame(known, outcome)) {
      known.owner ??= outcome.owner ?? null;
      known.outcome = null;
    }
  }
  // What came of a plain point, or of something a person did, is an agreement or an open question of the meeting.
  const others = [...points.filter(point => point.kind === "point"), ...(summary.byPerson ?? []).flatMap(person => person.items.filter(report => report.kind !== "blocker"))];
  for (const { outcome } of others) {
    if (!outcome?.text.trim()) continue;
    // It may already read under a blocker.
    if (items.some(known => known.outcome && saysTheSame(known.outcome, outcome))) continue;
    put({ kind: outcome.kind === "agreed" ? "decision" : "question", text: outcome.text, sources: outcome.sources, unsourced: outcome.sources.length === 0, owner: outcome.owner ?? null, people: [], contributions: [], outcome: null });
  }
  return items;
}

// --- Blocks ----------------------------------------------------------------------------------------------------------

const sourceOf = (item: { sources: number[]; unsourced: boolean }): JSONContent[] =>
  item.sources.length > 0 || item.unsourced ? [{ type: "source", attrs: { ids: item.sources, unsourced: item.sources.length === 0 } }] : [];

const list = (items: JSONContent[]): JSONContent => ({ type: "bulletList", content: items });
const row = (kind: RowKind, items: JSONContent[]): JSONContent => ({ type: "summaryRow", attrs: { row: kind }, content: [list(items)] });

/** The replies to a point, as a list inside its item. */
function repliesOf(replies: readonly LiveContribution[], mentions: Mentions): JSONContent[] {
  if (replies.length === 0) return [];
  return [{
    type: "bulletList", attrs: { replies: true },
    content: replies.map(reply => ({
      type: "listItem", attrs: { kind: "point" },
      content: [{ type: "paragraph", attrs: { contrib: reply.kind }, content: [...inlineOf(reply.speaker, mentions), { type: "text", text: " " }, ...inlineOf(reply.text, mentions), ...sourceOf({ sources: reply.sources, unsourced: reply.sources.length === 0 })] }],
    })),
  }];
}

/** One sentence of the summary as a list item: its text, the circle of its sources, then its replies. */
function listItem(item: LiveItem | LivePoint | LiveReport, mentions: Mentions): JSONContent {
  const replies = "contributions" in item ? (item.contributions ?? []).filter(reply => reply.text.trim()) : [];
  return { type: "listItem", attrs: { kind: "point" }, content: [{ type: "paragraph", content: [...inlineOf(item.text, mentions), ...sourceOf(item)] }, ...repliesOf(replies, mentions)] };
}

/** An item of the box: its sentence with who sees to it, the replies, and what came of it. */
function boxItem(item: BoxItem, mentions: Mentions): JSONContent {
  const outcome: JSONContent[] = item.outcome
    ? [{
      type: "paragraph", attrs: { note: "outcome", outcome: item.outcome.kind, owner: item.outcome.owner ?? null },
      content: [...inlineOf(item.outcome.text, mentions), ...sourceOf({ sources: item.outcome.sources, unsourced: item.outcome.sources.length === 0 })],
    }]
    : [];
  return {
    type: "listItem", attrs: { kind: "point", ...(item.people.length > 0 ? { people: item.people } : {}) },
    content: [
      { type: "paragraph", ...(item.owner ? { attrs: { note: "outcome", outcome: "listed", owner: item.owner } } : {}), content: [...inlineOf(item.text, mentions), ...sourceOf(item)] },
      ...repliesOf(item.contributions, mentions), ...outcome,
    ],
  };
}

/** The line of a person who was missing: the name, then why when the lines say it, then the circle of its sources. */
const absentLine = (absent: NonNullable<LiveSummary["absent"]>[number]): JSONContent => ({
  type: "paragraph", attrs: { note: "absent" },
  content: [{ type: "text", text: absent.reason ? `${absent.name}, ${absent.reason}` : absent.name }, ...sourceOf({ sources: absent.sources, unsourced: absent.sources.length === 0 })],
});

/** What a person did, takes on, waits for and asks, in this order. A blocker of theirs is in the box. */
const PERSON_ORDER = ["done", "next", "waiting", "asks"] as const;

/**
 * The blocks of the summary that the model wrote, and the layout they are in. Parts with nothing in them are not there.
 * `names` are the names of the voices, for the old text that has names in place of tokens. With `asks`, what a person asks
 * for shows also when a task answers it.
 */
export function fromSummary(summary: LiveSummary | null, titles: Titles, names: ReadonlyMap<string, string>, asks = false): { layout: Layout; blocks: JSONContent[] } {
  if (!isVersionTwo(summary)) {
    const mentions: Mentions = { legacy: true, names };
    const blocks = SECTIONS.flatMap((section): JSONContent[] => {
      const items = summary?.[section] ?? [];
      return items.length > 0 ? [heading(2, titles.sections[section], { section }), list(items.map(item => listItem(item, mentions)))] : [];
    });
    return { layout: 1, blocks };
  }
  const mentions: Mentions = { legacy: false };
  const lead: JSONContent[] = summary!.overview ? [{ type: "paragraph", attrs: { note: "overview" }, content: inlineOf(summary!.overview, mentions) }] : [];
  lead.push(...(summary!.absent ?? []).map(absentLine));

  const people = (summary!.byPerson ?? []).flatMap((person): JSONContent[] => {
    const rows = PERSON_ORDER.map(kind => [kind, person.items.filter(item => item.kind === kind && !(item.boxed && !(asks && kind === "asks")))] as const)
      .filter(([, items]) => items.length > 0).map(([kind, items]) => row(kind, items.map(item => listItem(item, mentions))));
    return rows.length > 0 ? [{ type: "personBlock", attrs: { person: person.person }, content: rows }] : [];
  });

  const items = boxOf(summary!);
  const rows = BOX_ORDER.map(([kind, name]) => [name, items.filter(item => item.kind === kind)] as const).filter(([, of]) => of.length > 0).map(([name, of]) => row(name, of.map(item => boxItem(item, mentions))));

  const topics = (summary!.topics ?? []).flatMap((topic): JSONContent[] => {
    const points = topic.points.filter(point => point.kind === "point");
    return points.length === 0 ? [] : [
      heading(3, topic.title.trim() || titles.topic, { startMs: topic.startMs, endMs: topic.endMs, ...(topic.people && topic.people.length > 0 ? { people: topic.people } : {}) }),
      list(points.map(point => listItem(point, mentions))),
    ];
  });
  return { layout: 2, blocks: joinParts({ lead, people, box: rows.length > 0 ? [{ type: "summaryBox", content: rows }] : [], topics }, titles) };
}

// --- The parts of a document -----------------------------------------------------------------------------------------

/** The parts of a summary that the page shows apart, each one with its blocks. */
export type Parts = { lead: JSONContent[]; people: JSONContent[]; box: JSONContent[]; topics: JSONContent[] };

/** Whether a block has no words, so an editor that was left empty adds nothing to the document. */
const hasNothing = (block: JSONContent): boolean => block.type !== "text" && block.type !== "mention" && block.type !== "source" && (block.content ?? []).every(hasNothing);

/** The blocks of a document from its parts, with the headings that a release of before reads over them. */
export function joinParts(parts: Parts, titles: Titles): JSONContent[] {
  const [lead, people, box, topics] = [parts.lead, parts.people, parts.box, parts.topics].map(blocks => blocks.filter(block => !hasNothing(block)));
  return [
    ...(lead.some(block => block.attrs?.note === "overview") ? [heading(2, titles.overview)] : []), ...lead,
    ...(people.length > 0 ? [heading(2, titles.byPerson ?? "")] : []), ...people, ...box, ...topics,
  ];
}

/** A line that pointed at an agreement of the box, from a document of before: it has no words of its own. */
const withoutPointers = (block: JSONContent): JSONContent => (block.content ? { ...block, content: block.content.filter(inner => inner.attrs?.note !== "outcome-ref").map(withoutPointers) } : block);

/**
 * The parts of a document, whatever release wrote it. The headings that `joinParts` puts are left out. Text that the person
 * wrote stays: before anything else it is part of the lead, and after it part of the detail.
 */
export function splitParts(blocks: readonly JSONContent[]): Parts {
  const parts: Parts = { lead: [], people: [], box: [], topics: [] };
  let started = false;
  blocks.map(withoutPointers).forEach((block, index, all) => {
    const next = all[index + 1];
    if (block.type === "heading" && block.attrs?.level === 2 && (next?.attrs?.note === "overview" || next?.type === "personBlock")) return;
    if (block.type === "personBlock") parts.people.push(block);
    else if (block.type === "summaryBox") parts.box.push(block);
    else if (block.attrs?.note === "absent" || block.attrs?.note === "overview") {
      parts.lead.push(block);
      return;
    } else if (!started && block.type !== "heading") {
      parts.lead.push(block);
      return;
    } else parts.topics.push(block);
    started = true;
  });
  return parts;
}

/** The names of the topics of the detail, for its closed line. */
export function topicNames(topics: readonly JSONContent[], name: (voice: string) => string): string[] {
  const words = (block: JSONContent): string => (block.type === "mention" ? name(String(block.attrs?.voice)) : block.text ?? (block.content ?? []).map(words).join(""));
  return topics.filter(block => block.type === "heading").map(block => words(block).trim()).filter(Boolean);
}
