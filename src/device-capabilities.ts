import type { AccessLevel, CapabilityId, CapabilityModule, DeclaredCapability } from "./desktop";
import type { Message } from "./messages";
import { fill, h, icon, labels, setAttribute, setText } from "./dom";
import { setHidden } from "./motion";
import { mountWindow } from "./windows";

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
  awake: { icon: "coffee", label: "capAwake" },
  passThrough: { icon: "globe", label: "capPassThrough" },
  providers: { icon: "server", label: "capProviders" },
  hub: { icon: "share-2", label: "capHub" },
  applications: { icon: "app-window", label: "capApplications" },
  actions: { icon: "play", label: "capActions" },
  mailbox: { icon: "mail", label: "capMailbox" },
};
const moduleNames: Record<CapabilityModule, Message> = {
  tools: "tools", awake: "awake", ai: "ai", applications: "sectionApplications", actions: "sectionActions", mailbox: "mailbox",
};

/** The word of a level in a choice: Custom says how many of the capabilities it grants. */
export function levelWord(t: (key: Message) => string, level: AccessLevel | undefined, kind: LevelKind, total: number): string {
  if (kind === "custom" && level?.kind === "custom") return fill(t("levelCustomCount"), { n: level.capabilities.length, m: total });
  return t(levels.find(item => item.kind === kind)!.label);
}

/**
 * A choice of the three levels as one `.segments` group with an icon beside each word. Full control and Paired only apply
 * at once through `pick`. Custom calls `custom` every time, so the person opens its window again to change the list.
 */
export function levelChoice(t: (key: Message) => string, pick: (kind: LevelKind, from: HTMLButtonElement) => void) {
  const buttons = levels.map(item => {
    const word = h("span");
    // The room of the longest word this option can show, so the width stays when its count changes.
    const room = h("span", { class: "level-room", "aria-hidden": "true" });
    // The button is the option of the group and carries its own tip, which says what the level allows.
    const button = h("button", { type: "button", class: "tip", "aria-pressed": "false" }, icon(item.icon),
      h("span", { class: "level-word" }, word, room));
    button.addEventListener("click", () => pick(item.kind, button));
    return { ...item, button, word, room };
  });
  const group = h("div", { class: "segments segment-icons level-choice", role: "group" },
    ...buttons.map(({ button }) => button), h("span", { class: "segment-indicator", "aria-hidden": "true" }));
  return {
    group,
    buttons,
    /** Shows `level` as chosen. Each word and tip is set again, so a change of language reaches them. */
    show(level: AccessLevel, total: number): void {
      group.setAttribute("aria-label", t("levelLabel"));
      for (const item of buttons) {
        const word = levelWord(t, level, item.kind, total);
        setText(item.word, word);
        setText(item.room, item.kind === "custom" ? fill(t("levelCustomCount"), { n: total, m: total }) : word);

        const tip = `${word}. ${t(item.hint)}`;
        setAttribute(item.button, "aria-label", tip);
        setAttribute(item.button, "data-tip", tip);
        setAttribute(item.button, "aria-pressed", String(item.kind === level.kind));
      }
    },
  };
}

/** The window that lists the capabilities by module, one switch and one plain line each. */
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
  let save: ((capabilities: CapabilityId[]) => Promise<void> | void) | undefined;
  let saving = false;

  const intro = bind(h("p", { class: "setting-note capability-intro" }), "capabilitiesIntro");
  const list = h("div", { class: "capability-list" });
  const none = bind(h("p", { class: "setting-note capability-none", "data-warning": "" }), "capabilitiesNone");
  const cancel = bind(h("button", { type: "button", class: "text-button" }), "cancel");
  const submit = h("button", { type: "submit", class: "access-action" }, icon("check"), bind(h("span"), "capabilitiesSave"));
  body.append(intro, list, none, h("div", { class: "action-footer" }, h("span", { class: "action-spacer" }), cancel, submit));

  function build(): void {
    const modules = [...new Set(registry.map(item => item.module))];
    list.replaceChildren(...modules.map(module => {
      const rows = registry.filter(item => item.module === module).map(({ id }) => {
        const text = capabilityText[id];
        const input = h("input", { type: "checkbox", switch: true, role: "switch" });
        input.checked = chosen.has(id);
        input.dataset.capability = id;
        input.addEventListener("change", () => {
          if (input.checked) chosen.add(id);
          else chosen.delete(id);
          render();
        });
        // A capability that this window has no words for, from a newer app there, shows its id.
        const label = h("span", { class: "setting-label" }, h("span", {}, text ? t(text.label) : id));
        return h("label", { class: "setting-row capability-row" }, icon(text?.icon ?? "info"), label,
          h("div", { class: "device-end" }, h("span", { class: "switch" }, input, h("span", { "aria-hidden": "true" }))));
      });
      const heading = h("div", { class: "device-subhead" }, h("h3", {}, moduleNames[module] ? t(moduleNames[module]) : module));
      return h("section", { class: "capability-module" }, heading, ...rows);
    }));
    host.refreshIcons();
  }

  function render(): void {
    setText(title, fill(t("capabilitiesTitle"), { name }));
    setHidden(none, chosen.size > 0);
    if (submit.disabled !== saving) submit.disabled = saving;
  }

  const dialog = mountWindow(shell, close, { onClose: () => {
    save = undefined;
    saving = false;
  } });

  cancel.addEventListener("click", () => dialog.close());
  body.addEventListener("submit", event => {
    event.preventDefault();
    if (!save || saving) return;
    saving = true;
    render();
    // The order of the registry, so the list reads the same everywhere.
    const capabilities = registry.map(({ id }) => id).filter(id => chosen.has(id));
    void Promise.resolve(save(capabilities)).then(() => dialog.close(), () => {
      saving = false;
      render();
    });
  });

  return {
    /** Opens the window for the device `device` with `current` chosen. `onSave` gets the list in the order of the registry. */
    open(device: string, capabilities: DeclaredCapability[], current: AccessLevel, from: HTMLElement,
      onSave: (capabilities: CapabilityId[]) => Promise<void> | void): void {
      name = device;
      registry = capabilities;
      chosen = new Set(current.kind === "full" ? capabilities.map(({ id }) => id)
        : current.kind === "paired" ? ["mailbox" as const] : current.capabilities);
      save = onSave;
      saving = false;
      build();
      render();
      dialog.open(from, submit);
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
