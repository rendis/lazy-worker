import type { AccessLevel, CapabilityId } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { type Child, disclosure, fill, h, icon, setAttribute, setText } from "../ui/dom";
import { fadeText, setHidden } from "../ui/motion";
import { choiceCard, confirmCard, infoTip, settingRow, switchControl } from "../ui/ui";
import { grantedBy, joinNames, levelCount, reverseCapability, shortcutOf, withCapability, type Shortcut } from "./level-words";

// What a device may do here, in one panel: two shortcuts, and under them every permission they turn on or off, each with
// its own switch. The page of a device and the pairing window use the same one. Every change applies at once.
// Only the person at this device sees it.

/** The words and icon of each permission, in the order they show. One that the app adds needs its line here and in `messages.ts`. */
const permissions: { id: CapabilityId; icon: string; name: Message; tip: Message }[] = [
  { id: "tools", icon: "layout-grid", name: "capToolsName", tip: "capTools" },
  { id: "awake", icon: "activity", name: "capAwakeName", tip: "capAwake" },
  { id: "applications", icon: "app-window", name: "capApplicationsName", tip: "capApplications" },
  { id: "actions", icon: "play", name: "capActionsName", tip: "capActions" },
  { id: "mailbox", icon: "mail", name: "capMailboxName", tip: "capMailbox" },
  { id: "screen", icon: "monitor", name: "capScreenName", tip: "capScreen" },
  { id: "passThrough", icon: "globe", name: "capPassThroughName", tip: "capPassThrough" },
  { id: "providers", icon: "server", name: "capProvidersName", tip: "capProviders" },
  { id: "meetings", icon: "mic", name: "capMeetingsName", tip: "capMeetings" },
  { id: "useApplications", icon: "mouse-pointer-2", name: "capUseApplicationsName", tip: "capUseApplications" },
];
/** What a device that this one controls borrows over the link that this one opens, so it goes on while nobody can come in. */
const lent: readonly CapabilityId[] = ["passThrough", "providers"];
const shortcuts: { id: Shortcut; icon: string; name: Message; note: Message }[] = [
  { id: "messages", icon: "mail", name: "levelMessages", note: "levelMessagesNote" },
  { id: "recommended", icon: "user-round", name: "levelRecommended", note: "levelRecommendedNote" },
];

export type PermissionsState = {
  level: AccessLevel;
  /** What this device offers, as the app lists it. */
  offered: CapabilityId[];
  recommended: AccessLevel;
  /** Whether Files or Terminal is on, which Messages only does not allow. */
  sensitive: boolean;
  /** Files and Terminal in words, for the folded list. */
  sensitiveWords: string;
  /** Nobody can come in now, so what the device controls here waits, dimmed. `lends` says that this device lends it things over its own link, and those stay in use. */
  paused?: { lends: boolean };
};

export type PermissionsPanel = ReturnType<typeof permissionsPanel>;

/**
 * The panel. `onChange` gets each new level, one after the other, so the last switch the person moved is the one that
 * stays; `onMessages` also runs when the person picks Messages only, which ends Files and Terminal. `question` says what
 * to ask before a level applies. With `fold`, only the shortcuts show and the list opens under them. With `onList`, the
 * list is a screen of its own (`list`) that a row of the panel leads to. `sensitive` is the group of Files and Terminal.
 */
