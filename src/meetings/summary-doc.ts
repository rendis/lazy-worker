/**
 * The summary document that the vault keeps, without the editor: how the blocks of the editor are saved and read back.
 * Layout 2 (summary version 2) is the overview and then each topic as a third-level heading with its points as a list; a
 * daily is the overview, a box of agreements, blockers and open questions, and each person's updates. Layout 1 (before the
 * redesign) is a heading and the blocks of a section, three times in a fixed order.
 */
import type { JSONContent } from "@tiptap/core";
import { splitSpeakers, tokenOf } from "./speaker-tokens";

/** The three sections of layout 1. */
export const SECTIONS = ["decisions", "questions", "keyPoints"] as const;
export type Section = (typeof SECTIONS)[number];
export type Layout = 1 | 2;

export const heading = (level: 2 | 3, text: string, attrs: Record<string, unknown> = {}): JSONContent => ({ type: "heading", attrs: { level, ...attrs }, content: [{ type: "text", text }] });

/** The rows of a daily: the box of the whole meeting (agreements, blockers, open questions) and a person's updates. */
export const BOX_ROWS = ["team", "decisions", "blockers", "questions"] as const;
export const PERSON_ROWS = ["done", "next", "blocker", "waiting", "asks"] as const;
export type RowKind = (typeof BOX_ROWS)[number] | (typeof PERSON_ROWS)[number];

/** The words that the headings of the summary say, in the language of the moment. */
export type Titles = {
  overview: string; sections: Record<Section, string>; topic: string;
  /** The word before a person who was missing, the heading of the updates by person, and the label of each row. */
  absent?: string; byPerson?: string; rows?: Partial<Record<RowKind, string>>;
};

const isEmptyBlock = (block: JSONContent): boolean =>
  block.type === "bulletList" ? (block.content ?? []).every(item => (item.content ?? []).every(isEmptyBlock)) : block.type === "paragraph" && (block.content ?? []).length === 0;

/**
 * What the last published release reads of a saved summary. It has no mention node and no heading in its editor, takes the
 * three first headings of the document as its three sections, and fails on any node or mark it does not know. So the vault
 * keeps a person as the text of the name with a link mark that holds the voice, and layout 2 as the three headings of
 * layout 1 (empty but the last) followed by every block, its own headings as bold paragraphs that say their level.
 */
const VOICE_LINK = "lazy-worker:voice/";
const voiceOfLink = (node: JSONContent): string | undefined => {
  const href = node.marks?.find(mark => mark.type === "link")?.attrs?.href as string | undefined;
  return node.type === "text" && href?.startsWith(VOICE_LINK) ? href.slice(VOICE_LINK.length) : undefined;
};

/** A block as the vault keeps it: its mentions as linked names. */
function stored(node: JSONContent, name: (voice: string) => string): JSONContent[] {
  if (node.type === "mention") {
    const voice = node.attrs?.voice as string;
    return [{ type: "text", text: name(voice) || tokenOf(voice), marks: [{ type: "link", attrs: { href: VOICE_LINK + voice } }] }];
  }
  return [{ ...node, ...(node.content ? { content: node.content.flatMap(inner => stored(inner, name)) } : {}) }];
}

const bold = (node: JSONContent): JSONContent => (node.type === "text" ? { ...node, marks: [...(node.marks ?? []), { type: "bold" }] } : node);
const words = (text: string): JSONContent[] => (text ? [{ type: "text", text, marks: [{ type: "bold" }] }] : []);
const personToken = /^@\{([a-z0-9]{1,14})\}$/;

/**
 * A block of layout 2 as the vault keeps it: only nodes and marks that the last published release knows, so it shows every
 * word. A heading is a bold paragraph that says its level; the box and the people of a daily are bold paragraphs (a label,
 * a person's name as a heading) each followed by its list; a missing person's line starts with its word. The attributes
 * say what each one was, for `disassemble`; a reader that does not know them drops them.
 */
