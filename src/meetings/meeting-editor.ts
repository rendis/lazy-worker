/**
 * The summary of a past meeting as rich text. Tiptap (ProseMirror) edits it, with the extensions of its StarterKit that a
 * summary needs (paragraphs, headings, bullet lists, bold, italic, links, undo) and three of our own: the source circle,
 * a small inline node that holds the ids of the lines of the transcript that a sentence comes from; the mention, an inline
 * node that holds a voice of the meeting and shows its live name as a chip; and the marks that the redesign adds to the
 * nodes that exist (the time range of a topic, the kind of a point).
 *
 * There are two layouts, and the vault keeps each as one Tiptap document. Layout 2 (summary version 2) is the overview
 * under "Lo importante", then each topic as a third-level heading with its points as a list. Layout 1 (before the redesign)
 * is a heading and the blocks of a section, three times in a fixed order, because the last stable release reads that: a
 * section that is empty is left out of the editor and written again when the document is saved. A document of layout 2
 * says so (`version`), and the text of a meeting is only ever set as text nodes here.
 *
 * Source: https://tiptap.dev/docs/editor/getting-started/install/vanilla-javascript (Editor, StarterKit),
 * https://tiptap.dev/docs/editor/extensions/custom-extensions (a custom inline atom node, `addNodeView`, and
 * `addGlobalAttributes` to add an attribute to a node that exists).
 */
import { Editor, Extension, mergeAttributes, Node, type JSONContent } from "@tiptap/core";
import { Plugin, PluginKey } from "@tiptap/pm/state";
import { Decoration, DecorationSet } from "@tiptap/pm/view";
import StarterKit from "@tiptap/starter-kit";
import { drawIcons, h } from "../ui/dom";
import type { LiveItem, LivePoint, LiveSummary, PointKind } from "../bridge/meeting-types";
import { splitSpeakers, tokenOf } from "./speaker-tokens";
import { heading, SECTIONS, type Layout, type Titles } from "./summary-doc";
import { isVersionTwo } from "./summary-version";

export { assemble, disassemble, SECTIONS, type Layout, type Section, type Titles } from "./summary-doc";


/** What the editor asks of the page that holds it. */
export type EditorHooks = {
  /** The circle after a sentence: its ids are lines of the transcript. */
  source?(ids: number[], unsourced: boolean): HTMLElement | undefined;
  /** A person of the meeting as a chip, with the name that voice has now. */
  chip?(voice: string): HTMLElement;
  /** The words of a person where a chip cannot show (a plain copy of the selection). */
  name?(voice: string): string;
  /** The words of the time range of a topic, from its first line to its last. */
  range?(startMs: number, endMs: number): string;
  /** The small mark of a point that is no plain one: a decision, a question, a blocker. */
  kind?(kind: Exclude<PointKind, "point">): HTMLElement;
};

/** The marker after a sentence of the summary. Its ids are lines of the transcript. It draws a small circle with their number. */
const sourceNode = (hooks: EditorHooks) => Node.create({
  name: "source",
  group: "inline",
  inline: true,
  atom: true,
  selectable: false,
  addAttributes() {
    return {
      ids: {
        default: [] as number[],
        parseHTML: (element: HTMLElement) => (element.getAttribute("data-sources") ?? "").split(",").filter(Boolean).map(Number).filter(Number.isFinite),
        renderHTML: (attributes: { ids: number[] }) => ({ "data-sources": attributes.ids.join(",") }),
      },
      unsourced: { default: false, parseHTML: (element: HTMLElement) => element.hasAttribute("data-unsourced"), renderHTML: (attributes: { unsourced: boolean }) => (attributes.unsourced ? { "data-unsourced": "" } : {}) },
    };
  },
  parseHTML() {
    return [{ tag: "sup[data-sources]" }];
  },
  renderHTML({ node, HTMLAttributes }) {
    const ids = node.attrs.ids as number[];
    return ["sup", mergeAttributes({ class: "source-marker", contenteditable: "false", "aria-hidden": "true" }, HTMLAttributes), ids.length > 0 ? String(ids.length) : "?"];
  },
  renderText: () => "",
  addNodeView() {
    return ({ node }) => ({
      dom: hooks.source?.(node.attrs.ids as number[], node.attrs.unsourced as boolean) ?? h("span", { class: "source-none", contenteditable: "false" }),
      // The circle is a button of its own: the editor leaves its events alone and never reads its changes.
      stopEvent: () => true,
      ignoreMutation: () => true,
    });
  },
});

