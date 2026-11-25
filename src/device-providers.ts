import { desktop, type ProviderServerState } from "./desktop";
import type { Language, Message } from "./messages";
import { anyIcon, h, icon } from "./cards";
import { fadeText } from "./motion";
import { formatClock, isToday } from "./time";

// The window that asks which provider servers of this Mac another device may use, and for how long.
// Only the person at this device sees it. The device name comes from the other device, so it is only ever set as text.
// The key of each server stays on this Mac: the other device sends its requests here over SSH.

type Host = {
  translate(key: Message): string;
  language(): Language;
  refreshIcons(): void;
  /** Shows the notice of a failed change. `error` is the code that the app sent, when it sent one. */
  fail(error: unknown): void;
  /** Called when the providers grant of a device changed, so the lists read it again. */
  changed(): void;
};

type Choice = "hour" | "two" | "custom" | "off";
type Which = "all" | "chosen";

/** The shortest and the longest time that can be granted, in minutes. The app checks them again. */
const MIN_MINUTES = 1;
const MAX_MINUTES = 24 * 60;
/** How often the time that the sharing ends at is worked out again while the window is open. */
const clockTick = 15000;
const presets: Record<"hour" | "two", number> = { hour: 60, two: 120 };
// The same durations as the Files grant.
const choices: { id: Choice; label: Message; icon: string }[] = [
  { id: "hour", label: "shellOneHour", icon: "timer" },
  { id: "two", label: "shellTwoHours", icon: "hourglass" },
  { id: "custom", label: "shellCustom", icon: "pencil" },
  { id: "off", label: "shellUntilOff", icon: "infinity" },
];
const whichChoices: { id: Which; label: Message; icon: string }[] = [
  { id: "all", label: "providersAll", icon: "layers" },
  { id: "chosen", label: "providersChosen", icon: "list" },
];

function setText(node: HTMLElement, text: string): void {
  if (node.textContent !== text) node.textContent = text;
}

function fill(text: string, values: Record<string, string | number>): string {
  return text.replace(/\{(\w+)\}/g, (marker, key: string) => key in values ? String(values[key]) : marker);
}

