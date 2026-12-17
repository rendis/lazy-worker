/**
 * The parts of a summary fold under their headings: a chevron before a heading hides what follows it, up to the next
 * heading (or the box of a daily); the box and each person of a daily fold their own rows.
 * Folding never changes the document: it is a decoration (`data-folded`), so nothing of it is saved with the summary.
 *
 * What stays folded across meetings is the kind of a part (the overview, "Por persona", the box, a section of layout 1),
 * kept in web storage as those words only, never text of a meeting (`scripts/check-meeting-leak.mjs`). A topic or a
 * person folds for as long as the document is open.
 *
 * Source: https://prosemirror.net/docs/ref/#view.Decoration^node (node attributes), ^widget (the chevron), and plugin
 * state with transaction metadata (https://prosemirror.net/docs/ref/#state.PluginSpec.state).
 */
import { Extension } from "@tiptap/core";
import type { Node as Doc } from "@tiptap/pm/model";
import { Plugin, PluginKey, type EditorState } from "@tiptap/pm/state";
import { Decoration, DecorationSet, type EditorView } from "@tiptap/pm/view";
import { drawIcons, h, icon } from "../ui/dom";
import { durations, easing, still } from "../ui/motion";

const STORE = "lazy-worker-meetings-folds";
/** The kinds of parts whose fold is remembered. Anything else (a topic, a person) is folded only in memory. */
const KEPT = /^(overview|byPerson|box|section:\w+)$/;

function keptFolds(): Set<string> {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(STORE) ?? "[]");
    return new Set(Array.isArray(value) ? value.filter((key): key is string => typeof key === "string" && KEPT.test(key)) : []);
  } catch {
    return new Set();
  }
}

function keepFolds(folded: ReadonlySet<string>): void {
  try {
    localStorage.setItem(STORE, JSON.stringify([...folded].filter(key => KEPT.test(key))));
  } catch {
    // Storage can be unavailable: the fold still holds while the document is open.
  }
}

export type FoldWords = { open(section: string): string; close(section: string): string; box: string; replies(count: number): string };

/** More replies than this under a point start folded, as "N aportes". */
const OPEN_REPLIES = 2;
/** A list of replies folds the other way: folded until the person opens it, for as long as the document is open. */
const invertedKey = (key: string) => key.startsWith("replies:");
const shutIn = (folded: ReadonlySet<string>, key: string) => (invertedKey(key) ? !folded.has(key) : folded.has(key));

/** A part that folds: its key, where its control goes, and the nodes it hides (top-level positions). */
type Part = { key: string; at: number; label: string; count?: number; self?: { pos: number; size: number }; hides: { pos: number; size: number }[] };

/** The parts of a document, in order. */
function partsOf(doc: Doc): Part[] {
  const children: { node: Doc; pos: number }[] = [];
  doc.forEach((node, offset) => children.push({ node, pos: offset }));
  const parts: Part[] = [];
  let topic = 0;
  children.forEach(({ node, pos }, index) => {
    if (node.type.name === "heading") {
      const level = node.attrs.level as number;
      const next = children[index + 1]?.node;
      const key = typeof node.attrs.section === "string" ? `section:${node.attrs.section}`
        : level === 2 ? (next?.type.name === "paragraph" && next.attrs.note === "overview" ? "overview" : "byPerson")
          : `topic:${topic++}`;
      const hides: Part["hides"] = [];
      for (const after of children.slice(index + 1)) {
        if (after.node.type.name === "summaryBox") break;
        // Topics have no heading over them, so the overview stops at the first one too.
        if (after.node.type.name === "heading") break;
        hides.push({ pos: after.pos, size: after.node.nodeSize });
      }
      if (hides.length > 0) parts.push({ key, at: pos + 1, label: node.textContent, hides });
    } else if (node.type.name === "summaryBox" || node.type.name === "personBlock") {
      const key = node.type.name === "summaryBox" ? "box" : `person:${String(node.attrs.person)}`;
      parts.push({ key, at: pos, label: "", self: { pos, size: node.nodeSize }, hides: [] });
    }
  });
  // The replies under a point, wherever the point is.
  let replies = 0;
  doc.descendants((node, pos) => {
    if (node.type.name !== "bulletList" || node.attrs.replies !== true) return true;
    const key = `replies:${replies++}`;
    if (node.childCount > OPEN_REPLIES) parts.push({ key, at: pos, label: "", count: node.childCount, hides: [{ pos, size: node.nodeSize }] });
    return false;
  });
  return parts;
}

const foldKey = new PluginKey<Set<string>>("summaryFolds");

/** Whether a part is folded now. */
export const isFolded = (state: EditorState, key: string): boolean => shutIn(foldKey.getState(state) ?? new Set(), key);