export function permissionsPanel(t: (key: Message) => string, options: {
  title?: Message;
  fold?: boolean;
  onList?(): void;
  sensitive: HTMLElement;
  onChange(level: AccessLevel): Promise<void> | void;
  onMessages(): Promise<void> | void;
  question?(level: AccessLevel): { question: string; detail: string } | undefined;
}) {
  let state: PermissionsState | undefined;
  /** What the app held last, which shows again once a change ended or its question was answered no. */
  let latest: PermissionsState | undefined;
  let queue: Promise<void> = Promise.resolve();
  let pending = 0;
  /** What waits for the answer of the question. */
  let waiting: { level: AccessLevel; messages: boolean } | undefined;

  // A screen of its own has the title in its window.
  const title = options.title && !options.onList && h("h3");
  const note = h("p", { class: "setting-note" });
  const cards = shortcuts.map(item => {
    const name = h("span");
    const words = h("span");
    const card = choiceCard({ icon: item.icon, title: name, note: words, class: "shortcut-card", attributes: { "data-shortcut": item.id } });
    card.root.addEventListener("click", () => {
      if (!state || shortcutOf(state.level, state.recommended, state.sensitive) === item.id) return;
      propose(item.id === "messages" ? { kind: "paired" } : state.recommended, card.root, item.id === "messages");
    });
    return { ...item, card, nameNode: name, words };
  });
  const group = h("div", { class: "shortcut-cards", role: "radiogroup" }, ...cards.map(({ card }) => card.root));

  const rows = permissions.map(item => {
    const toggle = switchControl({ attributes: { "data-capability": item.id } });
    const name = h("span", { class: "permission-words" });
    const tip = infoTip();
    const root = h("label", { class: "may-row" }, icon(item.icon), h("span", { class: "permission-name" }, name, tip), toggle.root);
    // The tip is read, not pressed: a press on it must not move the switch of its row.
    tip.addEventListener("click", event => event.preventDefault());
    toggle.input.addEventListener("change", () => {
      if (state) propose(withCapability(state.level, item.id, toggle.input.checked, state.offered), toggle.root, false);
    });
    return { ...item, root, input: toggle.input, words: name, tipNode: tip };
  });
  const reverseToggle = switchControl({ attributes: { "data-capability": reverseCapability } });
  const reverseName = h("span");
  const reverseNote = h("span", { class: "setting-note" });
  const reverse = settingRow({ icon: "share-2", label: reverseName, note: reverseNote, as: "label", class: "permission-reverse", control: reverseToggle.root });
  reverseToggle.input.addEventListener("change", () => {
    if (state) propose(withCapability(state.level, reverseCapability, reverseToggle.input.checked, state.offered), reverseToggle.root, false);
  });

  const count = h("span", { class: "setting-note" });
  const canWords = h("span");
  const foldName = h("strong");
  const each = h("div", { class: "permission-list" }, ...rows.map(({ root }) => root));
  const list: Child[] = [each, reverse, options.sensitive];
  const others = options.onList && settingRow({ as: "button", icon: "sliders-horizontal", label: foldName, note: count, control: icon("chevron-right"), class: "step-row" });
  others?.addEventListener("click", () => options.onList?.());
  const listScreen = others && h("section", { class: "permissions-panel" }, each, reverse);
  const fold = options.fold ? disclosure({ label: [h("span", { class: "permission-fold-words" }, foldName, count)] }, ...list) : undefined;
  const root = h("section", { class: "permissions-panel" },
    h("div", { class: "permissions-head" }, title, note), group,
    ...(others ? [options.sensitive, others] : fold ? [h("div", { class: "permission-fold" }, fold.trigger, fold.root)] : [h("div", { class: "permissions-count" }, canWords, count), ...list]));

  const question = h("span");
  const questionDetail = h("span");
  const yesWords = h("span");
  const confirm = confirmCard({
    question, detail: questionDetail, yes: yesWords, yesIcon: "power", tone: "warning",
    onYes: () => {
      const next = waiting;
      waiting = undefined;
      if (next) commit(next.level, next.messages);
    },
    onNo: () => {
      waiting = undefined;
      state = latest;
      render();
    },
  });

  /** Applies a level, or asks first when it would end something that waits. */
  function propose(level: AccessLevel, from: HTMLElement, messages: boolean): void {
    const asked = options.question?.(level);
    if (!asked) return commit(level, messages);
    waiting = { level, messages };
    setText(question, asked.question);
    setText(questionDetail, asked.detail);
    setText(yesWords, t("mailboxTurnOff"));
    confirm.open(from);
  }

  function commit(level: AccessLevel, messages: boolean): void {
    if (!state) return;
    state = { ...state, level, sensitive: state.sensitive && !messages };
    render();
    pending += 1;
    queue = queue.then(async () => {
      await options.onChange(level);
      if (messages) await options.onMessages();
    }).catch(() => undefined).finally(() => {
      pending -= 1;
      if (pending > 0 || waiting) return;
      state = latest;
      render();
    });
  }

  /** Dims what does nothing now and keeps it out of reach. */
  function wait(node: HTMLElement, on: boolean): void {
    node.toggleAttribute("data-paused", on);
    if (node.inert !== on) node.inert = on;
  }

  function render(): void {
    if (!state) return;
    const { paused } = state;
    for (const node of [group, reverse, options.sensitive]) wait(node, paused !== undefined);
    for (const row of rows) wait(row.root, paused !== undefined && !(paused.lends && lent.includes(row.id)));
    const { level, offered, recommended, sensitive, sensitiveWords } = state;
    const on = new Set(grantedBy(level, offered));
    const chosen = shortcutOf(level, recommended, sensitive);
    if (title && options.title) setText(title, t(options.title));
    setText(note, t(fold || others ? "permsFoldNote" : "permsNote"));
    setAttribute(group, "aria-label", t(options.title ?? "permsHere"));
    for (const item of cards) {
      setText(item.nameNode, t(item.name));
      setText(item.words, t(item.note));
      item.card.select(item.id === chosen);
    }
    for (const row of rows) {
      setHidden(row.root, !offered.includes(row.id));
      setText(row.words, t(row.name));
      setAttribute(row.tipNode, "data-tip", t(row.tip));
      setAttribute(row.tipNode, "aria-label", t(row.tip));
      setAttribute(row.input, "aria-label", t(row.name));
      row.root.toggleAttribute("data-on", on.has(row.id));
      if (row.input.checked !== on.has(row.id)) row.input.checked = on.has(row.id);
    }
    setHidden(reverse, !offered.includes(reverseCapability));
    setText(reverseName, t("capHubName"));
    setText(reverseNote, t("capHub"));
    if (reverseToggle.input.checked !== on.has(reverseCapability)) reverseToggle.input.checked = on.has(reverseCapability);
    const counted = levelCount(t, level, offered, recommended, sensitive);
    setText(canWords, t("permsCan"));
    setText(foldName, t("permsFold"));
    fadeText(count, fold ? `${counted} · ${sensitiveWords}` : counted);
  }

  return {
    root,
    /** The screen with every permission, when the panel has `onList`. */
    list: listScreen,
    /** Shows what the app holds now, unless a change of the person is still on its way or waits for an answer. */
    update(next: PermissionsState): void {
      latest = next;
      if (state && (pending > 0 || waiting)) return;
      state = next;
      render();
    },
    /** Closes the list again, for a window that opens anew. */
    close(): void {
      fold?.set(false);
    },
  };
}

/** `Files and Terminal off`, `with Files`, or `with Files and Terminal`: what the folded list holds besides the count. */
export function sensitiveSummary(t: (key: Message) => string, all: Message[], on: Message[]): string {
  const join = (names: Message[]): string => joinNames(t, names.map(t));
  if (on.length > 0) return fill(t("permsSensitiveOn"), { names: join(on) });
  return all.length > 1 ? fill(t("permsSensitiveOff"), { names: join(all) }) : t("permsShellOff");
}
