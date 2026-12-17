/**
 * The summary of a past meeting as rich text. Tiptap (ProseMirror) edits it, with the extensions of its StarterKit that a
 * summary needs (paragraphs, headings, bullet lists, bold, italic, links, undo) and three of our own: the source circle,
 * a small inline node that holds the ids of the lines of the transcript that a sentence comes from; the mention, an inline
 * node that holds a voice of the meeting and shows its live name as a chip; and the marks that the redesign adds to the
 * nodes that exist (the time range of a topic, the kind of a point).
 *
 * There are two layouts, and the vault keeps each as one Tiptap document. Layout 2 (summary version 2) is the overview
 * under "Lo importante", then each topic as a third-level heading with its points as a list; a daily with updates by person
 * is the overview, a box of agreements, blockers and open questions (`summaryBox` of `summaryRow`), and each person's
 * updates (`personBlock` of `summaryRow`). Layout 1 (before the redesign)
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
import { drawIcons, h } from "../ui/dom";
import { spotlight } from "../ui/motion";
import type { ContributionKind, LiveItem, LivePoint, LiveReport, LiveSummary, PointKind } from "../bridge/meeting-types";
import { splitSpeakers, tokenOf } from "./speaker-tokens";
import { BOX_ROWS, heading, PERSON_ROWS, SECTIONS, type Layout, type RowKind, type Titles } from "./summary-doc";
import { isVersionTwo } from "./summary-version";
import { foldButton, summaryFolds, toggleFold, type FoldWords } from "./summary-folds";

export { assemble, disassemble, SECTIONS, type Layout, type RowKind, type Section, type Titles } from "./summary-doc";

/** How many points of each kind the summary holds, and its tasks: the line under the overview. */
export type Counts = { decision: number; blocker: number; question: number; tasks: number };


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
  /** The people who share a point of a daily, after it ("Gonzalo y Tú"). */
  shared?(people: string[]): HTMLElement;
  /** The label of a row of a daily, at its left. */
  row?(kind: RowKind): HTMLElement;
  /** The name of a person of a daily, over their rows. */
  person?(person: string): HTMLElement;
  /** The line of counts under the overview, or nothing when every count is zero. */
  counts?(counts: Counts): HTMLElement | null;
  /** The tasks of the meeting, which live outside the editor, for the line of counts. */
  tasks?(): number;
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
  /** Who does what was agreed (a chip), or the control that makes it a task when nobody does yet. */
  owner?(owner: string | null, text: string, sources: number[]): HTMLElement | null;
  /** A line under a point of a daily whose agreement is listed in Acuerdos: its words, and a press that goes there. */
  agreed?(text: string, go: () => void): HTMLElement;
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
      // `anchor` names an agreement of the box of a daily that a line under its point (`ref`) goes to.
      { types: ["listItem"], attributes: { kind: attribute<PointKind>("point"), people: attribute<string[] | null>(null), anchor: attribute<string | null>(null) } },
      // The replies to a point, a list inside its item.
      { types: ["bulletList"], attributes: { replies: { default: false, keepOnSplit: false, rendered: false } } },
      // The part shows in the page (`data-note`), so the line of a missing person reads quieter.
      // A reply says how (`contrib`), and what came of a point says whether it was agreed (`outcome`), who does it (`owner`) or
      // which agreement of the box it is (`ref`).
      { types: ["paragraph"], attributes: {
        note: { default: null, keepOnSplit: false, parseHTML: (element: HTMLElement) => element.getAttribute("data-note"), renderHTML: (attributes: Record<string, unknown>) => (attributes.note ? { "data-note": String(attributes.note) } : {}) },
        contrib: { default: null, keepOnSplit: false, parseHTML: (element: HTMLElement) => element.getAttribute("data-contrib"), renderHTML: (attributes: Record<string, unknown>) => (attributes.contrib ? { "data-contrib": String(attributes.contrib) } : {}) },
        outcome: { default: null, keepOnSplit: false, parseHTML: (element: HTMLElement) => element.getAttribute("data-outcome"), renderHTML: (attributes: Record<string, unknown>) => (attributes.outcome ? { "data-outcome": String(attributes.outcome) } : {}) },
        owner: attribute<string | null>(null), ref: attribute<string | null>(null),
      } },
    ];
  },
});

