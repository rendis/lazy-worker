import type { AccessLevel, CapabilityId, CapabilityModule, DeclaredCapability } from "../bridge/desktop";
import { levelOf, levels, levelWord, ownerOf, type LevelKind, type Owner, type OwnerLevels } from "./level-words";
import type { Message } from "../i18n/messages";
import { collapse, fill, h, setAttribute, setText } from "../ui/dom";
import { fadeText, setHidden } from "../ui/motion";
import { confirmInline, segments, settingRow, switchControl } from "../ui/ui";
import { mountWindow } from "../ui/windows";

// The levels of a device that controls this one, and the one window where the person here changes what it may do:
// its level, the capabilities of a Custom level, and its sensitive permissions. Every change applies at once.
// Only the person at this device sees it. The name comes from the other device, so it is only ever set as text.

type Host = {
  translate(key: Message): string;
  refreshIcons(): void;
};

/** The words and icon of each capability. A capability that the app adds needs its line here and in `messages.ts`. */
const capabilityText: Record<CapabilityId, { icon: string; label: Message }> = {
  tools: { icon: "layout-grid", label: "capTools" },
  awake: { icon: "activity", label: "capAwake" },
  passThrough: { icon: "globe", label: "capPassThrough" },
  providers: { icon: "server", label: "capProviders" },
  hub: { icon: "share-2", label: "capHub" },
  applications: { icon: "app-window", label: "capApplications" },
  actions: { icon: "play", label: "capActions" },
  mailbox: { icon: "mail", label: "capMailbox" },
  meetings: { icon: "mic", label: "capMeetings" },
  screen: { icon: "monitor", label: "capScreen" },
  useApplications: { icon: "mouse-pointer-2", label: "capUseApplications" },
};
const moduleNames: Record<CapabilityModule, Message> = {
  tools: "tools", awake: "awake", ai: "ai", applications: "sectionApplications", actions: "sectionActions", mailbox: "mailbox", meetings: "meetings", screen: "permScreen",
};

/**
 * "Is this device yours?" as one `.segments` group of two answers with an icon beside each word, and a one-line hint.
 * The answer only picks which of two levels the person at this device offers first; each capability can still change.
 */
export function ownerChoice(t: (key: Message) => string, pick: (owner: Owner) => void) {
  const options: { value: Owner; icon: string; label: Message }[] = [
    { value: "mine", icon: "user-round", label: "ownerMine" },
    { value: "other", icon: "users", label: "ownerOther" },
  ];
  const parts = options.map(item => ({ ...item, word: h("span") }));
  const hint = h("p", { class: "setting-note owner-hint" });
  const group = segments({
    name: "owner", class: "owner-choice", icons: true, fit: true,
    choices: parts.map(item => ({ value: item.value, icon: item.icon, label: [h("span", { class: "level-word" }, item.word)] })),
  });
  const buttons = parts.map((item, index) => {
    const button = group.querySelectorAll("button")[index];
    button.addEventListener("click", () => pick(item.value));
    return { ...item, button };
  });
  return {
    group,
    hint,
    /** Shows `owner` as chosen (nothing when the level is neither), with the count the recommended level grants. */
    show(owner: Owner | undefined, count: { n: number; m: number }): void {
      group.setAttribute("aria-label", t("ownerQuestion"));
      // A level that is neither answer (Full control, or a list the person made) leaves the pill off both.
      group.toggleAttribute("data-none", owner === undefined);
      for (const item of buttons) {
        setText(item.word, t(item.label));
        setAttribute(item.button, "aria-pressed", String(item.value === owner));
      }
      fadeText(hint, owner === "mine" ? fill(t("ownerMineHint"), count) : owner === "other" ? t("ownerOtherHint") : "");
    },
  };
}

/**
 * A choice of the three levels as one `.segments` group with an icon beside each word, and its one-line hint. Every
 * level applies at once through `pick`.
 */
export function levelChoice(t: (key: Message) => string, pick: (kind: LevelKind, from: HTMLButtonElement) => void) {
  const parts = levels.map(item => {
    const word = h("span");
    // The room of the longest word this option can show, so the width stays when its count changes.
    const room = h("span", { class: "level-room", "aria-hidden": "true" });
    return { ...item, word, room };
  });
  const hint = h("p", { class: "setting-note level-hint" });
  const group = segments({
    name: "level", class: "level-choice", icons: true, fit: true,
    choices: parts.map(item => ({ value: item.kind, icon: item.icon, label: [h("span", { class: "level-word" }, item.word, item.room)] })),
  });
  const buttons = parts.map((item, index) => {
    const button = group.querySelectorAll("button")[index];
    button.addEventListener("click", () => pick(item.kind, button));
    return { ...item, button };
  });
  return {
    group,
    hint,
    buttons,
    /** Shows `level` as chosen, and Custom with the count of `custom`. Each word is set again, so a change of language reaches them. */
    show(level: AccessLevel, total: number, custom?: readonly CapabilityId[], recommended?: readonly CapabilityId[]): void {
      group.setAttribute("aria-label", t("levelLabel"));
      for (const item of buttons) {
        const word = levelWord(t, level, item.kind, total, custom, recommended);
        setText(item.word, word);
        // Room for the longer of the two names the Custom option can show.
        setText(item.room, item.kind === "custom" ? fill(t("levelRecommendedCount"), { n: total, m: total }) : word);
        setAttribute(item.button, "aria-label", `${word}. ${t(item.hint)}`);
        setAttribute(item.button, "aria-pressed", String(item.kind === level.kind));
      }
      fadeText(hint, t(levelOf(level.kind).hint));
    },
  };
}