/** A person of the meeting, as a chip. It holds the voice and never the name, so a rename changes it everywhere. */
const mentionNode = (hooks: EditorHooks) => Node.create({
  name: "mention",
  group: "inline",
  inline: true,
  atom: true,
  selectable: true,
  addAttributes() {
    return {
      voice: {
        default: "",
        parseHTML: (element: HTMLElement) => element.getAttribute("data-voice") ?? "",
        renderHTML: (attributes: { voice: string }) => ({ "data-voice": attributes.voice }),
      },
    };
  },
  parseHTML() {
    return [{ tag: "span[data-mention]" }];
  },
  renderHTML({ node, HTMLAttributes }) {
    return ["span", mergeAttributes({ "data-mention": "" }, HTMLAttributes), hooks.name?.(node.attrs.voice as string) ?? tokenOf(node.attrs.voice as string)];
  },
  renderText: ({ node }) => hooks.name?.(node.attrs.voice as string) ?? tokenOf(node.attrs.voice as string),
  addNodeView() {
    return ({ node }) => ({
      dom: hooks.chip?.(node.attrs.voice as string) ?? h("span", {}, tokenOf(node.attrs.voice as string)),
      stopEvent: () => true,
      ignoreMutation: () => true,
    });
  },
});

/** What the redesign adds to nodes of the StarterKit: the time range of a topic, the section of layout 1, the kind of a point. */
const redesign = Extension.create({
  name: "redesign",
  addGlobalAttributes() {
    const attribute = <T>(fallback: T) => ({ default: fallback, rendered: false, keepOnSplit: false });
    return [
      { types: ["heading"], attributes: { startMs: attribute<number | null>(null), endMs: attribute<number | null>(null), section: attribute<string | null>(null) } },
      { types: ["listItem"], attributes: { kind: attribute<PointKind>("point") } },
    ];
  },
});

/** The decorations of the redesign: the time range at the end of a topic's title, and the mark at the start of a point of a kind. */
const marks = (hooks: EditorHooks) => Extension.create({
  name: "redesignMarks",
  addProseMirrorPlugins() {
    return [new Plugin({
      key: new PluginKey("redesignMarks"),
      props: {
        decorations: state => {
          const widgets: Decoration[] = [];
          state.doc.descendants((node, pos) => {
            if (node.type.name === "heading" && typeof node.attrs.startMs === "number" && typeof node.attrs.endMs === "number" && hooks.range) {
              const words = hooks.range(node.attrs.startMs as number, node.attrs.endMs as number);
              widgets.push(Decoration.widget(pos + node.nodeSize - 1, () => h("span", { class: "topic-range", contenteditable: "false" }, words), { key: `range:${words}`, side: 1, ignoreSelection: true }));
            } else if (node.type.name === "listItem" && node.attrs.kind !== "point" && hooks.kind) {
              const kind = node.attrs.kind as Exclude<PointKind, "point">;
              widgets.push(Decoration.widget(pos + 2, () => {
                const mark = hooks.kind!(kind);
                queueMicrotask(drawIcons);
                return mark;
              }, { key: `kind:${kind}`, side: -1, ignoreSelection: true }));
            }
          });
          return DecorationSet.create(state.doc, widgets);
        },
      },
    })];
  },
});

export type SummaryEditor = {
  editor: Editor;
  blocks(): JSONContent[];
  destroy(): void;
};

/**
 * One editor for the whole summary, in `host`. `onEdit` runs for each change that the person makes, never for the first
 * content. With `editable` false (a window that reads another device's meeting) nobody can type.
 */