/** A node view leaves to the editor only what changes inside its content; its label and name belong to the page. */
const ownChange = (content: HTMLElement) => (mutation: ViewMutationRecord): boolean => mutation.type !== "selection" && !content.contains(mutation.target);

/**
 * The head of a part that folds itself (the box, a person): `head` with the chevron before it, and the rows in a body that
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

/** The box of a daily: its rows of agreements, blockers and open questions, under a head that folds them. */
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
      const head = h("div", { class: "summary-box-head", contenteditable: "false" }, h("span", { class: "summary-box-title" }, words));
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

/** A row of a daily: its label at the left and its list. The label is the program's, never text that the person edits. */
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

/** One person of a daily: the name over their rows. `person` is a token (`@{v3}`), or a name once the voices went. */
const personNode = (hooks: EditorHooks) => Node.create({
  name: "personBlock",
  group: "block",
  content: "summaryRow+",
  defining: true,
  addAttributes: () => ({ person: { default: "", parseHTML: (element: HTMLElement) => element.getAttribute("data-person") ?? "", renderHTML: (attributes: { person: string }) => ({ "data-person": attributes.person }) } }),
  parseHTML: () => [{ tag: "div[data-person]", contentElement: ".summary-person-rows" }],
  renderHTML: ({ HTMLAttributes }) => ["div", mergeAttributes({ class: "summary-person" }, HTMLAttributes), ["div", { class: "summary-person-rows" }, 0]],
  addNodeView() {
    return ({ node, view, decorations }) => {
      const person = String(node.attrs.person);
      const rows = h("div", { class: "summary-person-rows" });
      const name = hooks.person?.(person) ?? h("span", {}, person);
      const head = h("div", { class: "summary-person-name", contenteditable: "false" }, name);
      const dom = h("div", { class: "summary-person" });
      const sync = foldingView(hooks, view, () => `person:${person}`, () => name.textContent?.trim() || person, head, dom, rows, foldedBy(decorations));
      return {
        dom, contentDOM: rows, ignoreMutation: ownChange(rows),
        update: (next, nextDecorations) => {
          if (next.type.name !== "personBlock" || String(next.attrs.person) !== person) return false;
          sync(nextDecorations);
          return true;
        },
      };
    };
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
            if (node.type.name === "heading" && Array.isArray(node.attrs.people) && node.attrs.people.length > 0 && hooks.people) {
              const people = node.attrs.people as string[];
              widgets.push(Decoration.widget(pos + node.nodeSize - 1, () => hooks.people!(people), { key: `people:${people.join(",")}`, side: 2, ignoreSelection: true }));
            }
            // A point of a daily that several people share names them after its text.
            if (node.type.name === "listItem" && Array.isArray(node.attrs.people) && node.attrs.people.length > 1 && hooks.shared && state.doc.resolve(pos).node().type.name === "bulletList"
              && state.doc.resolve(pos).depth >= 2 && state.doc.resolve(pos).node(-1).type.name === "summaryRow" && node.firstChild) {
              const people = node.attrs.people as string[];
              widgets.push(Decoration.widget(pos + 1 + node.firstChild.nodeSize, () => hooks.shared!(people), { key: `shared:${people.join(",")}`, side: 1, ignoreSelection: true }));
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
              if (hooks.outcome && node.attrs.outcome !== "listed") widgets.push(Decoration.widget(pos + 1, () => {
                const mark = hooks.outcome!(kind);
                queueMicrotask(drawIcons);
                return mark;
              }, { key: `outcome:${kind}`, side: -1, ignoreSelection: true }));
              const owner = (node.attrs.owner as string | null) ?? null;
              const sources: number[] = [];
              node.descendants(inner => {
                if (inner.type.name === "source") sources.push(...(inner.attrs.ids as number[]));
              });
              if (hooks.owner && kind === "agreed") {
                const text = node.textContent;
                widgets.push(Decoration.widget(pos + node.nodeSize - 1, () => {
                  const control = hooks.owner!(owner, text, sources) ?? h("span", { hidden: true });
                  queueMicrotask(drawIcons);
                  return control;
                }, { key: `owner:${owner ?? ""}:${text}`, side: 2, ignoreSelection: true, stopEvent: () => true }));
              }
            }
            // A line that stands for an agreement of the box: the words of the agreement, never typed twice.
            if (node.type.name === "paragraph" && node.attrs.note === "outcome-ref" && node.attrs.ref && hooks.agreed) {
              const ref = String(node.attrs.ref);
              let text = "";
              let at = -1;
              state.doc.descendants((inner, innerPos) => {
                if (at >= 0) return false;
                if (inner.type.name === "listItem" && inner.attrs.anchor === ref) {
                  text = inner.firstChild?.textContent ?? "";
                  at = innerPos;
                  return false;
                }
                return true;
              });
              widgets.push(Decoration.node(pos, pos + node.nodeSize, { contenteditable: "false" }));
              widgets.push(Decoration.widget(pos + 1, view => {
                const line = hooks.agreed!(text, () => {
                  const target = at >= 0 ? (view.nodeDOM(at) as HTMLElement | null) : null;
                  target?.scrollIntoView({ block: "center", behavior: "smooth" });
                  if (target) spotlight(target);
                });
                queueMicrotask(drawIcons);
                return line;
              }, { key: `agreed:${ref}:${text}`, side: -1, ignoreSelection: true, stopEvent: () => true }));
            }
            if (node.type.name === "paragraph" && node.attrs.note === "absent" && hooks.absent) {
              widgets.push(Decoration.widget(pos + 1, () => {
                const mark = hooks.absent!();
                queueMicrotask(drawIcons);
                return mark;
              }, { key: "absent", side: -1, ignoreSelection: true }));
            }
          });
          // The line of counts under the overview, in a summary by topic (a daily has its box instead).
          let overview = -1;
          let daily = false;
          const counts: Counts = { decision: 0, blocker: 0, question: 0, tasks: hooks.tasks?.() ?? 0 };
          state.doc.descendants((node, pos) => {
            if (node.type.name === "summaryBox" || node.type.name === "personBlock") daily = true;
            if (node.type.name === "paragraph" && node.attrs.note === "overview" && overview < 0) overview = pos + node.nodeSize;
            if (node.type.name === "listItem" && node.attrs.kind in counts && node.attrs.kind !== "tasks") counts[node.attrs.kind as "decision"] += 1;
          });
          if (overview >= 0 && !daily && hooks.counts) {
            const key = `counts:${counts.decision}/${counts.blocker}/${counts.question}/${counts.tasks}`;
            widgets.push(Decoration.widget(overview, () => {
              const line = hooks.counts!(counts) ?? h("span", { hidden: true });
              queueMicrotask(drawIcons);
              return line;
            }, { key, side: 1, ignoreSelection: true }));
          }
          return DecorationSet.create(state.doc, widgets);
        },
      },
    })];
  },
});

