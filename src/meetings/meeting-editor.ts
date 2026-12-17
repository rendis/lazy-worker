/**
 * The summary of a past meeting as rich text. Tiptap (ProseMirror) edits it, with the extensions of its StarterKit that a
 * summary needs (paragraphs, headings, bullet lists, bold, italic, links, undo) and three of our own: the source circle,
 * a small inline node that holds the ids of the lines of the transcript that a sentence comes from; the mention, an inline
 * node that holds a voice of the meeting and shows its live name as a chip; and the marks that the redesign adds to the
 * nodes that exist (the time range of a topic, the kind of a point).
 *
 * There are two layouts, and the vault keeps each as one Tiptap document. Layout 2 (summary version 2) is the overview, each
 * person's updates (`personBlock` of `summaryRow`), the box of agreements, blockers and open questions (`summaryBox` of
 * `summaryRow`), and each topic as a third-level heading with its points as a list. The page shows its parts apart
 * (`summary-page.ts`), each one in an editor of its own. Layout 1 (before the redesign)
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
import { Decoration, DecorationSet, type EditorView, type ViewMutationRecord } from "@tiptap/pm/view";
import StarterKit from "@tiptap/starter-kit";
import { drawIcons, h, icon } from "../ui/dom";
import type { ContributionKind, PointKind } from "../bridge/meeting-types";
import { tokenOf } from "./speaker-tokens";
import type { RowKind } from "./summary-doc";
import { foldButton, summaryFolds, toggleFold, type FoldWords } from "./summary-folds";

export { assemble, disassemble, SECTIONS, type Layout, type RowKind, type Section, type Titles } from "./summary-doc";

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
  /** A person inside a sentence, as plain words (the short name). Without it a person is a chip. */
  word?(voice: string): HTMLElement;
  /** The people who spoke in a topic, beside its title. */
  people?(people: string[]): HTMLElement;
  /** Who a blocker stops, after it ("Esteban y Tú"). */
  shared?(people: string[]): HTMLElement;
  /** The label of a row of the summary, at its left. */
  row?(kind: RowKind): HTMLElement;
  /** The mark at the start of each item of a row: what it is, in the box and in the card of a person. */
  item?(kind: RowKind): HTMLElement | null;
  /** The mark before the line of a person who was missing. */
  absent?(): HTMLElement;
  /** The words of the chevrons that fold the parts of the summary. Without them nothing folds. */
  folds?: FoldWords;
  /** The avatar of a person who replied to a point, at the start of their line. */
  avatar?(voice: string): HTMLElement;
  /** How a person replied ("recomienda:"), after their name. */
  verb?(kind: ContributionKind): HTMLElement;
  /** The mark before what came of a point: "→ Quedó:" when agreed, "Por definir" when open. */
  outcome?(kind: "agreed" | "open"): HTMLElement;
  /** Who sees to an item of the box (a chip), or, for what was agreed, the control that makes it a task when nobody does yet. */
  owner?(owner: string | null, text: string, sources: number[]): HTMLElement | null;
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
      dom: hooks.word?.(node.attrs.voice as string) ?? hooks.chip?.(node.attrs.voice as string) ?? h("span", {}, tokenOf(node.attrs.voice as string)),
      stopEvent: () => true,
      ignoreMutation: () => true,
    });
  },
});

/**
 * What the redesign adds to nodes of the StarterKit: the time range and the people of a topic, the section of layout 1, the
 * kind of a point and the people who share it, and the part a paragraph plays (the overview, a person who was missing).
 */
const redesign = Extension.create({
  name: "redesign",
  addGlobalAttributes() {
    const attribute = <T>(fallback: T) => ({ default: fallback, rendered: false, keepOnSplit: false });
    return [
      { types: ["heading"], attributes: { startMs: attribute<number | null>(null), endMs: attribute<number | null>(null), section: attribute<string | null>(null), people: attribute<string[] | null>(null) } },
      { types: ["listItem"], attributes: { kind: attribute<PointKind>("point"), people: attribute<string[] | null>(null) } },
      // The replies to a point, a list inside its item.
      { types: ["bulletList"], attributes: { replies: { default: false, keepOnSplit: false, rendered: false } } },
      // The part shows in the page (`data-note`), so the line of a missing person reads quieter.
      // A reply says how (`contrib`), and what came of a point says whether it was agreed (`outcome`) and who does it (`owner`).
      { types: ["paragraph"], attributes: {
        note: { default: null, keepOnSplit: false, parseHTML: (element: HTMLElement) => element.getAttribute("data-note"), renderHTML: (attributes: Record<string, unknown>) => (attributes.note ? { "data-note": String(attributes.note) } : {}) },
        contrib: { default: null, keepOnSplit: false, parseHTML: (element: HTMLElement) => element.getAttribute("data-contrib"), renderHTML: (attributes: Record<string, unknown>) => (attributes.contrib ? { "data-contrib": String(attributes.contrib) } : {}) },
        outcome: { default: null, keepOnSplit: false, parseHTML: (element: HTMLElement) => element.getAttribute("data-outcome"), renderHTML: (attributes: Record<string, unknown>) => (attributes.outcome ? { "data-outcome": String(attributes.outcome) } : {}) },
        owner: attribute<string | null>(null),
      } },
    ];
  },
});

