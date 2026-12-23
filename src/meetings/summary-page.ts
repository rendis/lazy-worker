import "./summary-page.css";
import type { JSONContent } from "@tiptap/core";
import type { MeetingTask } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { disclosure, fill, h, icon, setText } from "../ui/dom";
import { durations, easing, enterNode, setHidden, still } from "../ui/motion";
import { iconButton } from "../ui/ui";
import { summaryEditor, type EditorHooks, type SummaryEditor } from "./meeting-editor";
import { foldName, mountTasks, type TaskRow } from "./meeting-tasks";
import type { People } from "./speaker-chips";
import { tokenOf, voiceOfToken } from "./speaker-tokens";
import { centerOf, joinParts, splitParts, topicNames } from "./summary-blocks";
import type { Layout, RowKind, Titles } from "./summary-doc";
import { keptFold, keepFold } from "./summary-folds";

/**
 * The summary of a meeting as the page shows it, in five parts: the two lines that matter, what is on the person at the
 * device, what is on everyone else, what was decided and what is left, and the detail by topic (folded). The type of the
 * meeting only changes which part comes first after the person's own (`centerOf`) and what it is called.
 *
 * Each part of the text is an editor of its own, over the blocks of one document (`splitParts`, `joinParts`), so the vault
 * keeps what it always kept. The cards hold two things: the tasks of their person (`meeting-tasks.ts`) and what the summary
 * says of them. A task that changes its owner moves to the card of that person.
 */
type Host = {
  translate(key: Message): string;
  refreshIcons(): void;
  /** False in a window that reads the meeting of another device, and in the comparison of a trial. */
  editable: boolean;
  people: People;
  hooks: EditorHooks;
  titles(): Titles;
  /** The person changed the text of the summary. */
  edited(): void;
  /** The person changed the tasks. */
  tasksChanged(tasks: MeetingTask[]): void;
  /** The circle of the sources of a task. */
  source(ids: number[], unsourced: boolean): HTMLElement | undefined;
  /** The voices of this meeting that can own a task, the names that the person knows, and what a task stores for a voice. */
  participants(): string[];
  directory(): Promise<string[]>;
  stored(voice: string): string;
};

export type SummaryPage = ReturnType<typeof mountSummaryPage>;

/** What an item of the card of a person is, before its words. What they did needs no mark: it is the line under the name. */
const ITEM_GLYPH: Partial<Record<RowKind, string>> = { next: "arrow-right", blocker: "triangle-alert", waiting: "hourglass", asks: "megaphone" };
const YOU = "you";
const NOBODY = "";
/** How a task without a voice names the person at the device, in either language (`foldName`). */
const SELF = new Set(["you", "me", "tu", "yo"]);

type Card = { root: HTMLElement; person: string; list: HTMLElement; did: HTMLElement; rest: HTMLElement; editors: SummaryEditor[]; small?: HTMLElement };

/** Puts `nodes` in `parent` in this order, and moves only what is out of place: a field that stays keeps its focus. */
function arrange(parent: HTMLElement, nodes: readonly HTMLElement[]): void {
  nodes.forEach((node, index) => {
    if (parent.children[index] !== node) parent.insertBefore(node, parent.children[index] ?? null);
  });
}