/**
 * Folds or opens a part, with motion: what it hides closes to nothing before the decoration lands, and opens from nothing
 * after. Reduced motion, or a page that is not shown, changes it at once.
 */
export function toggleFold(view: EditorView, key: string): void {
  const folding = !isFolded(view.state, key);
  const part = partsOf(view.state.doc).find(one => one.key === key);
  const dom = (pos: number) => view.nodeDOM(pos) as HTMLElement | null;
  const targets = (): HTMLElement[] => {
    if (!part) return [];
    if (part.self) return [...(dom(part.self.pos)?.querySelectorAll<HTMLElement>(":scope > .summary-fold-body") ?? [])];
    return part.hides.map(one => dom(one.pos)).filter((node): node is HTMLElement => node instanceof HTMLElement);
  };
  const apply = () => view.dispatch(view.state.tr.setMeta(foldKey, key).setMeta("addToHistory", false));
  const moving = targets().filter(node => !still(node));
  const timing = { duration: durations.move, easing };
  if (folding) {
    if (moving.length === 0) return apply();
    let done = false;
    const animations = moving.map(node => node.animate([{ height: `${node.offsetHeight}px`, opacity: 1, overflow: "hidden" }, { height: "0px", opacity: 0, overflow: "hidden", marginBlock: "0px", paddingBlock: "0px" }], { ...timing, fill: "forwards" }));
    const end = () => {
      if (done) return;
      done = true;
      apply();
      for (const animation of animations) animation.cancel();
    };
    void Promise.all(animations.map(animation => animation.finished)).then(end, end);
    window.setTimeout(end, durations.move + 80);
    return;
  }
  apply();
  for (const node of targets()) {
    if (still(node)) continue;
    node.animate([{ height: "0px", opacity: 0, overflow: "hidden" }, { height: `${node.offsetHeight}px`, opacity: 1, overflow: "hidden" }], timing);
  }
}

/** The chevron of a part: a button whose state reads `aria-expanded`, with the words of what it folds. */
export function foldButton(words: FoldWords, label: string, folded: boolean, onPress: () => void): HTMLElement {
  const button = h("button", {
    type: "button", class: "summary-fold", contenteditable: "false", "aria-expanded": String(!folded),
    "aria-label": folded ? words.open(label) : words.close(label), title: folded ? words.open(label) : words.close(label),
  }, icon("chevron-down"));
  // The editor would take the press as a place for the caret.
  button.addEventListener("mousedown", event => event.preventDefault());
  button.addEventListener("click", event => {
    event.preventDefault();
    event.stopPropagation();
    onPress();
  });
  queueMicrotask(drawIcons);
  return button;
}

/** The control of the replies of a point: "3 aportes" with a chevron, under the point. */
function repliesButton(words: FoldWords, count: number, folded: boolean, onPress: () => void): HTMLElement {
  const label = words.replies(count);
  const button = foldButton(words, label, folded, onPress);
  button.classList.add("summary-replies-toggle");
  button.append(h("span", {}, label));
  return button;
}

/** The extension: its state is the set of folded parts; its decorations, the chevrons and what they hide. */
export const summaryFolds = (words: FoldWords) => Extension.create({
  name: "summaryFolds",
  addProseMirrorPlugins() {
    return [new Plugin<Set<string>>({
      key: foldKey,
      state: {
        init: () => keptFolds(),
        apply(tr, folded) {
          const key = tr.getMeta(foldKey) as string | undefined;
          if (!key) return folded;
          const next = new Set(folded);
          if (next.has(key)) next.delete(key);
          else next.add(key);
          if (KEPT.test(key)) keepFolds(next);
          return next;
        },
      },
      props: {
        decorations: state => {
          const folded = foldKey.getState(state) ?? new Set<string>();
          const decorations: Decoration[] = [];
          for (const part of partsOf(state.doc)) {
            const shut = shutIn(folded, part.key);
            if (part.self) {
              // The box and a person draw their own chevron (`summaryBox`, `personBlock`); the decoration tells them the state.
              if (shut) decorations.push(Decoration.node(part.self.pos, part.self.pos + part.self.size, { "data-shut": "" }, { folded: true }));
              continue;
            }
            const press = (view: EditorView) => () => toggleFold(view, part.key);
            decorations.push(Decoration.widget(part.at, view => (part.count === undefined ? foldButton(words, part.label, shut, press(view)) : repliesButton(words, part.count, shut, press(view))), {
              key: `fold:${part.key}:${shut}:${part.label}:${part.count ?? ""}`, side: -1, ignoreSelection: true, stopEvent: () => true,
            }));
            if (shut) for (const one of part.hides) decorations.push(Decoration.node(one.pos, one.pos + one.size, { "data-folded": "" }));
          }
          return DecorationSet.create(state.doc, decorations);
        },
      },
    })];
  },
});