/** A node view leaves to the editor only what changes inside its content; its label and name belong to the page. */
const ownChange = (content: HTMLElement) => (mutation: ViewMutationRecord): boolean => mutation.type !== "selection" && !content.contains(mutation.target);

/**
 * The head of a part that folds itself (the box): `head` with the chevron before it, and the rows in a body that
 * the editor owns. The chevron reads the fold from the decorations (`summary-folds.ts`) each time they change.
 */
function foldingView(hooks: EditorHooks, view: EditorView, key: () => string, label: () => string, head: HTMLElement, dom: HTMLElement, body: HTMLElement, folded: boolean) {
  const chevron = () => (hooks.folds ? foldButton(hooks.folds, label(), folded, () => toggleFold(view, key())) : null);
  const slot = h("span", { class: "summary-fold-slot", contenteditable: "false" }, chevron() ?? "");
  head.prepend(slot);
  body.classList.add("summary-fold-body");
  dom.append(head, body);
  return (decorations: readonly Decoration[]): void => {
    const now = decorations.some(decoration => (decoration.spec as { folded?: boolean }).folded === true);
    if (now === folded) return;
    folded = now;
    slot.replaceChildren(chevron() ?? "");
  };
}

const foldedBy = (decorations: readonly Decoration[]) => decorations.some(decoration => (decoration.spec as { folded?: boolean }).folded === true);

/** The box of the summary: its rows of agreements, blockers and open questions, under a head that folds them. */
const boxNode = (hooks: EditorHooks) => Node.create({
  name: "summaryBox",
  group: "block",
  content: "summaryRow+",
  defining: true,
  parseHTML: () => [{ tag: "div[data-summary-box]", contentElement: ".summary-box-rows" }],
  renderHTML: ({ HTMLAttributes }) => ["div", mergeAttributes({ "data-summary-box": "", class: "summary-box" }, HTMLAttributes), ["div", { class: "summary-box-rows" }, 0]],
  addNodeView() {
    return ({ view, decorations }) => {
      const dom = h("div", { class: "summary-box", "data-summary-box": "" });
      const rows = h("div", { class: "summary-box-rows" });
      const words = hooks.folds?.box ?? "";
      const head = h("div", { class: "summary-box-head", contenteditable: "false" }, h("h2", { class: "summary-box-title" }, icon("list-checks"), words));
      const sync = foldingView(hooks, view, () => "box", () => words, head, dom, rows, foldedBy(decorations));
      return {
        dom, contentDOM: rows, ignoreMutation: ownChange(rows),
        update: (next, nextDecorations) => {
          if (next.type.name !== "summaryBox") return false;
          sync(nextDecorations);
          return true;
        },
      };
    };
  },
});

/** A row of the summary: its label at the left and its list. The label is the program's, never text that the person edits. */
const rowNode = (hooks: EditorHooks) => Node.create({
  name: "summaryRow",
  content: "bulletList",
  defining: true,
  addAttributes: () => ({ row: { default: "done", parseHTML: (element: HTMLElement) => element.getAttribute("data-row"), renderHTML: (attributes: { row: string }) => ({ "data-row": attributes.row }) } }),
  parseHTML: () => [{ tag: "div[data-row]", contentElement: ".summary-row-body" }],
  renderHTML: ({ HTMLAttributes }) => ["div", mergeAttributes({ class: "summary-row" }, HTMLAttributes), ["div", { class: "summary-row-body" }, 0]],
  addNodeView() {
    return ({ node }) => {
      const body = h("div", { class: "summary-row-body" });
      const label = hooks.row?.(node.attrs.row as RowKind) ?? h("span", {}, String(node.attrs.row));
      queueMicrotask(drawIcons);
      // The label is drawn by the page (its icon, a rename): the editor reads only the changes inside the list.
      return { dom: h("div", { class: "summary-row", "data-row": String(node.attrs.row) }, h("div", { class: "summary-row-label", contenteditable: "false" }, label), body), contentDOM: body, ignoreMutation: ownChange(body) };
    };
  },
});

