import { type MailboxParty, type DeviceKind } from "../bridge/desktop";
import { mountActionWindows } from "./device-actions";
import { mountFilesExplorer } from "./device-explorer";
import { mountFilesGrantWindow } from "./device-files";
import { mountShellWindow } from "./device-shell";
import { mountCapabilityWindow } from "./device-capabilities";
import { type Message } from "../i18n/messages";
import { fill, setAttribute, h, icon, type Child } from "../ui/dom";
import { setHidden, fadeText, reducedMotion } from "../ui/motion";
import { tip, iconButton as iconButtonOf, withReason, actionButton, textField, confirmInline, settingRow as settingRowOf } from "../ui/ui";
import { age, type AgeUnit } from "../ui/time";
import type { SavedAction, MailboxSummary, DeclaredCapability, CapabilityId } from "../bridge/desktop";
import type { Target } from "./device-actions";
import type { Explained } from "../ui/ui";
import type { DevicesContext } from "./device-context";
import { type Row } from "./device-context";

const closeDelay = 300;
const ageMessages: Record<Exclude<AgeUnit, "seconds">, Message> = {
  minutes: "minutesAgo", hours: "hoursAgo", days: "daysAgo",
};
const kindIcons: Record<DeviceKind, string> = { laptop: "laptop", desktop: "monitor" };
/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type UiApi = {
  elapsed: (since: number) => string;
  windows: { openForm: (action: SavedAction | undefined, trigger: HTMLElement) => void; openSchedule: (target: Target, action: SavedAction, trigger: HTMLElement) => void; openRun: (target: Target, action: { name: string; }, runId: string, trigger: HTMLElement | undefined) => void; closeAll(): void; retranslate(): void; };
  iconButton: (label: string, name: string, extra?: string) => Explained & { setLabel(text: string): void; };
  oneLine: (name: HTMLElement) => HTMLElement;
  confirmAsk: (question: string | HTMLElement, yesLabel: string, yes: () => void, no: () => void, options?: { icon?: string; shown?: boolean }) => { root: HTMLElement; question: HTMLElement; yes: HTMLButtonElement; no: HTMLButtonElement; };
  mailboxOf: (party: MailboxParty) => MailboxSummary | undefined;
  capabilityWindow: { open(device: string, capabilities: DeclaredCapability[], current: CapabilityId[], from: HTMLElement, onChange: (capabilities: CapabilityId[]) => Promise<void> | void): void; isOpen: () => boolean; closeAll(): void; retranslate(): void; };
  shells: { open: (next: { id: string; name: string; }, from: HTMLElement) => void; closeAll(): void; retranslate(): void; };
  fileGrants: { open: (next: { id: string; name: string; }, from: HTMLElement) => void; closeAll(): void; retranslate(): void; };
  mailboxButton: () => { set(unread: number, blocked?: string): void; button: HTMLButtonElement; root: HTMLElement; disable(reason: string | undefined, name?: string): void; setLabel(text: string): void; };
  kindIcon: (kind: DeviceKind) => HTMLElement;
  setTip: (root: HTMLElement, text: string) => void;
  list: <T extends { id: string; }>(parent: HTMLElement, signature: (item: T) => string, build: (item: T) => Row<T>) => { sync(items: readonly T[]): void; };
  searchField: (label: Message, onChange: () => void) => { root: HTMLDivElement; query: () => string; };
  tabBody: (...content: (Node | false)[]) => { root: HTMLDivElement; scroll: HTMLDivElement; say(text: string, warning?: boolean): void; };
  tabColumn: (body: ReturnType<(...content: (Node | false)[]) => { root: HTMLDivElement; scroll: HTMLDivElement; say(text: string, warning?: boolean): void; }>, head?: HTMLElement) => HTMLElement;
  seconds: () => number;
  bindTip: (control: { root: HTMLElement; button: HTMLButtonElement; }, key: Message) => void;
  overlayRow: (name: string, label: Message, tag?: "div" | "label", ...end: Child[]) => { text: HTMLSpanElement; root: HTMLElement; };
  filtered: (input: HTMLInputElement, filter: (text: string) => string, changed: () => void) => void;
  explorer: { open: (next: { id: string; name: string; }, from: HTMLElement) => void; closeAll(): void; retranslate(): void; };
  kindTile: (kind: DeviceKind) => HTMLElement;
  labelButton: (label: string, name: string, extra?: string) => { word: HTMLSpanElement; button: HTMLButtonElement; root: HTMLElement; disable(reason: string | undefined, name?: string): void; rename(text: string): void; };
};