export function summaryEditor(host: HTMLElement, blocks: JSONContent[], editable: boolean, label: string, onEdit: () => void, hooks: EditorHooks = {}): SummaryEditor {
  const editor = new Editor({
    element: host,
    editable,
    extensions: [
      // Only what a summary needs. A pasted picture, a table or a quote has no place in it.
      StarterKit.configure({
        heading: { levels: [2, 3] }, blockquote: false, codeBlock: false, code: false, horizontalRule: false, orderedList: false, strike: false, underline: false,
        link: { openOnClick: false, autolink: true, HTMLAttributes: { rel: "noopener noreferrer nofollow", target: null } },
      }),
      redesign, sourceNode(hooks), mentionNode(hooks), marks(hooks),
    ],
    content: { type: "doc", content: blocks.length > 0 ? blocks : [{ type: "paragraph" }] },
    editorProps: { attributes: { class: "doc-prose", "aria-label": label, role: "textbox", "aria-multiline": "true", spellcheck: "true" } },
    // The page styles the editor itself (`meeting-document.css`), and the policy of the app lets no code add a style.
    injectCSS: false,
    onUpdate: ({ transaction }) => {
      if (transaction.docChanged) onEdit();
    },
  });
  return { editor, blocks: () => (editor.getJSON().content ?? []) as JSONContent[], destroy: () => editor.destroy() };
}

// --- Content ----------------------------------------------------------------------------------------------------------

/** What a text becomes in the editor: its words, and a mention for each person in it. */
export type Mentions = { legacy: boolean; names?: ReadonlyMap<string, string> };

/** The inline nodes of a text: text nodes and mentions. An empty text has none. */
export function inlineOf(text: string, mentions: Mentions): JSONContent[] {
  return splitSpeakers(text, { legacy: mentions.legacy, names: mentions.names }).map((part): JSONContent => (part.kind === "text" ? { type: "text", text: part.text } : { type: "mention", attrs: { voice: part.voice } }));
}

const sourceOf = (item: { sources: number[]; unsourced: boolean }): JSONContent[] =>
  item.sources.length > 0 || item.unsourced ? [{ type: "source", attrs: { ids: item.sources, unsourced: item.sources.length === 0 } }] : [];

/** One sentence of the model's summary as a list item: its text, then the circle of its sources. */
function listItem(item: LiveItem | LivePoint, mentions: Mentions): JSONContent {
  const kind = "kind" in item ? item.kind : "point";
  return { type: "listItem", attrs: { kind }, content: [{ type: "paragraph", content: [...inlineOf(item.text, mentions), ...sourceOf(item)] }] };
}


/**
 * The blocks of the summary that the model wrote, and the layout they are in. Parts with nothing in them are not there:
 * no heading over an empty list. `names` are the names of the voices, for the old text that has names in place of tokens.
 */
export function fromSummary(summary: LiveSummary | null, titles: Titles, names: ReadonlyMap<string, string>): { layout: Layout; blocks: JSONContent[] } {
  if (isVersionTwo(summary)) {
    const mentions: Mentions = { legacy: false };
    const blocks: JSONContent[] = [];
    if (summary!.overview) blocks.push(heading(2, titles.overview), { type: "paragraph", content: inlineOf(summary!.overview, mentions) });
    for (const topic of summary!.topics ?? []) {
      if (topic.points.length === 0) continue;
      blocks.push(
        heading(3, topic.title.trim() || titles.topic, { startMs: topic.startMs, endMs: topic.endMs }),
        { type: "bulletList", content: topic.points.map(point => listItem(point, mentions)) },
      );
    }
    return { layout: 2, blocks };
  }
  const mentions: Mentions = { legacy: true, names };
  const blocks = SECTIONS.flatMap((section): JSONContent[] => {
    const items = summary?.[section] ?? [];
    return items.length > 0 ? [heading(2, titles.sections[section], { section }), { type: "bulletList", content: items.map(item => listItem(item, mentions)) }] : [];
  });
  return { layout: 1, blocks };
}