function flat(block: JSONContent, titles: Titles, name: (voice: string) => string): JSONContent[] {
  const row = (node: JSONContent, extra: Record<string, unknown> = {}): JSONContent[] => {
    const kind = node.attrs?.row as RowKind;
    return [{ type: "paragraph", attrs: { row: kind, ...extra }, content: words(titles.rows?.[kind] ?? kind) }, ...(node.content ?? [])];
  };
  switch (block.type) {
    case "heading":
      return [{
        type: "paragraph",
        attrs: { heading: block.attrs?.level ?? 3, startMs: block.attrs?.startMs ?? null, endMs: block.attrs?.endMs ?? null, ...(block.attrs?.people ? { people: block.attrs.people } : {}) },
        content: (block.content ?? []).map(bold),
      }];
    case "summaryBox":
      return (block.content ?? []).flatMap(node => row(node, { box: true }));
    case "personBlock": {
      const person = String(block.attrs?.person ?? "");
      const voice = personToken.exec(person)?.[1];
      const named: JSONContent = voice
        ? { type: "text", text: name(voice) || person, marks: [{ type: "link", attrs: { href: VOICE_LINK + voice } }, { type: "bold" }] }
        : { type: "text", text: person || "?", marks: [{ type: "bold" }] };
      return [{ type: "paragraph", attrs: { heading: 3, person }, content: [named] }, ...(block.content ?? []).flatMap(node => row(node))];
    }
    case "paragraph":
      if (block.attrs?.note === "absent") return [{ type: "paragraph", attrs: { note: "absent" }, content: [...words(`${titles.absent ?? ""}: `), ...(block.content ?? [])] }];
      return [block];
    default:
      return [block];
  }
}

/** The document that the vault keeps, from the blocks of the editor as they are now. `name` is the name of a voice now. */
export function assemble(layout: Layout, blocks: JSONContent[], titles: Titles, name: (voice: string) => string): string {
  const kept = blocks.flatMap(block => stored(block, name));
  if (layout === 2) {
    const lead = SECTIONS.map(section => heading(2, titles.sections[section], { compat: true }));
    return JSON.stringify({ type: "doc", version: 2, content: [...lead, ...kept.flatMap(block => flat(block, titles, name))] });
  }
  // Layout 1 keeps three sections in order, whatever the editor shows: the last stable release finds them by their place.
  const sections: Record<Section, JSONContent[]> = { decisions: [], questions: [], keyPoints: [] };
  let at: Section = "decisions";
  let seen = false;
  for (const block of kept) {
    if (block.type === "heading") {
      const section = block.attrs?.section;
      if (SECTIONS.includes(section as Section)) {
        at = section as Section;
        seen = true;
        continue;
      }
      // A heading that the person made is one more paragraph of the section, never a new one.
      sections[at].push({ type: "paragraph", content: block.content });
      continue;
    }
    if (!seen) at = "keyPoints";
    sections[at].push(block);
  }
  const content = SECTIONS.flatMap(section => [heading(2, titles.sections[section]), ...(sections[section].length > 0 ? sections[section] : [{ type: "bulletList", content: [{ type: "listItem", content: [{ type: "paragraph" }] }] }])]);
  return JSON.stringify({ type: "doc", content });
}

/** A saved block with the people in its text as mentions: the text is split, and its marks stay on the words around them. */
function convert(content: JSONContent[] | undefined, legacy: boolean): JSONContent[] | undefined {
  if (!content) return content;
  return content.flatMap((node): JSONContent[] => {
    const voice = voiceOfLink(node);
    if (voice) return [{ type: "mention", attrs: { voice } }];
    if (node.type === "text" && node.text) {
      return splitSpeakers(node.text, { legacy }).map((part): JSONContent => (part.kind === "text" ? { ...node, text: part.text } : { type: "mention", attrs: { voice: part.voice } }));
    }
    return [{ ...node, ...(node.content ? { content: convert(node.content, legacy) } : {}) }];
  });
}