export type SummaryEditor = {
  editor: Editor;
  blocks(): JSONContent[];
  /** Draws the decorations again (the tasks, which the line of counts reads, changed). */
  redraw(): void;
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
      redesign, sourceNode(hooks), mentionNode(hooks), boxNode(hooks), rowNode(hooks), personNode(hooks), marks(hooks),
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
    redraw: () => editor.view.dispatch(editor.state.tr.setMeta("addToHistory", false)),
    destroy: () => editor.destroy(),
  };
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

/**
 * Where the agreements of a daily go: an agreed outcome is listed once, in Acuerdos, and the point it came from keeps a
 * line that goes there (`anchor` / `ref`). Without it (a summary by topic) the outcome is a line under its point.
 */
type Agreements = { next: number; items: JSONContent[]; texts: Set<string> };

/** A sentence as it compares with another: the same words, whatever the case, spacing or final stop. */
const sameText = (text: string): string => text.trim().replace(/\s+/g, " ").replace(/[.;:]+$/, "").toLowerCase();

/**
 * Whether an item already shows in the box of a daily (so the section of a person leaves it out): the same words, or the same
 * lines of the transcript (a blocker only: the other kinds say other things from the same lines). An item that has replies or an outcome stays where it is, because those are drawn under it.
 * Defensive until the summary says it itself.
 */
