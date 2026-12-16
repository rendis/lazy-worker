import type { AccessLevel, CapabilityId, CapabilityModule, DeclaredCapability } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { fill, h, labels, setAttribute, setText } from "../ui/dom";
import { setHidden } from "../ui/motion";
import { segments, settingRow, switchControl } from "../ui/ui";
import { mountWindow } from "../ui/windows";

// The levels of a device that controls this one, and the window that chooses the capabilities of a Custom level.
// Only the person at this device sees them. The name comes from the other device, so it is only ever set as text.

type Host = {
  translate(key: Message): string;
  refreshIcons(): void;
};

export type LevelKind = AccessLevel["kind"];

/** The three levels, from the most to the least, with their icon, word, and plain hint. */
export const levels: { kind: LevelKind; icon: string; label: Message; hint: Message }[] = [
  { kind: "full", icon: "shield-check", label: "levelFull", hint: "levelFullHint" },
  { kind: "custom", icon: "sliders-horizontal", label: "levelCustom", hint: "levelCustomHint" },
  { kind: "paired", icon: "link", label: "levelPaired", hint: "levelPairedHint" },
];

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
 * The word of a level in a choice. Custom says how many capabilities its list grants, also while another level is on:
 * `custom` is the list it brings back.
 */
export function levelWord(t: (key: Message) => string, level: AccessLevel | undefined, kind: LevelKind, total: number,
  custom?: readonly CapabilityId[]): string {
  if (kind === "custom") {
    const list = level?.kind === "custom" ? level.capabilities : custom;
    if (list) return fill(t("levelCustomCount"), { n: list.length, m: total });
  }
  return t(levels.find(item => item.kind === kind)!.label);
}

/**
 * A choice of the three levels as one `.segments` group with an icon beside each word. Every level applies at once
 * through `pick`. Custom brings back its last list and opens its window each time, so the person can change the list.
 */
export function levelChoice(t: (key: Message) => string, pick: (kind: LevelKind, from: HTMLButtonElement) => void) {
  const parts = levels.map(item => {
    const word = h("span");
    // The room of the longest word this option can show, so the width stays when its count changes.
    const room = h("span", { class: "level-room", "aria-hidden": "true" });
    // Custom also has a short word, its count alone, for a row without room for the words (`data-compact="level"` and `"all"`).
    const short = h("span");
    const shortRoom = h("span", { class: "level-room", "aria-hidden": "true" });
    return { ...item, word, room, short, shortRoom };
  });
  // Each option is a button of the group with its own tip, which says what the level allows.
  const group = segments({
    name: "level", class: "level-choice", icons: true,
    choices: parts.map(item => ({
      value: item.kind, icon: item.icon, tip: true,
      label: [
        h("span", { class: "level-word" }, item.word, item.room),
        ...(item.kind === "custom" ? [h("span", { class: "level-short" }, item.short, item.shortRoom)] : []),
      ],
    })),
  });
  const buttons = parts.map((item, index) => {
    const button = group.querySelectorAll("button")[index];
    button.addEventListener("click", () => pick(item.kind, button));
    return { ...item, button };
  });
  return {
    group,
    buttons,
    /** Shows `level` as chosen, and Custom with the count of `custom`. Each word and tip is set again, so a change of language reaches them. */
    show(level: AccessLevel, total: number, custom?: readonly CapabilityId[]): void {
      group.setAttribute("aria-label", t("levelLabel"));
      for (const item of buttons) {
        const word = levelWord(t, level, item.kind, total, custom);
        setText(item.word, word);
        setText(item.room, item.kind === "custom" ? fill(t("levelCustomCount"), { n: total, m: total }) : word);
        if (item.kind === "custom") {
          const list = level.kind === "custom" ? level.capabilities : custom;
          setText(item.short, fill(t("levelCustomShort"), { n: list?.length ?? 0, m: total }));
          setText(item.shortRoom, fill(t("levelCustomShort"), { n: total, m: total }));
        }

        const tip = `${word}. ${t(item.hint)}`;
        setAttribute(item.button, "aria-label", tip);
        setAttribute(item.button, "data-tip", tip);
        setAttribute(item.button, "aria-pressed", String(item.kind === level.kind));
      }
    },
  };
}

/**
 * The window that lists the capabilities by module, one switch and one plain line each. Each switch applies at once,
 * so the window has no Save: closing it keeps what is on.
 */
export function mountCapabilityWindow(host: Host) {
  const t = host.translate;
  const { bind, retranslate } = labels(t);
  const shell = document.getElementById("capability-window")!;
  const title = document.getElementById("capability-title")!;
  const body = document.getElementById("capability-body") as HTMLFormElement;
  const close = document.getElementById("capability-close") as HTMLButtonElement;

  let name = "";
  let registry: DeclaredCapability[] = [];
  let chosen = new Set<CapabilityId>();
  let change: ((capabilities: CapabilityId[]) => Promise<void> | void) | undefined;
  /** The changes go out one after the other, so the last switch the person moved is the one that stays. */
  let queue: Promise<void> = Promise.resolve();

  const intro = bind(h("p", { class: "setting-note capability-intro" }), "capabilitiesIntro");
  const list = h("div", { class: "capability-list" });
  const none = bind(h("p", { class: "setting-note capability-none", "data-warning": "" }), "capabilitiesNone");
  body.append(intro, list, none);

  function build(): void {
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
          for (const other of list.querySelectorAll<HTMLInputElement>("input[data-capability]")) {
            const on = chosen.has(other.dataset.capability as CapabilityId);
            if (other.checked !== on) other.checked = on;
          }
          render();
          apply();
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

  /** Sends the list as it is now, in the order of the registry, so the list reads the same everywhere. */
  function apply(): void {
    const send = change;
    if (!send) return;
    const capabilities = registry.map(({ id }) => id).filter(id => chosen.has(id));
    queue = queue.then(() => send(capabilities)).catch(() => undefined);
  }

  function render(): void {
    setText(title, fill(t("capabilitiesTitle"), { name }));
    setHidden(none, chosen.size > 0);
  }

  const dialog = mountWindow(shell, close, { onClose: () => {
    change = undefined;
  } });
  body.addEventListener("submit", event => event.preventDefault());

  return {
    /** Opens the window for the device `device` with `current` on. `onChange` gets each new list in the order of the registry. */
    open(device: string, capabilities: DeclaredCapability[], current: CapabilityId[], from: HTMLElement,
      onChange: (capabilities: CapabilityId[]) => Promise<void> | void): void {
      name = device;
      registry = capabilities;
      chosen = new Set(current);
      change = onChange;
      build();
      render();
      dialog.open(from, list.querySelector<HTMLInputElement>("input") ?? close);
    },
    isOpen: () => dialog.isOpen(),
    closeAll(): void {
      dialog.close(false);
    },
    retranslate(): void {
      retranslate();
      if (dialog.isOpen()) build();
      render();
    },
  };
}

/** The level with Screen too, granting nothing else more: Full already has it, Custom takes it, Paired only becomes the
 *  mailbox with it. It is `Level::with` of the app. */
export function withScreen(level: AccessLevel): AccessLevel {
  if (level.kind === "full") return level;
  const list: CapabilityId[] = level.kind === "custom" ? level.capabilities : ["mailbox"];
  return list.includes("screen") ? level : { kind: "custom", capabilities: [...list, "screen"] };
}
