import { desktop, type AppNotification } from "../bridge/desktop";
import { messages, type Language, type Message } from "../i18n/messages";
import { age, type AgeUnit } from "../ui/time";
import { mountWindow } from "../ui/windows";
import { fill, h } from "../ui/dom";
import { actionButton, confirmInline } from "../ui/ui";
import { only, setHidden, swap } from "../ui/motion";

const ageMessages: Record<Exclude<AgeUnit, "seconds">, Message> = {
  minutes: "minutesAgo", hours: "hoursAgo", days: "daysAgo",
};
const kindIcons: Record<AppNotification["kind"], string> = {
  message: "mail", error: "triangle-alert", update: "download", info: "info",
};
/** Characters to reserve for the age of a row. Its longest text is `hace 99 min`. */
export const BELL_AGE_WIDTH = 11;

function isMessage(key: string): key is Message {
  return Object.prototype.hasOwnProperty.call(messages.en, key);
}

type Row = { root: HTMLLIElement; title: HTMLElement; detail: HTMLElement; time: HTMLElement; go: HTMLElement; entry: AppNotification };

/**
 * The bell in the title bar and its window. It is live, not a history: an entry that states something still true
 * (`live`) stays until that ends, and news goes once the person has seen it, when the window closes. Text that a
 * device sent is set as text only.
 */