const unbold = (nodes: JSONContent[] | undefined): JSONContent[] => (nodes ?? []).map((inner): JSONContent => {
  const { marks, ...rest } = inner;
  const left = (marks ?? []).filter(mark => mark.type !== "bold");
  return left.length > 0 ? { ...rest, marks: left } : rest;
});

/**
 * The blocks of layout 2 from the way the vault keeps them (`flat`): every heading of ours from its bold paragraph, the rows
 * of a daily back in their box or under their person, and a missing person's line without its word. A row whose list went
 * (an older release saved over it) stays a paragraph, and a person with no rows a heading, so no word is lost.
 */
function rebuild(content: JSONContent[]): JSONContent[] {
  const blocks: JSONContent[] = [];
  let open: JSONContent | null = null;
  for (let at = 0; at < content.length; at += 1) {
    const node = content[at];
    const attrs = node.type === "paragraph" ? node.attrs ?? {} : {};
    const list = content[at + 1]?.type === "bulletList" ? content[at + 1] : undefined;
    if (attrs.row && list) {
      at += 1;
      const row: JSONContent = { type: "summaryRow", attrs: { row: attrs.row }, content: [list] };
      if (attrs.box) {
        if (open?.type !== "summaryBox") blocks.push(open = { type: "summaryBox", content: [] });
        open.content!.push(row);
      } else if (open?.type === "personBlock") {
        open.content!.push(row);
      } else {
        blocks.push(open = { type: "summaryBox", content: [row] });
      }
      continue;
    }
    if (attrs.person !== undefined && attrs.person !== null) {
      blocks.push(open = { type: "personBlock", attrs: { person: attrs.person }, content: [] });
      continue;
    }
    open = null;
    if (attrs.heading) {
      const { heading: level, startMs, endMs, people } = attrs;
      blocks.push({ type: "heading", attrs: { level, startMs: startMs ?? null, endMs: endMs ?? null, ...(people ? { people } : {}) }, content: unbold(node.content) });
    } else if (attrs.note === "absent") {
      const [lead, ...rest] = node.content ?? [];
      const word = lead?.type === "text" && lead.marks?.some(mark => mark.type === "bold") && lead.text?.endsWith(": ");
      blocks.push({ type: "paragraph", attrs: { note: "absent" }, content: word ? rest : node.content });
    } else {
      blocks.push(node);
    }
  }
  // A person whose rows all went reads as a heading with the name.
  return blocks.map(block => block.type === "personBlock" && (block.content ?? []).length === 0
    ? { type: "heading", attrs: { level: 3, startMs: null, endMs: null }, content: [{ type: "text", text: String(block.attrs?.person ?? "") }] }
    : block);
}

/**
 * The layout and the blocks of a saved document. A document of layout 1 has its sections by the order of its headings (a
 * damaged document gives none), and an empty section is left out. The tokens of people and the old labels become mentions.
 */
export function disassemble(saved: string, titles: Titles): { layout: Layout; blocks: JSONContent[] } {
  try {
    const doc = JSON.parse(saved) as JSONContent & { version?: number };
    const content = doc.content ?? [];
    if (doc.version === 2) return { layout: 2, blocks: convert(rebuild(content.filter(node => node.type !== "heading")), false) ?? [] };
    const sections: Record<Section, JSONContent[]> = { decisions: [], questions: [], keyPoints: [] };
    let at = -1;
    for (const node of content) {
      if (node.type === "heading") at += 1;
      else if (at >= 0 && at < SECTIONS.length) sections[SECTIONS[at]].push(node);
    }
    const blocks = SECTIONS.flatMap((section): JSONContent[] => {
      const own = sections[section].filter(block => !isEmptyBlock(block));
      return own.length > 0 ? [heading(2, titles.sections[section], { section }), ...own] : [];
    });
    return { layout: 1, blocks: convert(blocks, true) ?? [] };
  } catch {
    // The document stays in the vault as it is; the editor only shows empty.
    return { layout: 1, blocks: [] };
  }
}