function boxMemory(boxed: readonly { text: string; sources: number[] }[]): (item: LiveReport) => boolean {
  const texts = new Set(boxed.map(one => sameText(one.text)));
  const lines = new Set(boxed.filter(one => one.sources.length > 0).map(one => [...one.sources].sort((a, b) => a - b).join(",")));
  return item => !item.contributions?.length && !item.outcome
    && (texts.has(sameText(item.text)) || (item.kind === "blocker" && item.sources.length > 0 && lines.has([...item.sources].sort((a, b) => a - b).join(","))));
}

/** The replies to a point, and what came of it, as the blocks under its sentence. */
function repliesOf(item: LivePoint | LiveReport, mentions: Mentions, agreements?: Agreements, by?: string | null): JSONContent[] {
  const blocks: JSONContent[] = [];
  const replies = (item.contributions ?? []).filter(reply => reply.text.trim());
  if (replies.length > 0) {
    blocks.push({
      type: "bulletList", attrs: { replies: true },
      content: replies.map(reply => ({
        type: "listItem", attrs: { kind: "point" },
        content: [{ type: "paragraph", attrs: { contrib: reply.kind }, content: [...inlineOf(reply.speaker, mentions), { type: "text", text: " " }, ...inlineOf(reply.text, mentions), ...sourceOf({ sources: reply.sources, unsourced: reply.sources.length === 0 })] }],
      })),
    });
  }
  const outcome = item.outcome;
  if (!outcome?.text.trim()) return blocks;
  const sources = sourceOf({ sources: outcome.sources, unsourced: outcome.sources.length === 0 });
  if (outcome.kind === "agreed" && agreements) {
    const ref = `a${agreements.next++}`;
    agreements.texts.add(sameText(outcome.text));
    // Everyone who brought it there, the author first.
    const people = [...new Set([by, ...replies.map(reply => reply.speaker), outcome.owner].filter((voice): voice is string => !!voice && /^@\{/.test(voice)))];
    agreements.items.push({
      type: "listItem", attrs: { kind: "point", anchor: ref, ...(people.length > 1 ? { people } : {}) },
      // In Acuerdos it is an agreement like the others: no "Quedó:" before it, its owner (or Asignar) after it.
      content: [{ type: "paragraph", attrs: { note: "outcome", outcome: "listed", owner: outcome.owner ?? null }, content: [...inlineOf(outcome.text, mentions), ...sources] }],
    });
    blocks.push({ type: "paragraph", attrs: { note: "outcome-ref", ref } });
    return blocks;
  }
  blocks.push({ type: "paragraph", attrs: { note: "outcome", outcome: outcome.kind, owner: outcome.owner ?? null }, content: [...inlineOf(outcome.text, mentions), ...sources] });
  return blocks;
}

/** One sentence of the model's summary as a list item: its text, then the circle of its sources, then its replies. */
function listItem(item: LiveItem | LivePoint | LiveReport, mentions: Mentions, inRow = false, agreements?: Agreements, by?: string | null): JSONContent {
  // A row of a daily says what its points are, so they carry no mark of their own.
  const kind = "kind" in item && !inRow ? item.kind : "point";
  const people = "people" in item && item.people && item.people.length > 1 ? { people: item.people } : {};
  const more = "contributions" in item || "outcome" in item ? repliesOf(item as LivePoint | LiveReport, mentions, agreements, by ?? ("author" in item ? item.author : null)) : [];
  return { type: "listItem", attrs: { kind, ...people }, content: [{ type: "paragraph", content: [...inlineOf(item.text, mentions), ...sourceOf(item)] }, ...more] };
}

const list = (items: JSONContent[]): JSONContent => ({ type: "bulletList", content: items });
const row = (kind: RowKind, items: JSONContent[]): JSONContent => ({ type: "summaryRow", attrs: { row: kind }, content: [list(items)] });

/** The line of a person who was missing: the name, then why when the lines say it, then the circle of its sources. */
const absentLine = (absent: NonNullable<LiveSummary["absent"]>[number]): JSONContent => ({
  type: "paragraph", attrs: { note: "absent" },
  content: [{ type: "text", text: absent.reason ? `${absent.name}, ${absent.reason}` : absent.name }, ...sourceOf({ sources: absent.sources, unsourced: absent.sources.length === 0 })],
});

/**
 * The blocks of the summary that the model wrote, and the layout they are in. Parts with nothing in them are not there:
 * no heading over an empty list. `names` are the names of the voices, for the old text that has names in place of tokens.
 * With `daily`, a summary with updates by person reads by person (the box, then each person); any other reads by topic.
 */
export function fromSummary(summary: LiveSummary | null, titles: Titles, names: ReadonlyMap<string, string>, daily = false): { layout: Layout; blocks: JSONContent[] } {
  if (isVersionTwo(summary)) {
    const mentions: Mentions = { legacy: false };
    const blocks: JSONContent[] = [];
    if (summary!.overview) blocks.push(heading(2, titles.overview), { type: "paragraph", attrs: { note: "overview" }, content: inlineOf(summary!.overview, mentions) });
    const absent = (summary!.absent ?? []).map(absentLine);
    const people = (summary!.byPerson ?? []).filter(person => person.items.length > 0);
    if (daily && people.length > 0) {
      const points = (summary!.topics ?? []).flatMap(topic => topic.points);
      const agreements: Agreements = { next: 1, items: [], texts: new Set() };
      // The people first, so their agreements join Acuerdos in the order of the meeting; the box goes before them.
      const persons: JSONContent[] = [];
      const inBox = boxMemory([...points.filter(point => point.kind !== "point"), ...(summary!.team ?? [])]);
      for (const person of people) {
        // An item the box already shows (`boxed`, or the same words or lines: see `boxMemory`) leaves its text out of the person; what
        // came of it still goes to Acuerdos, so it is built all the same.
        const own = PERSON_ROWS.map(kind => [kind, person.items.filter(item => item.kind === kind)] as const).filter(([, of]) => of.length > 0)
          .map(([kind, of]) => row(kind, of.flatMap(item => {
            const built = listItem(item, mentions, true, agreements, person.person);
            return item.boxed === true || inBox(item) ? [] : [built];
          }))).filter(one => (one.content?.[0]?.content ?? []).length > 0)
        // A person whose every item is in the box has nothing left to say there.
        if (own.length > 0) persons.push({ type: "personBlock", attrs: { person: person.person }, content: own });
      }
      // The points of the box keep what came of them under them: listing it again in Acuerdos, just above, would say it twice.
      const team = (summary!.team ?? []).map(point => listItem(point, mentions, true, undefined, null));
      const box: Record<Exclude<(typeof BOX_ROWS)[number], "team">, PointKind> = { decisions: "decision", blockers: "blocker", questions: "question" };
      const rows = BOX_ROWS.map(kind => [kind, kind === "team" ? team : [
        // An agreement that also came as a point of its own is listed once: as what came of its point, with its people.
        ...points.filter(point => point.kind === box[kind] && !(kind === "decisions" && agreements.texts.has(sameText(point.text)))).map(point => listItem(point, mentions, true, agreements)),
        ...(kind === "decisions" ? agreements.items : []),
      ]] as const).filter(([, of]) => of.length > 0).map(([kind, of]) => row(kind, [...of]));
      if (rows.length > 0) blocks.push({ type: "summaryBox", content: rows });
      blocks.push(heading(2, titles.byPerson ?? ""), ...persons);
      blocks.push(...absent);
      return { layout: 2, blocks };
    }
    blocks.push(...absent);
    for (const topic of summary!.topics ?? []) {
      if (topic.points.length === 0) continue;
      blocks.push(
        heading(3, topic.title.trim() || titles.topic, { startMs: topic.startMs, endMs: topic.endMs, ...(topic.people && topic.people.length > 0 ? { people: topic.people } : {}) }),
        list(topic.points.map(point => listItem(point, mentions))),
      );
    }
    return { layout: 2, blocks };
  }
  const mentions: Mentions = { legacy: true, names };
  const blocks = SECTIONS.flatMap((section): JSONContent[] => {
    const items = summary?.[section] ?? [];
    return items.length > 0 ? [heading(2, titles.sections[section], { section }), list(items.map(item => listItem(item, mentions)))] : [];
  });
  return { layout: 1, blocks };
}
