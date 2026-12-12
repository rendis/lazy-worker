/**
 * The summary of a past meeting as rich text. Tiptap (ProseMirror) edits it, with the extensions of its StarterKit that a
 * summary needs (paragraphs, bullet lists, bold, italic, links, undo) and one of our own: the source marker, a small
 * inline node that holds the ids of the lines of the transcript that an item comes from.
 *
 * The summary has three sections that the person edits: Decisiones, Preguntas abiertas and Puntos clave. Each is one
 * editor under its own heading, so the pending items (a structured list, `meeting-tasks.ts`) sit between them as in the
 * mockup. The vault keeps all three as one Tiptap document: a heading, then the blocks of the section, three times in
 * a fixed order. `assemble` and `disassemble` convert between that document and the editors, and `fromSummary` makes
 * the first document from the summary that the model wrote. The text of a meeting is only ever set as text nodes here.
 *
 * Source: https://tiptap.dev/docs/editor/getting-started/install/vanilla-javascript (Editor, StarterKit) and
 * https://tiptap.dev/docs/editor/extensions/custom-extensions (a custom inline atom node).
 */
import { Editor, Extension, mergeAttributes, Node, type JSONContent } from "@tiptap/core";
import { Plugin, PluginKey } from "@tiptap/pm/state";
import { Decoration, DecorationSet } from "@tiptap/pm/view";
import StarterKit from "@tiptap/starter-kit";
import type { LiveItem, LiveSummary } from "./meeting-live";

export const SECTIONS = ["decisions", "questions", "keyPoints"] as const;
export type Section = (typeof SECTIONS)[number];

/** The marker after an item of the summary. Its ids are lines of the transcript. It has no text of its own. */
const Source = Node.create({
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
});

/** Renders the evidence underneath each summary item that carries source markers. */
export type ItemSource = (ids: number[], unsourced: boolean) => HTMLElement | undefined;

const itemSources = (source: ItemSource) => Extension.create({
  name: "itemSources",
  addProseMirrorPlugins() {
    return [new Plugin({
      key: new PluginKey("itemSources"),
      props: {
        decorations: state => {
          const widgets: Decoration[] = [];
          state.doc.descendants((node, pos, parent) => {
            if (node.type.name !== "listItem" && !(node.type.name === "paragraph" && parent?.type.name !== "listItem")) return;
            const ids: number[] = [];
            let unsourced = false;
            // Each nested bullet carries its own sources. Only inspect the direct text of this item.
            node.forEach(child => {
              if (child.type.name === "source") {
                ids.push(...(child.attrs.ids as number[]));
                unsourced ||= child.attrs.unsourced;
              } else if (child.type.name === "paragraph") {
                child.forEach(mark => {
                  if (mark.type.name === "source") {
                    ids.push(...(mark.attrs.ids as number[]));
                    unsourced ||= mark.attrs.unsourced;
                  }
                });
              }
            });
            if (ids.length === 0 && !unsourced) return;
            const at = pos + node.nodeSize - 1;
            const key = `source:${ids.join(",")}:${unsourced}`;
            widgets.push(Decoration.widget(at, () => source(ids, unsourced) ?? document.createElement("span"), {
              key, side: 1, ignoreSelection: true,
              stopEvent: event => event.type !== "wheel",
            }));
          });
          return DecorationSet.create(state.doc, widgets);
        },
      },
    })];
  },
});

export type SectionEditor = {
  editor: Editor;
  blocks(): JSONContent[];
  destroy(): void;
};

/**
 * One editor for one section, in `host`. `onEdit` runs for each change that the person makes, never for the first
 * content. With `editable` false (a window that reads another device's meeting) nobody can type.
 */
export function sectionEditor(host: HTMLElement, blocks: JSONContent[], editable: boolean, label: string, onEdit: () => void, source?: ItemSource): SectionEditor {
  const editor = new Editor({
    element: host,
    editable,
    extensions: [
      // Only what a summary needs. A pasted picture, a heading or a table has no place in it.
      StarterKit.configure({
        heading: false, blockquote: false, codeBlock: false, code: false, horizontalRule: false, orderedList: false, strike: false, underline: false,
        link: { openOnClick: false, autolink: true, HTMLAttributes: { rel: "noopener noreferrer nofollow", target: null } },
      }),
      Source,
      ...(source ? [itemSources(source)] : []),
    ],
    content: { type: "doc", content: blocks.length > 0 ? blocks : [emptyList()] },
    editorProps: { attributes: { class: "doc-prose", "aria-label": label, role: "textbox", "aria-multiline": "true", spellcheck: "true" } },
    // The page styles the editor itself (`meeting-document.css`), and the policy of the app lets no code add a style.
    injectCSS: false,
    onUpdate: ({ transaction }) => {
      if (transaction.docChanged) onEdit();
    },
  });
  return { editor, blocks: () => (editor.getJSON().content ?? []) as JSONContent[], destroy: () => editor.destroy() };
}

const emptyList = (): JSONContent => ({ type: "bulletList", content: [{ type: "listItem", content: [{ type: "paragraph" }] }] });

/** One item of the model's summary as a list item: its text, then the marker of its sources. */
function listItem(item: LiveItem): JSONContent {
  const content: JSONContent[] = [{ type: "text", text: item.text }];
  if (item.sources.length > 0 || item.unsourced) content.push({ type: "source", attrs: { ids: item.sources, unsourced: item.sources.length === 0 } });
  return { type: "listItem", content: [{ type: "paragraph", content }] };
}

/** The blocks of a section, made from the summary that the model wrote. An empty section keeps one empty item to type into. */
export function fromSummary(summary: LiveSummary | null, section: Section): JSONContent[] {
  const items = summary?.[section] ?? [];
  return items.length > 0 ? [{ type: "bulletList", content: items.map(listItem) }] : [emptyList()];
}

const heading = (text: string): JSONContent => ({ type: "heading", attrs: { level: 2 }, content: [{ type: "text", text }] });

/** The three sections as the one document that the vault keeps. `titles` are the headings in the language of the moment. */
export function assemble(sections: Record<Section, JSONContent[]>, titles: Record<Section, string>): string {
  return JSON.stringify({ type: "doc", content: SECTIONS.flatMap(section => [heading(titles[section]), ...sections[section]]) });
}

/** The blocks of each section of a saved document, found by the order of its headings. A damaged document gives empty sections. */
export function disassemble(saved: string): Record<Section, JSONContent[]> {
  const sections: Record<Section, JSONContent[]> = { decisions: [], questions: [], keyPoints: [] };
  let at = -1;
  try {
    const doc = JSON.parse(saved) as JSONContent;
    for (const node of doc.content ?? []) {
      if (node.type === "heading") at += 1;
      else if (at >= 0 && at < SECTIONS.length) sections[SECTIONS[at]].push(node);
    }
  } catch {
    // The document stays in the vault as it is; the sections only show empty.
  }
  for (const section of SECTIONS) if (sections[section].length === 0) sections[section] = [emptyList()];
  return sections;
}