export function mountDeviceUi(ctx: DevicesContext): UiApi {
  const { t, track, host, bind, searches } = ctx;

  const mailboxOf = (party: MailboxParty) => ctx.mailboxes.find(entry =>
    "device" in party ? "device" in entry.party && entry.party.device === party.device : "peer" in entry.party && entry.party.peer === party.peer);

  function seconds(): number {
    return Date.now() / 1000;
  }

  function elapsed(since: number): string {
    const { value, unit } = age(seconds() - since);
    return unit === "seconds" ? t("justNow") : fill(t(ageMessages[unit]), { n: value });
  }

  function setTip(root: HTMLElement, text: string): void {
    setAttribute(root, "data-tip", text);
  }

  /** A name on one line. It ends in an ellipsis when it does not fit, and a tip then shows the whole name. */
  function oneLine(name: HTMLElement): HTMLElement {
    const root = tip({ class: "name-tip" }, name);
    root.addEventListener("pointerenter", () => {
      if (name.scrollWidth > name.clientWidth) root.setAttribute("data-tip", name.textContent ?? "");
      else root.removeAttribute("data-tip");
    });
    return root;
  }

  function bindTip(control: { root: HTMLElement; button: HTMLButtonElement }, key: Message): void {
    track(() => {
      setTip(control.root, t(key));
      setAttribute(control.button, "aria-label", t(key));
    }, false);
  }

  const windows = mountActionWindows({
    translate: key => host.translate(key),
    language: () => host.language(),
    refreshIcons: () => host.refreshIcons(),
    fail: error => host.fail(error),
    changed: () => void ctx.refreshActions(),
  });

  const shells = mountShellWindow({
    translate: key => host.translate(key),
    language: () => host.language(),
    refreshIcons: () => host.refreshIcons(),
    fail: error => host.fail(error),
    changed: () => void ctx.refresh(),
  });

  const capabilityWindow = mountCapabilityWindow({
    translate: key => host.translate(key),
    refreshIcons: () => host.refreshIcons(),
  });

  const fileGrants = mountFilesGrantWindow({
    translate: key => host.translate(key),
    language: () => host.language(),
    refreshIcons: () => host.refreshIcons(),
    fail: error => host.fail(error),
    changed: () => void ctx.refresh(),
    home: () => ctx.overview?.thisDevice.home ?? null,
  });

  const explorer = mountFilesExplorer({
    translate: key => host.translate(key),
    language: () => host.language(),
    refreshIcons: () => host.refreshIcons(),
    fail: error => host.fail(error),
  });

  /** An icon-only button of the library, by its name, its icon and the classes of its place. */
  function iconButton(label: string, name: string, extra = "") {
    return iconButtonOf({ icon: name, label, class: extra || undefined });
  }

  /** An action button with an icon and a word, in a tip that says why while it is off (`withReason`). */
  function labelButton(label: string, name: string, extra = "") {
    const word = h("span", {}, label);
    return { ...withReason(actionButton({ icon: name, label: word, class: extra || undefined }), label), word };
  }

  /** The mailbox button of a row, with the count of what is new. */
  function mailboxButton() {
    const base = iconButton(t("mailbox"), "mail", "outlined mailbox-button");
    const count = h("span", { class: "mailbox-count", "aria-hidden": "true", hidden: true });
    base.button.append(count);
    base.button.setAttribute("aria-haspopup", "dialog");
    base.root.classList.add("mailbox-tip");
    return {
      ...base,
      /** Shows the count of what is new. With `blocked`, the button is off and its wrapper's tip says why. */
      set(unread: number, blocked?: string): void {
        setHidden(count, unread === 0);
        const text = unread > 99 ? "99+" : String(unread);
        if (count.textContent !== text) count.textContent = text;
        const label = unread ? fill(t("mailboxUnread"), { n: unread }) : t("mailbox");
        base.disable(blocked, label);
        setAttribute(base.button, "aria-label", blocked ? `${label}. ${blocked}` : label);
      },
    };
  }

  /**
   * The body of a tab: a scroll area that fills the panel under its header line. A message takes the area's place and is
   * centered in it, and the content under it cannot be reached while it shows.
   */
  function tabBody(...content: (Node | false)[]) {
    const scroll = h("div", { class: "tab-scroll" }, ...content);
    const message = h("p", { class: "tab-empty", "aria-hidden": "true" });
    const root = h("div", { class: "tab-body" }, scroll, message);
    return {
      root,
      scroll,
      /** Shows `text` in place of the content. An empty text brings the content back. */
      say(text: string, warning = false): void {
        const showing = text !== "";
        if (showing) fadeText(message, text);
        message.toggleAttribute("data-warning", warning);
        root.toggleAttribute("data-empty", showing);
        scroll.inert = showing;
        setAttribute(message, "aria-hidden", String(!showing));
        message.setAttribute("role", showing ? "status" : "presentation");
      },
    };
  }

  /** The header line of a tab and the area under it. */
  function tabColumn(body: ReturnType<typeof tabBody>, head?: HTMLElement): HTMLElement {
    return h("div", { class: "tab-column" }, ...(head ? [head] : []), body.root);
  }

  /** A search field for the header line of a tab. `onChange` runs as the user types and when the field is cleared. */
  function searchField(label: Message, onChange: () => void) {
    const input = textField({}) as HTMLInputElement;
    const clear = iconButton(t("clearSearch"), "x");
    setHidden(clear.root, true);
    const root = h("div", { class: "tab-search" }, icon("search"), input, clear.root);
    const change = (): void => {
      setHidden(clear.root, input.value === "");
      onChange();
    };
    input.addEventListener("input", change);
    input.addEventListener("keydown", event => {
      if (event.key === "Escape" && input.value !== "") {
        event.stopPropagation();
        input.value = "";
        change();
      }
    });
    clear.button.addEventListener("click", () => {
      input.value = "";
      change();
      input.focus();
    });
    bind(input, label, "placeholder");
    bind(input, label, "aria-label");
    track(() => {
      setTip(clear.root, t("clearSearch"));
      setAttribute(clear.button, "aria-label", t("clearSearch"));
    }, false);
    searches.add(() => {
      if (input.value === "") return false;
      input.value = "";
      setHidden(clear.root, true);
      return true;
    });
    return { root, query: (): string => input.value.trim().toLocaleLowerCase() };
  }

  /**
   * Keeps one element for each row of a list and updates it in place. A row is rebuilt when its signature
   * changes, which is its name, its icon, or the language. A new row opens and a removed row closes over a short time.
   */
  function list<T extends { id: string }>(
    parent: HTMLElement, signature: (item: T) => string, build: (item: T) => Row<T>,
  ) {
    const entries = new Map<string, { signature: string; shell: HTMLElement; row: Row<T> }>();
    let first = true;
    return {
      sync(items: readonly T[]): void {
        const animate = !first && !reducedMotion.matches && !parent.closest("[hidden]");
        first = false;
        const seen = new Set<string>();
        let previous: HTMLElement | undefined;
        for (const item of items) {
          seen.add(item.id);
          const current = signature(item);
          let entry = entries.get(item.id);
          let created = false;
          if (entry && entry.signature !== current) {
            entry.row.dispose?.();
            entry.shell.remove();
            entries.delete(item.id);
            entry = undefined;
          }
          if (!entry) {
            const row = build(item);
            const shell = h("div", { class: "collapse" }, h("div", {}, row.root));
            entry = { signature: current, shell, row };
            entries.set(item.id, entry);
            created = true;
            ctx.built = true;
          }
          entry.row.update(item);
          const { shell } = entry;
          const expected = previous ? previous.nextElementSibling : parent.firstElementChild;
          if (shell !== expected) parent.insertBefore(shell, expected);
          if (created) {
            // A new row starts closed and opens on the next frame, so the rows under it move instead of jumping.
            if (animate) {
              void shell.offsetHeight;
            }
            shell.setAttribute("data-open", "");
          }
          previous = shell;
        }
        for (const [id, { shell }] of entries) {
          if (seen.has(id)) continue;
          entries.get(id)?.row.dispose?.();
          entries.delete(id);
          shell.removeAttribute("data-open");
          shell.setAttribute("inert", "");
          if (animate) window.setTimeout(() => shell.remove(), closeDelay);
          else shell.remove();
        }
      },
    };
  }

  function kindIcon(kind: DeviceKind): HTMLElement {
    const node = icon(kindIcons[kind] ?? "monitor");
    node.classList.add("device-kind");
    return node;
  }

  /** The tile of a device: its kind as an icon on a tint of its own. */
  function kindTile(kind: DeviceKind): HTMLElement {
    return h("span", { class: "device-tile", "data-kind": kind }, kindIcon(kind));
  }

  /** The one question of a row that asks before it acts, hidden until the row shows it (`confirmInline`). */
  function confirmAsk(question: string | HTMLElement, yesLabel: string, yes: () => void, no: () => void, options: { icon?: string; shown?: boolean } = {}) {
    return confirmInline({ question, yes: yesLabel, yesIcon: options.icon, onYes: yes, onNo: no, hidden: !options.shown });
  }

  /** A line of a window: an icon, a label that follows the language, and the control at the end. */
  function overlayRow(name: string, label: Message, tag: "div" | "label" = "div", ...end: Child[]) {
    const text = h("span", { class: "setting-label" }, bind(h("span"), label));
    return { text, root: settingRowOf({ icon: name, label: text, as: tag, control: h("div", { class: "device-end" }, ...end) }) };
  }

  /** A text field that keeps only what its alphabet allows as the user types, and the caret where it was. */
  function filtered(input: HTMLInputElement, filter: (text: string) => string, changed: () => void): void {
    input.addEventListener("input", () => {
      const start = input.selectionStart ?? input.value.length;
      const next = filter(input.value);
      if (next !== input.value) {
        const caret = filter(input.value.slice(0, start)).length;
        input.value = next;
        input.setSelectionRange(caret, caret);
      }
      changed();
    });
  }
  return { elapsed, windows, iconButton, oneLine, confirmAsk, mailboxOf, capabilityWindow, shells, fileGrants, mailboxButton, kindIcon, setTip, list, searchField, tabBody, tabColumn, seconds, bindTip, overlayRow, filtered, explorer, kindTile, labelButton };
}