export function mountBell({ translate, language, refreshIcons, navigate }: {
  translate: (message: Message) => string;
  language: () => Language;
  refreshIcons: () => void;
  /** Opens a place of the panel, such as a view name. */
  navigate: (route: string) => void;
}) {
  const tip = document.querySelector<HTMLElement>(".bell-tip")!;
  const button = document.getElementById("bell-button") as HTMLButtonElement;
  const count = document.getElementById("bell-count")!;
  const overlay = document.getElementById("bell-window")!;
  const list = document.getElementById("bell-list")!;
  const empty = document.getElementById("bell-empty")!;
  const close = document.getElementById("bell-close") as HTMLButtonElement;
  const idle = document.getElementById("bell-footer-idle")!;
  const confirm = document.getElementById("bell-footer-confirm")!;
  const clear = actionButton({ icon: "list-x", label: h("span", { "data-text": "notificationsClear" }, messages.en.notificationsClear), onClick: () => showConfirm(true) });
  document.getElementById("bell-clear")!.replaceWith(clear);
  const ask = confirmInline({
    question: h("span", { "data-text": "notificationsClearConfirm" }, messages.en.notificationsClearConfirm),
    detail: h("span", { "data-text": "notificationsClearDetail" }, messages.en.notificationsClearDetail),
    yes: h("span", { "data-text": "notificationsClearYes" }, messages.en.notificationsClearYes), yesIcon: "list-x",
    onNo: () => showConfirm(false),
    onYes: () => {
      showConfirm(false);
      void desktop.clearNotifications().catch(() => {});
    },
  });
  confirm.append(ask.root);
  const rows = new Map<string, Row>();
  let entries: AppNotification[] = [];
  let renderedLanguage: Language | undefined;
  let revision = 0;

  setHidden(tip, false);

  function title(entry: AppNotification): string {
    return isMessage(entry.key) ? fill(translate(entry.key), entry.params) : entry.key;
  }

  function detail(entry: AppNotification): string {
    const key = entry.params.detail;
    return key && isMessage(key) ? fill(translate(key), entry.params) : "";
  }

  function elapsed(at: number): string {
    const { value, unit } = age(Date.now() / 1000 - at);
    return unit === "seconds" ? translate("justNow") : fill(translate(ageMessages[unit]), { n: value });
  }

  function build(entry: AppNotification): Row {
    const root = document.createElement("li");
    const rowButton = document.createElement("button");
    rowButton.type = "button";
    rowButton.className = "bell-row";
    const kind = document.createElement("span");
    kind.className = "bell-kind";
    kind.dataset.kind = entry.kind;
    const icon = document.createElement("i");
    icon.dataset.lucide = kindIcons[entry.kind];
    kind.append(icon);
    const text = document.createElement("span");
    text.className = "bell-text";
    const titleNode = document.createElement("strong");
    const detailNode = document.createElement("span");
    text.append(titleNode, detailNode);
    const time = document.createElement("span");
    time.className = "bell-age";
    // A chevron says that the row leads somewhere: the whole row is the action.
    const go = document.createElement("i");
    go.className = "bell-go";
    go.dataset.lucide = "chevron-right";
    rowButton.append(kind, text, time, go);
    rowButton.addEventListener("click", () => {
      const current = rows.get(entry.id)?.entry ?? entry;
      // Opened, news is no longer new. A live entry stays until what it states ends.
      if (!current.live) void desktop.dismissNotifications([current.id]).catch(() => {});
      dialog.close();
      if (current.route && current.route !== "bell") navigate(current.route);
    });
    root.append(rowButton);
    return { root, title: titleNode, detail: detailNode, time, go, entry };
  }

  function urgent(entry: AppNotification): boolean {
    return entry.kind === "error" && !!entry.live && entry.params.detail !== "permissionRequired";
  }

  function update(row: Row, entry: AppNotification): void {
    row.entry = entry;
    row.root.toggleAttribute("data-urgent", urgent(entry));
    row.title.textContent = title(entry);
    row.detail.textContent = detail(entry);
    setHidden(row.detail, row.detail.textContent === "");
    row.time.textContent = elapsed(entry.at);
    row.go.toggleAttribute("data-none", !entry.route || entry.route === "bell");
  }

  function renderCount(): void {
    // Every entry is still new, so the count is the list.
    const shown = entries.length;
    count.toggleAttribute("data-alert", entries.some(entry => entry.kind === "error"));
    count.toggleAttribute("data-urgent", entries.some(urgent));
    setHidden(count, shown === 0);
    count.textContent = shown > 99 ? "99+" : String(shown);
    button.setAttribute("aria-label", shown ? fill(translate("notificationsUnread"), { n: shown }) : translate("notifications"));
    clear.disabled = entries.length === 0;
  }

  function render(): void {
    const languageChanged = renderedLanguage !== language();
    renderedLanguage = language();
    let added = false;
    const shown = entries.map(entry => {
      let row = rows.get(entry.id);
      if (!row) {
        row = build(entry);
        rows.set(entry.id, row);
        added = true;
      }
      update(row, entry);
      return row.root;
    });
    for (const [id, row] of rows) {
      if (!entries.some(entry => entry.id === id)) {
        row.root.remove();
        rows.delete(id);
      }
    }
    list.replaceChildren(...shown);
    setHidden(empty, entries.length > 0);
    renderCount();
    if (added || languageChanged) refreshIcons();
  }

  async function refresh(): Promise<void> {
    const current = ++revision;
    try {
      const next = await desktop.listNotifications();
      if (current !== revision) return;
      entries = next;
      render();
      if (dialog.isOpen()) markSeen();
    } catch {
      // The bell keeps what it showed. The next change reads it again.
    }
  }

  function showConfirm(open: boolean): void {
    only([idle, confirm], open ? [confirm] : [idle]);
    (open ? ask.no : clear).focus();
  }

  /** The news that the open window showed. It goes when the window closes. */
  const seen = new Set<string>();
  function markSeen(): void {
    for (const entry of entries) if (!entry.live) seen.add(entry.id);
  }
  const dialog = mountWindow(overlay, close, {
    onClose: () => {
      button.setAttribute("aria-expanded", "false");
      const ids = [...seen].filter(id => entries.some(entry => entry.id === id));
      seen.clear();
      if (ids.length) void desktop.dismissNotifications(ids).catch(() => {});
    },
  });
  function setOpen(): void {
    if (dialog.isOpen()) return;
    button.setAttribute("aria-expanded", "true");
    swap([idle], [confirm]);
    // The ages move on while the window is closed.
    for (const row of rows.values()) row.time.textContent = elapsed(row.entry.at);
    list.scrollTop = 0;
    dialog.open(button, close);
    markSeen();
  }

  button.addEventListener("click", () => {
    // The bell closes its own window too.
    if (dialog.isOpen()) return dialog.close();
    setOpen();
    void refresh();
  });
  void desktop.onNotificationsChanged(() => void refresh());
  void refresh();

  return {
    render,
    refresh,
    open(): void {
      setOpen();
      void refresh();
    },
  };
}