export function mountProvidersGrantWindow(host: Host) {
  const t = host.translate;
  const labelled: (() => void)[] = [];

  function bind<T extends HTMLElement>(node: T, key: Message, attribute?: string): T {
    const apply = (): void => {
      if (attribute) node.setAttribute(attribute, t(key));
      else setText(node, t(key));
    };
    apply();
    labelled.push(apply);
    return node;
  }

  function info(key: Message): HTMLElement {
    const node = h("span", { class: "tip option-info", tabindex: "0", role: "img" }, icon("info"));
    const apply = (): void => {
      node.setAttribute("data-tip", t(key));
      node.setAttribute("aria-label", t(key));
    };
    apply();
    labelled.push(apply);
    return node;
  }

  function choice<T extends string>(items: { id: T; label: Message; icon: string }[], label: Message, onPick: (id: T) => void) {
    const buttons = items.map(({ id, label: key, icon: name }) => {
      const button = h("button", { type: "button", "aria-pressed": "false" }, icon(name), bind(h("span"), key));
      button.addEventListener("click", () => onPick(id));
      return { id, button };
    });
    const group = h("div", { class: "segments segment-icons files-choice", role: "group", style: `--segment-count: ${items.length}` },
      ...buttons.map(({ button }) => button), h("span", { class: "segment-indicator", "aria-hidden": "true" }));
    bind(group, label, "aria-label");
    return {
      group,
      select(selected: T): void {
        for (const { id, button } of buttons) button.setAttribute("aria-pressed", String(id === selected));
      },
    };
  }

  function collapse(...children: HTMLElement[]) {
    const root = h("div", { class: "collapse", inert: true }, h("div", {}, ...children));
    return {
      root,
      set(open: boolean): void {
        root.toggleAttribute("data-open", open);
        root.toggleAttribute("inert", !open);
      },
    };
  }

  const shell = document.getElementById("providers-grant-window")!;
  const title = document.getElementById("providers-grant-title")!;
  const body = document.getElementById("providers-grant-body") as HTMLFormElement;
  const close = document.getElementById("providers-grant-close") as HTMLButtonElement;

  let device: { id: string; name: string } | undefined;
  let trigger: HTMLElement | undefined;
  let which: Which = "all";
  let chosenServers = new Set<string>();
  let servers: ProviderServerState[] = [];
  let duration: Choice = "hour";
  let saving = false;
  let ticker: number | undefined;
  /** Ends the answer of an earlier read or save when the window closed or opened again. */
  let session = 0;

  const whichChoice = choice(whichChoices, "providersWhich", id => {
    which = id;
    render();
  });
  const whichRow = h("div", { class: "shell-duration-row" },
    h("span", { class: "setting-label" }, icon("sparkles"), bind(h("span"), "providersWhich"), info("providersWhichHelp")), whichChoice.group);
  const list = h("ul", { class: "files-folders providers-servers" });
  const listBox = collapse(h("div", { class: "files-folders-box" }, list));
  const chooseNote = h("p", { class: "setting-note files-note", "data-warning": true });
  const chooseNoteBox = collapse(chooseNote);
  const keyNote = h("p", { class: "shell-warning files-allows" });
  const durationChoice = choice(choices, "shellDuration", id => {
    duration = id;
    if (id !== "custom") fields(id === "off" ? undefined : presets[id]);
    render();
    if (id === "custom") hoursField.focus();
  });
  const durationRow = h("div", { class: "shell-duration-row" },
    h("span", { class: "setting-label" }, icon("timer"), bind(h("span"), "shellDuration")), durationChoice.group);
  const digits = (text: string, length: number): string => text.replace(/\D/g, "").slice(0, length);
  const hoursField = h("input", {
    class: "field shell-field", type: "text", inputmode: "numeric", maxlength: "2", autocomplete: "off", spellcheck: "false",
  });
  const minutesField = h("input", {
    class: "field shell-field", type: "text", inputmode: "numeric", maxlength: "2", autocomplete: "off", spellcheck: "false",
  });
  bind(hoursField, "shellHoursLabel", "aria-label");
  bind(minutesField, "shellMinutesLabel", "aria-label");
  const endNote = h("span", { class: "setting-note shell-end" });
  const timeRow = h("div", { class: "setting-row shell-time-row" },
    icon("clock"),
    h("div", { class: "shell-time-text" }, bind(h("span", { class: "setting-label" }), "shellTime"), endNote),
    h("div", { class: "device-end shell-time-fields" },
      hoursField, bind(h("span", { class: "shell-unit" }), "shellHoursUnit"),
      minutesField, bind(h("span", { class: "shell-unit" }), "shellMinutesUnit")));
  const logNote = bind(h("p", { class: "setting-note shell-log-note" }), "providersLogNote");
  const cancel = bind(h("button", { type: "button", class: "text-button" }), "cancel");
  const allow = h("button", { type: "submit", class: "access-action" }, icon("sparkles"), bind(h("span"), "providersAllow"));
  body.append(whichRow, listBox.root, chooseNoteBox.root, keyNote, durationRow, timeRow, logNote,
    h("div", { class: "action-footer" }, h("span", { class: "action-spacer" }), cancel, allow));

  function fields(minutes: number | undefined): void {
    hoursField.value = minutes === undefined ? "" : String(Math.floor(minutes / 60));
    minutesField.value = minutes === undefined ? "" : String(minutes % 60);
  }

  /** The minutes that the fields say, `null` for no end, and `undefined` for a time that cannot be granted. */
  function chosen(): number | null | undefined {
    if (duration === "off") return null;
    if (hoursField.value === "" && minutesField.value === "") return undefined;
    const total = Number(hoursField.value || "0") * 60 + Number(minutesField.value || "0");
    return Number.isInteger(total) && total >= MIN_MINUTES && total <= MAX_MINUTES && Number(minutesField.value || "0") < 60
      ? total : undefined;
  }

  /** One row per server of this Mac, with a switch. Rows change only when the servers or the language do. */
  function renderServers(): void {
    const signature = JSON.stringify([servers.map(server => [server.id, server.name, server.icon]), host.language()]);
    if (list.dataset.signature !== signature) {
      list.dataset.signature = signature;
      list.replaceChildren(...servers.map(server => {
        const input = h("input", { type: "checkbox", role: "switch", "data-server": server.id, "aria-label": server.name });
        input.addEventListener("change", () => {
          if (input.checked) chosenServers.add(server.id);
          else chosenServers.delete(server.id);
          render();
        });
        return h("li", { class: "files-folder" }, anyIcon(server.icon), h("span", { class: "providers-server-name" }, server.name),
          h("label", { class: "switch" }, input, h("span", { "aria-hidden": "true" })));
      }));
      host.refreshIcons();
    }
    for (const input of list.querySelectorAll<HTMLInputElement>("input[data-server]")) input.checked = chosenServers.has(input.dataset.server!);
  }

  function render(): void {
    if (!device) return;
    whichChoice.select(which);
    durationChoice.select(duration);
    renderServers();
    listBox.set(which === "chosen" && servers.length > 0);
    const marked = servers.filter(server => chosenServers.has(server.id)).length;
    const missing: Message | undefined = servers.length === 0 ? "providersNoServers" : which === "chosen" && marked === 0 ? "providersNoneChosen" : undefined;
    // The last text stays while the note closes.
    if (missing) setText(chooseNote, t(missing));
    chooseNoteBox.set(missing !== undefined);
    fadeText(keyNote, fill(t("providersKeyNote"), { name: device.name }));
    const custom = duration === "custom";
    for (const field of [hoursField, minutesField]) if (field.disabled !== !custom) field.disabled = !custom;
    const minutes = chosen();
    if (minutes === null) setText(endNote, t("shellEndsNever"));
    else if (minutes === undefined) setText(endNote, t("shellTimeInvalid"));
    else {
      const end = Math.floor(Date.now() / 1000) + minutes * 60;
      setText(endNote, fill(t(isToday(end) ? "shellEndsToday" : "shellEndsLater"), { time: formatClock(end, host.language()) }));
    }
    endNote.toggleAttribute("data-warning", minutes === undefined);
    const ready = minutes !== undefined && !saving && missing === undefined;
    if (allow.disabled !== !ready) allow.disabled = !ready;
    setText(title, fill(t("providersGrantTitle"), { name: device.name }));
  }

  function open(next: { id: string; name: string }, from: HTMLElement): void {
    device = next;
    trigger = from;
    saving = false;
    const mine = ++session;
    which = "all";
    chosenServers = new Set();
    duration = "hour";
    fields(presets.hour);
    render();
    body.scrollTop = 0;
    shell.setAttribute("data-open", "");
    shell.inert = false;
    window.clearInterval(ticker);
    ticker = window.setInterval(render, clockTick);
    host.refreshIcons();
    allow.focus({ preventScroll: true });
    void desktop.getProviderServers().then(found => {
      if (mine !== session) return;
      servers = found;
      render();
    }, (error: unknown) => host.fail(error));
  }

  function closeWindow(restoreFocus = true): void {
    if (!shell.hasAttribute("data-open")) return;
    shell.removeAttribute("data-open");
    shell.inert = true;
    window.clearInterval(ticker);
    ticker = undefined;
    device = undefined;
    saving = false;
    session += 1;
    if (restoreFocus && trigger?.isConnected) trigger.focus();
  }

  for (const field of [hoursField, minutesField]) {
    field.addEventListener("focus", () => field.select());
    field.addEventListener("input", () => {
      const next = digits(field.value, 2);
      if (next !== field.value) field.value = next;
      render();
    });
  }
  close.addEventListener("click", () => closeWindow());
  cancel.addEventListener("click", () => closeWindow());
  shell.addEventListener("pointerdown", event => {
    if (event.target === shell) closeWindow();
  });
  body.addEventListener("submit", event => {
    event.preventDefault();
    const minutes = chosen();
    if (!device || saving || minutes === undefined || allow.disabled) return;
    saving = true;
    render();
    const mine = ++session;
    const all = which === "all";
    const ids = all ? [] : servers.filter(server => chosenServers.has(server.id)).map(server => server.id);
    void desktop.grantProviders(device.id, all, ids, minutes).then(() => {
      host.changed();
      if (mine === session) closeWindow();
    }, (error: unknown) => {
      if (mine !== session) return;
      saving = false;
      render();
      host.fail(error);
    });
  });

  return {
    open,
    closeTop(): boolean {
      if (!shell.hasAttribute("data-open")) return false;
      closeWindow();
      return true;
    },
    closeAll(): void {
      closeWindow(false);
    },
    retranslate(): void {
      for (const apply of labelled) apply();
      delete list.dataset.signature;
      render();
    },
  };
}