/** What the window shows: whose permissions, its level (none for the capability list alone), and what is offered. */
export type PermissionsTarget = {
  /** The device id, or `pairing` for the device that pairs. */
  key: string;
  name: string;
  registry: DeclaredCapability[];
  /** The level now. Without it the window lists the capabilities of a Custom level only. */
  level?: AccessLevel;
  /** The list that Custom brings back. */
  custom: CapabilityId[];
  /** The two levels of "Is this device yours?". Without them the window does not ask it. */
  owner?: OwnerLevels;
};

/**
 * The permissions window: the level at the top with its hint, the capabilities of Custom with a switch each, and the
 * sensitive permissions below, which the caller gives (`sensitive`). Each change applies at once, so the window has no
 * Save: closing it keeps what is on.
 */
export function mountCapabilityWindow(host: Host) {
  const t = host.translate;
  const shell = document.getElementById("capability-window")!;
  const title = document.getElementById("capability-title")!;
  const body = document.getElementById("capability-body") as HTMLFormElement;
  const close = document.getElementById("capability-close") as HTMLButtonElement;

  let target: PermissionsTarget | undefined;
  let chosen = new Set<CapabilityId>();
  let level: AccessLevel = { kind: "paired" };
  let change: ((level: AccessLevel) => Promise<void> | void) | undefined;
  let ask: ((level: AccessLevel) => { question: string; detail: string } | undefined) | undefined;
  /** The changes go out one after the other, so the last switch the person moved is the one that stays. */
  let queue: Promise<void> = Promise.resolve();
  let pending = 0;
  /** A level that waits for the answer of the question, and the list as it was before. */
  let waiting: AccessLevel | undefined;
  let builtFor = "";

  const choice = levelChoice(t, kind => {
    const next: AccessLevel = kind === "custom" ? { kind, capabilities: ordered() } : { kind };
    if (kind === level.kind && kind !== "custom") return;
    propose(next);
  });
  const owner = ownerChoice(t, who => {
    if (!target?.owner) return;
    const next = who === "mine" ? target.owner.recommended : target.owner.other;
    if (ownerOf(level, target.owner) === who) return;
    propose(next);
  });
  const ownerQuestionText = h("span");
  const ownerRow = h("div", { class: "permissions-owner" },
    settingRow({ icon: "user-round", label: ownerQuestionText, control: owner.group }), owner.hint);
  const levelBox = h("div", { class: "permissions-level" }, ownerRow, choice.group, choice.hint);
  // A level without the mailbox deletes what waits for that device, so the window asks first when something does.
  const question = h("span");
  const questionDetail = h("span");
  const yesWords = h("span");
  const confirm = confirmInline({
    question, detail: questionDetail, yes: yesWords, yesIcon: "power", tone: "warning", hidden: true,
    onYes: () => {
      const next = waiting;
      waiting = undefined;
      setHidden(confirm.root, true);
      if (next) commit(next);
    },
    onNo: () => {
      waiting = undefined;
      setHidden(confirm.root, true);
      render();
    },
  });
  const list = h("div", { class: "capability-list" });
  const none = h("p", { class: "setting-note capability-none", "data-warning": "" });
  const listBox = collapse(list, none);
  const extra = h("div", { class: "permissions-extra" });
  body.append(levelBox, confirm.root, listBox.root, extra);

  /** The chosen capabilities in the order of the registry, so the list reads the same everywhere. */
  function ordered(): CapabilityId[] {
    return (target?.registry ?? []).map(({ id }) => id).filter(id => chosen.has(id));
  }

  function build(): void {
    if (!target) return;
    const registry = target.registry;
    const modules = [...new Set(registry.map(item => item.module))];
    list.replaceChildren(...modules.map(module => {
      const rows = registry.filter(item => item.module === module).map(({ id }) => {
        const text = capabilityText[id];
        const toggle = switchControl();
        const input = toggle.input;
        input.checked = chosen.has(id);
        input.dataset.capability = id;
        input.addEventListener("change", () => {
          if (input.checked) chosen.add(id);
          else chosen.delete(id);
          // Using an application needs its list, so the two switches move together where one needs the other.
          if (id === "useApplications" && input.checked) chosen.add("applications");
          if (id === "applications" && !input.checked) chosen.delete("useApplications");
          propose({ kind: "custom", capabilities: ordered() });
        });
        // A capability that this window has no words for, from a newer app there, shows its id.
        const label = h("span", { class: "setting-label" }, h("span", {}, text ? t(text.label) : id));
        return settingRow({
          icon: text?.icon ?? "info", label, as: "label", class: "capability-row", control: h("div", { class: "device-end" }, toggle.root),
        });
      });
      const heading = h("div", { class: "device-subhead" }, h("h3", {}, moduleNames[module] ? t(moduleNames[module]) : module));
      return h("section", { class: "capability-module" }, heading, ...rows);
    }));
    host.refreshIcons();
  }

  /** Applies a level, or asks first when it would end something that waits. */
  function propose(next: AccessLevel): void {
    const asked = ask?.(next);
    if (asked) {
      waiting = next;
      setText(question, asked.question);
      setText(questionDetail, asked.detail);
      setText(yesWords, t("mailboxTurnOff"));
      setHidden(confirm.root, false);
      confirm.no.focus({ preventScroll: true });
      return;
    }
    commit(next);
  }

  function commit(next: AccessLevel): void {
    level = next;
    if (next.kind === "custom") chosen = new Set(next.capabilities);
    render();
    const send = change;
    if (!send) return;
    pending += 1;
    queue = queue.then(() => send(next)).catch(() => undefined).finally(() => { pending -= 1; });
  }

  function render(): void {
    if (!target) return;
    setText(title, fill(t("capabilitiesTitle"), { name: target.name }));
    const listOnly = target.level === undefined;
    const custom = listOnly || level.kind === "custom";
    if (!listOnly) choice.show(level, target.registry.length, level.kind === "custom" ? level.capabilities : target.custom, target.owner?.recommended.kind === "custom" ? target.owner.recommended.capabilities : undefined);
    const asks = !listOnly && target.owner !== undefined;
    setHidden(ownerRow, !asks);
    if (asks && target.owner) {
      setText(ownerQuestionText, t("ownerQuestion"));
      owner.show(ownerOf(level, target.owner), { n: target.owner.recommended.kind === "custom" ? target.owner.recommended.capabilities.length : 0, m: target.registry.length });
    }
    for (const input of list.querySelectorAll<HTMLInputElement>("input[data-capability]")) {
      const on = chosen.has(input.dataset.capability as CapabilityId);
      if (input.checked !== on) input.checked = on;
    }
    listBox.set(custom);
    setText(none, t("capabilitiesNone"));
    setHidden(none, chosen.size > 0);
  }

  const dialog = mountWindow(shell, close, { onClose: () => {
    change = undefined;
    ask = undefined;
    target = undefined;
    waiting = undefined;
    builtFor = "";
  } });
  body.addEventListener("submit", event => event.preventDefault());

  return {
    /**
     * Opens the window for `next`. `onChange` gets each new level, a Custom level with its list in the order of the
     * registry. `question` says what to ask before a level applies, or nothing. `sensitive` goes below the list, and
     * `focus` is lit once the window is open.
     */
    open(next: PermissionsTarget, from: HTMLElement, options: {
      onChange: (level: AccessLevel) => Promise<void> | void;
      question?: (level: AccessLevel) => { question: string; detail: string } | undefined;
      sensitive?: HTMLElement;
      focus?: () => void;
    }): void {
      target = next;
      level = next.level ?? { kind: "custom", capabilities: next.custom };
      chosen = new Set(level.kind === "custom" ? level.capabilities : next.custom);
      change = options.onChange;
      ask = options.question;
      waiting = undefined;
      shell.toggleAttribute("data-list-only", next.level === undefined);
      levelBox.toggleAttribute("data-absent", next.level === undefined);
      extra.replaceChildren(...(options.sensitive ? [options.sensitive] : []));
      setHidden(confirm.root, true);
      build();
      builtFor = next.key;
      render();
      body.scrollTop = 0;
      const first = next.level === undefined ? list.querySelector<HTMLInputElement>("input") : choice.buttons.find(item => item.kind === level.kind)?.button;
      dialog.open(from, first ?? close);
      if (options.focus) window.setTimeout(options.focus, 260);
    },
    /** Shows what the app holds now for the device whose window is open, unless a change of the person is still on its way. */
    update(next: PermissionsTarget): void {
      if (!target || target.key !== next.key || pending > 0 || waiting) return;
      target = next;
      if (next.level) level = next.level;
      chosen = new Set(level.kind === "custom" ? level.capabilities : next.custom);
      if (builtFor !== next.key) build();
      render();
    },
    /** The key of the device whose window is open. */
    openFor: (): string | undefined => dialog.isOpen() ? target?.key : undefined,
    isOpen: () => dialog.isOpen(),
    closeAll(): void {
      dialog.close(false);
    },
    retranslate(): void {
      if (dialog.isOpen()) build();
      render();
    },
  };
}
export type CapabilityWindow = ReturnType<typeof mountCapabilityWindow>;

/** The level with Screen too, granting nothing else more: Full already has it, Custom takes it, Paired only becomes the
 *  mailbox with it. It is `Level::with` of the app. */
export function withScreen(level: AccessLevel): AccessLevel {
  if (level.kind === "full") return level;
  const list: CapabilityId[] = level.kind === "custom" ? level.capabilities : ["mailbox"];
  return list.includes("screen") ? level : { kind: "custom", capabilities: [...list, "screen"] };
}