/** What the summary says of a person, in their card, which shows the name. `person` is a token (`@{v3}`), or a name once the voices went. */
const personNode = Node.create({
  name: "personBlock",
  group: "block",
  content: "summaryRow+",
  defining: true,
  addAttributes: () => ({ person: { default: "", parseHTML: (element: HTMLElement) => element.getAttribute("data-person") ?? "", renderHTML: (attributes: { person: string }) => ({ "data-person": attributes.person }) } }),
  parseHTML: () => [{ tag: "div[data-person]" }],
  renderHTML: ({ HTMLAttributes }) => ["div", mergeAttributes({ class: "summary-person" }, HTMLAttributes), 0],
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
          state.doc.descendants((node, pos, parent) => {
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
            if (node.type.name === "heading" && Array.isArray(node.attrs.people) && node.attrs.people.length > 0 && hooks.people) {
              const people = node.attrs.people as string[];
              widgets.push(Decoration.widget(pos + node.nodeSize - 1, () => hooks.people!(people), { key: `people:${people.join(",")}`, side: 2, ignoreSelection: true }));
            }
            // An item of a row says what it is, and a blocker who it stops after its text.
            if (node.type.name === "listItem" && node.firstChild) {
              const at = state.doc.resolve(pos);
              const row = at.depth >= 2 && at.node().type.name === "bulletList" && at.node(-1).type.name === "summaryRow" ? at.node(-1) : null;
              if (row && hooks.item) {
                const kind = row.attrs.row as RowKind;
                widgets.push(Decoration.widget(pos + 2, () => {
                  const mark = hooks.item!(kind) ?? h("span", { hidden: true });
                  queueMicrotask(drawIcons);
                  return mark;
                }, { key: `item:${kind}`, side: -2, ignoreSelection: true }));
              }
              if (row && Array.isArray(node.attrs.people) && node.attrs.people.length > 0 && hooks.shared) {
                const people = node.attrs.people as string[];
                widgets.push(Decoration.widget(pos + node.firstChild.nodeSize, () => hooks.shared!(people), { key: `shared:${people.join(",")}`, side: 1, ignoreSelection: true }));
              }
            }
            // A reply: the avatar before the name, and how the person replied after it.
            if (node.type.name === "paragraph" && node.attrs.contrib && node.firstChild?.type.name === "mention") {
              const voice = String(node.firstChild.attrs.voice);
              const kind = node.attrs.contrib as ContributionKind;
              if (hooks.avatar) widgets.push(Decoration.widget(pos + 1, () => hooks.avatar!(voice), { key: `avatar:${voice}`, side: -1, ignoreSelection: true }));
              if (hooks.verb) widgets.push(Decoration.widget(pos + 1 + node.firstChild.nodeSize, () => hooks.verb!(kind), { key: `verb:${kind}`, side: 1, ignoreSelection: true }));
            }
            // What came of a point: its mark before, and who does it after.
            if (node.type.name === "paragraph" && node.attrs.note === "outcome") {
              const kind = node.attrs.outcome === "open" ? "open" : "agreed";
              // A question that stayed open says so once, on its point: the line under it adds what is missing.
              const said = kind === "open" && parent?.type.name === "listItem" && parent.attrs.kind === "question";
              if (hooks.outcome && node.attrs.outcome !== "listed" && !said) widgets.push(Decoration.widget(pos + 1, () => {
                const mark = hooks.outcome!(kind);
                queueMicrotask(drawIcons);
                return mark;
              }, { key: `outcome:${kind}`, side: -1, ignoreSelection: true }));
              const owner = (node.attrs.owner as string | null) ?? null;
              const sources: number[] = [];
              node.descendants(inner => {
                if (inner.type.name === "source") sources.push(...(inner.attrs.ids as number[]));
              });
              if (hooks.owner && (kind === "agreed" || owner)) {
                const text = node.textContent;
                widgets.push(Decoration.widget(pos + node.nodeSize - 1, () => {
                  const control = hooks.owner!(owner, text, sources) ?? h("span", { hidden: true });
                  queueMicrotask(drawIcons);
                  return control;
                }, { key: `owner:${owner ?? ""}:${text}`, side: 2, ignoreSelection: true, stopEvent: () => true }));
              }
            }
            if (node.type.name === "paragraph" && node.attrs.note === "absent" && hooks.absent) {
              widgets.push(Decoration.widget(pos + 1, () => {
                const mark = hooks.absent!();
                queueMicrotask(drawIcons);
                return mark;
              }, { key: "absent", side: -1, ignoreSelection: true }));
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
      redesign, sourceNode(hooks), mentionNode(hooks), boxNode(hooks), rowNode(hooks), personNode, marks(hooks),
      ...(hooks.folds ? [summaryFolds(hooks.folds)] : []),
    ],
    content: { type: "doc", content: blocks.length > 0 ? blocks : [{ type: "paragraph" }] },
    editorProps: { attributes: { class: "doc-prose", "aria-label": label, role: "textbox", "aria-multiline": "true", spellcheck: "true" } },
    // The page styles the editor itself (`meeting-document.css`), and the policy of the app lets no code add a style.
    injectCSS: false,
    onUpdate: ({ transaction }) => {
      if (transaction.docChanged) onEdit();
    },
  });
  return {
    editor,
    blocks: () => (editor.getJSON().content ?? []) as JSONContent[],
    destroy: () => editor.destroy(),
  };
}