export function mountSummaryPage(host: Host) {
  const t = host.translate;
  const { people } = host;
  let layout: Layout = 2;
  let kind: string | null = null;
  let shown = false;
  let writable = host.editable;
  /** The editors of the parts that are no card. */
  let lead: SummaryEditor | null = null;
  let box: SummaryEditor | null = null;
  let topics: SummaryEditor | null = null;
  /** The cards by who they are of: a voice, a name (`name:…`), or nobody. */
  const cards = new Map<string, Card>();
  /** The people that the summary has something to say of, in the order of the meeting. */
  let reported: string[] = [];

  const leadBox = h("div", { class: "doc-editor summary-lead" });
  const boxBox = h("div", { class: "doc-editor summary-decided" });
  const topicsBox = h("div", { class: "doc-editor" });
  const topicsTitle = h("span", { class: "summary-topics-title" });
  const topicsList = h("span", { class: "summary-topics-names" });
  const topicsFold = disclosure({ label: [topicsTitle, topicsList], class: "summary-topics-trigger", onChange: open => keepFold("topics", open) }, topicsBox);
  const topicsPart = h("section", { class: "summary-topics" }, h("h2", {}, topicsFold.trigger), topicsFold.root);
  const othersTitle = h("span");
  const othersGrid = h("div", { class: "summary-cards" });
  const othersPart = h("section", { class: "summary-others" }, h("h2", {}, icon("users"), othersTitle), othersGrid);
  const youPart = h("div", { class: "summary-you" });
  const root = h("div", { class: "doc-section doc-section-summary summary-page" }, leadBox, youPart, othersPart, boxBox, topicsPart);

  // --- The cards ---------------------------------------------------------------------------------------------------

  /** Whose card a person is: the voice they speak with, or their name. */
  function keyOf(voice: string | null | undefined, name: string | null | undefined): string {
    if (voice) return people.canon(voice);
    const key = foldName(name ?? "");
    if (!key) return NOBODY;
    if (key === foldName(host.stored(YOU)) || SELF.has(key)) return YOU;
    return host.participants().find(one => foldName(people.name(one)) === key) ?? `name:${key}`;
  }
  const personKey = (person: string): string => {
    const voice = voiceOfToken(person);
    return voice ? keyOf(voice, null) : keyOf(null, person);
  };

  function card(key: string, person: string): Card {
    const known = cards.get(key);
    if (known) return known;
    const list = h("ul", { class: "doc-tasks" });
    const did = h("div", { class: "doc-editor summary-did" });
    const rest = h("div", { class: "doc-editor summary-rest" });
    const small = key === YOU ? h("span", { class: "summary-card-count" }) : undefined;
    const add = key === YOU && host.editable ? iconButton({ icon: "plus", label: t("docAddTask"), class: "doc-add-task", onClick: () => tasks.add() }).root : false;
    const head = key === YOU
      ? h("header", {}, people.avatar(tokenOf(YOU)), h("h2", {}, t("docForYou")), small!, add)
      : key === NOBODY
        ? h("header", {}, h("span", { class: "speaker-avatar", "aria-hidden": "true" }, "?"), h("h3", {}, t("docOwnerNone")))
        : h("header", {}, people.avatar(person), h("h3", {}, people.whole(person)));
    const made: Card = {
      root: h("section", { class: "summary-card", "data-card": key === YOU ? "you" : key === NOBODY ? "nobody" : "person" }, head, did, list, rest),
      person, list, did, rest, editors: [], small,
    };
    if (key === YOU) made.root.style.setProperty("--speaker", people.color(YOU));
    cards.set(key, made);
    return made;
  }

  /** What the summary says of a person, in two editors: what they did under the name, and the rest after their tasks. */
  function report(of: Card, block: JSONContent): void {
    const rows = block.content ?? [];
    for (const [into, own] of [[of.did, rows.filter(row => row.attrs?.row === "done")], [of.rest, rows.filter(row => row.attrs?.row !== "done")]] as const) {
      if (own.length === 0) continue;
      const you = of.root.dataset.card === "you";
      of.editors.push(summaryEditor(into, [{ ...block, content: own }], writable, `${t("docSummary")}: ${you ? t("docForYou") : people.full(of.person)}`, () => {
        host.edited();
        if (you) count();
      }, {
        ...host.hooks,
        row: name => h("span", { class: "summary-row-word" }, you && name === "waiting" ? t("docWaitsOfOthers") : host.hooks.row?.(name)?.textContent ?? ""),
        item: name => (ITEM_GLYPH[name] ? h("span", { class: "summary-item-mark", "data-row": name, contenteditable: "false", "aria-hidden": "true" }, icon(ITEM_GLYPH[name]!)) : null),
      }));
    }
  }

  /** "4 tareas · esperas 2 cosas", or that nothing is on the person. */
  function count(): void {
    const own = cards.get(YOU);
    if (!own?.small) return;
    const open = tasks.rows.filter(row => own.list.contains(row.element) && !row.task.done).length;
    let waits = 0;
    for (const editor of own.editors) for (const block of editor.blocks()) for (const row of block.content ?? []) if (row.attrs?.row === "waiting") waits += row.content?.[0]?.content?.length ?? 0;
    const said = [
      open > 0 ? (open === 1 ? t("docCountTaskOne") : fill(t("docCountTaskMany"), { count: open })) : "",
      waits > 0 ? (waits === 1 ? t("docWaitsOne") : fill(t("docWaitsMany"), { count: waits })) : "",
    ].filter(Boolean);
    const nothing = own.list.childElementCount === 0 && own.editors.length === 0;
    setText(own.small, nothing ? t("docForYouNone") : said.join(" · "));
    own.root.toggleAttribute("data-empty", nothing);
  }

  /** Every task in the card of its owner, and only the cards that have something. */
  function place(rows: readonly TaskRow[], moved?: TaskRow): void {
    const groups = new Map<string, TaskRow[]>();
    for (const row of rows) {
      const key = keyOf(row.task.ownerVoice, row.task.owner);
      groups.set(key, [...groups.get(key) ?? [], row]);
    }
    const order = [...new Set([...reported, ...[...groups.keys()].filter(key => key !== NOBODY)])].filter(key => key !== YOU);
    if (groups.has(NOBODY)) order.push(NOBODY);
    const before = new Set([...othersGrid.children]);
    const wanted = [YOU, ...order].map(key => {
      const first = groups.get(key)?.[0]?.task;
      const own = card(key, /^(v\d+|you)$/.test(key) ? tokenOf(key) : first?.owner ?? "");
      arrange(own.list, (groups.get(key) ?? []).map(row => row.element));
      return own;
    });
    for (const [key, own] of cards) {
      if (wanted.includes(own)) continue;
      cards.delete(key);
      own.root.remove();
    }
    arrange(youPart, [wanted[0].root]);
    arrange(othersGrid, wanted.slice(1).map(own => own.root));
    setHidden(othersPart, wanted.length < 2);
    setHidden(youPart, !host.editable && wanted[0].list.childElementCount === 0 && wanted[0].editors.length === 0);
    if (shown && moved) {
      const at = wanted.find(own => own.list.contains(moved.element));
      enterNode(at && !before.has(at.root) && at !== wanted[0] ? at.root : moved.element);
    }
    count();
    name();
    host.refreshIcons();
  }

  const tasks = mountTasks({
    translate: t, refreshIcons: host.refreshIcons, editable: host.editable, people, source: host.source, participants: host.participants, directory: host.directory, stored: host.stored,
    changed: next => {
      count();
      host.tasksChanged(next);
    },
    place,
  });

  // --- The order and the words of the parts ------------------------------------------------------------------------

  /** The heading over the people, by the type of the meeting and how many they are. */
  function name(): void {
    setText(othersTitle, t(kind === "client" ? "docOthersClient" : kind === "one-to-one" && othersGrid.childElementCount === 1 ? "docOtherOne" : "docOthers"));
    setText(topicsTitle, t(centerOf(kind) === "topics" ? "docAnswers" : "docByTopic"));
  }

  function order(): void {
    // A summary of before has its sections in one text, so the tasks go first.
    const center = layout === 1 ? "people" : centerOf(kind);
    root.dataset.center = center;
    arrange(root, [...(layout === 1 ? [youPart, othersPart, leadBox] : [leadBox, youPart]), ...(center === "topics" ? [topicsPart, othersPart, boxBox] : center === "box" ? [boxBox, othersPart, topicsPart] : [othersPart, boxBox, topicsPart])].filter((part, index, all) => all.indexOf(part) === index));
    name();
  }

  function clear(): void {
    for (const editor of [lead, box, topics, ...[...cards.values()].flatMap(own => own.editors)]) editor?.destroy();
    lead = box = topics = null;
    cards.clear();
    reported = [];
    for (const part of [leadBox, boxBox, topicsBox, youPart, othersGrid]) part.replaceChildren();
  }

  const page = {
    root, tasks,
    /** Shows a document: its blocks, the layout they are in, and the type of the meeting. The tasks stay the ones that are set. */
    show(blocks: readonly JSONContent[], as: Layout, type: string | null | undefined): void {
      shown = false;
      clear();
      layout = as;
      kind = type ?? null;
      const parts = as === 2 ? splitParts(blocks) : { lead: [...blocks], people: [], box: [], topics: [] };
      const edited = () => host.edited();
      const part = (into: HTMLElement, own: JSONContent[], label: string, hooks = host.hooks): SummaryEditor | null => {
        setHidden(into, own.length === 0);
        return own.length === 0 ? null : summaryEditor(into, own, writable, label, edited, hooks);
      };
      const decided = t(centerOf(kind) === "box" ? "docDecidedPlanning" : "docDecided");
      lead = part(leadBox, parts.lead, t("docSummary"));
      box = part(boxBox, parts.box, decided, { ...host.hooks, ...(host.hooks.folds ? { folds: { ...host.hooks.folds, box: decided } } : {}), item: host.hooks.item });
      topics = part(topicsBox, parts.topics, t("docByTopic"));
      setHidden(topicsPart, parts.topics.length === 0);
      setText(topicsList, topicNames(parts.topics, people.short).join(" · "));
      // The detail opens by itself when it is the meeting, or when nothing else says what was decided (a document of before).
      topicsFold.set(centerOf(kind) === "topics" || (parts.box.length === 0 && parts.people.length === 0) || keptFold("topics"));
      for (const block of parts.people) {
        const person = String(block.attrs?.person ?? "");
        const key = personKey(person);
        if (!reported.includes(key)) reported.push(key);
        report(card(key, person), block);
      }
      order();
      place(tasks.rows);
      shown = true;
      host.refreshIcons();
    },
    /** The blocks of the document as they are now, of every part. */
    blocks(): JSONContent[] {
      if (layout === 1) return lead?.blocks() ?? [];
      const said = reported.flatMap((key): JSONContent[] => {
        const own = cards.get(key);
        const all = own?.editors.flatMap(editor => editor.blocks()) ?? [];
        const rows = all.filter(block => block.type === "personBlock").flatMap(block => block.content ?? []);
        // Text that the person left outside the rows of a card stays in the document, after them.
        return [...(rows.length > 0 ? [{ type: "personBlock", attrs: { person: own!.person }, content: rows }] : []), ...all.filter(block => block.type !== "personBlock")];
      });
      return joinParts({ lead: lead?.blocks() ?? [], people: said, box: box?.blocks() ?? [], topics: topics?.blocks() ?? [] }, host.titles());
    },
    /** Whether the page holds text of a summary, tasks apart. */
    get empty(): boolean {
      return !lead && !box && !topics && reported.length === 0;
    },
    /** The names of the voices changed, or two of them joined: a task may be of another card now. */
    renamed(): void {
      if (shown) place(tasks.rows);
    },
    setEditable(on: boolean): void {
      writable = on;
      for (const editor of [lead, box, topics, ...[...cards.values()].flatMap(own => own.editors)]) editor?.editor.setEditable(on, false);
    },
    /** The new summary opens in: its parts come up from a little below while they fade in, one after the other. */
    opensIn(): void {
      [...root.children].filter((part): part is HTMLElement => part instanceof HTMLElement && !still(part)).forEach((part, index) => {
        part.animate([{ opacity: 0, transform: "translateY(8px)" }, { opacity: 1, transform: "none" }], { duration: durations.move * 1.4, delay: index * 40, easing, fill: "backwards" });
      });
    },
    clear(): void {
      shown = false;
      clear();
    },
    retranslate(): void {
      const now = page.blocks();
      page.show(now, layout, kind);
      tasks.retranslate();
    },
  };
  return page;
}
