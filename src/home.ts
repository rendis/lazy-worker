import { desktop, type DevicesOverview, type MeetingItem, type MeetingsState } from "./desktop";
import { h, icon, setText } from "./dom";
import type { Message } from "./messages";
import { formatMeetingLength, formatRecent, isToday } from "./time";
import { meetingTitle } from "./meeting-live";

/** How often Inicio reads the meetings and the devices while it shows. Tool statuses come from main every second. */
const MEETINGS_EVERY = 3000;
const DEVICES_EVERY = 10000;
const RECENT = 4;
const DEVICES_SHOWN = 3;

type Translate = (message: Message) => string;

/**
 * Inicio: what happens on this device today in three numbers, the tools with their power and Quick start, the recent
 * meetings and the devices. Every number is real: a part whose data cannot be read without asking the person (a locked
 * vault) says so and offers to open it, and never prompts by itself.
 */
export function mountHome(refreshIcons: () => void): { render: (translate: Translate) => void } {
  const view = document.querySelector<HTMLElement>('[data-module-view="tools"]')!;
  const el = (id: string) => document.getElementById(id)!;
  const live = document.getElementById("live-nav") as HTMLButtonElement;
  let translate: Translate | undefined;
  let state: MeetingsState | undefined;
  let meetings: MeetingItem[] | undefined;
  /** Why the meetings cannot be read: locked by Touch ID, none yet, or not on this device. */
  let meetingsGap: "locked" | "none" | "unsupported" | undefined;
  let devices: DevicesOverview | undefined;
  let lastDevices = 0;

  const t = (message: Message) => translate?.(message) ?? message;
  const locale = () => document.documentElement.lang || "en";

  async function readMeetings(): Promise<void> {
    try {
      state = await desktop.getMeetingsState();
      // The entry of a recording shows only while one runs.
      const recording = state.recording !== null;
      if (live.hidden === recording) live.hidden = !recording;
      if (!state.supported) { meetingsGap = "unsupported"; meetings = undefined; }
      // Reading an empty vault would make it; the library makes it with the first meeting.
      else if (!state.vault.exists) { meetingsGap = "none"; meetings = []; }
      else if (state.vault.locked) { meetingsGap = "locked"; meetings = undefined; }
      // The vault is read only while Inicio shows, and its titles leave the page when it hides.
      else if (view.hidden) { meetingsGap = undefined; meetings = undefined; }
      else {
        meetings = (await desktop.listMeetings()).meetings;
        meetingsGap = undefined;
      }
    } catch (error) {
      if (error === "meetingsLocked") { meetingsGap = "locked"; meetings = undefined; }
    }
  }

  async function readDevices(): Promise<void> {
    try {
      devices = await desktop.getDevices();
      lastDevices = Date.now();
    } catch {
      // A window that controls another device has no devices of its own here.
    }
  }

  async function poll(): Promise<void> {
    await readMeetings();
    // Inicio reads the devices only while it shows, and not more often than DEVICES_EVERY.
    if (!view.hidden && Date.now() - lastDevices > DEVICES_EVERY) await readDevices();
    paint();
  }

  function stat(id: string, value: string, foot: string): void {
    setText(el(`home-${id}-value`), value);
    setText(el(`home-${id}-foot`), foot);
  }

  function paint(): void {
    if (!translate) return;
    const today = meetings?.filter(item => isToday(item.startedAt)) ?? [];
    const open = meetings?.flatMap(item => item.tasks.filter(task => !task.done)) ?? [];
    if (meetingsGap === "locked" || meetingsGap === "unsupported") {
      const why = t(meetingsGap === "locked" ? "homeLocked" : "homeMeetingsUnsupported");
      stat("meetings", "—", why);
      stat("tasks", "—", why);
    } else if (!meetings) {
      // Not read yet, or Inicio is hidden and its titles left the page.
      stat("meetings", "—", "");
      stat("tasks", "—", "");
    } else {
      const seconds = today.reduce((sum, item) => sum + item.seconds, 0);
      stat("meetings", String(today.length), today.length ? t("homeRecorded").replace("{time}", formatMeetingLength(seconds)) : t("homeNoneToday"));
      const withTasks = meetings.filter(item => item.tasks.some(task => !task.done)).length;
      stat("tasks", String(open.length), !open.length ? t("homeNoTasks")
        : withTasks === 1 ? t("homeTasksFromOne") : t("homeTasksFrom").replace("{count}", String(withTasks)));
    }
    const list = devices?.devices ?? [];
    const online = list.filter(device => device.online === true).length;
    stat("devices", String(online), list.length ? t("homeDevicesOf").replace("{count}", String(list.length)) : t("homeNoDevicesShort"));
    paintMeetings();
    paintDevices(list);
  }

  /** Each list is made again only when what it shows changes, so a row under the pointer never flickers. */
  const shown = new Map<HTMLElement, string>();
  function fill(box: HTMLElement, signature: string, rows: () => HTMLElement[]): void {
    if (shown.get(box) === signature) return;
    shown.set(box, signature);
    box.replaceChildren(...rows());
    refreshIcons();
  }

  /** An empty list says why in one line, with the one action that changes it. */
  function empty(text: Message, action?: { words: Message; icon: string; go?: string; id?: string }): HTMLElement {
    const line = h("div", { class: "home-empty" }, h("span", {}, t(text)));
    if (action) {
      // Record is one component everywhere: its empty dotted ring, never an icon of its own.
      const record = action.icon === "record";
      line.append(h("button", { type: "button", class: `access-action outline home-link${record ? " record-button" : ""}`, "data-go": action.go, id: action.id },
        record ? h("span", { class: "record-dot", "aria-hidden": "true" }) : icon(action.icon), h("span", {}, t(action.words))));
    }
    return line;
  }

  function paintMeetings(): void {
    const box = el("home-meetings");
    if (meetingsGap === "locked") {
      fill(box, `locked:${t("homeUnlockMeetings")}`, () => [empty("homeUnlockMeetings", { words: "homeUnlock", icon: "fingerprint", id: "home-unlock" })]);
      return;
    }
    if (meetingsGap === "unsupported") {
      fill(box, `unsupported:${t("homeMeetingsUnsupported")}`, () => [empty("homeMeetingsUnsupported")]);
      return;
    }
    if (!meetings) {
      fill(box, "reading", () => []);
      return;
    }
    const recent = [...meetings].sort((a, b) => b.startedAt - a.startedAt).slice(0, RECENT);
    if (!recent.length) {
      fill(box, `none:${t("homeNoMeetings")}`, () => [empty("homeNoMeetings", { words: "homeRecord", icon: "record", id: "home-record-empty" })]);
      return;
    }
    const words = { today: t("homeToday"), yesterday: t("homeYesterday") };
    const signature = JSON.stringify([locale(), words, recent.map(item => [item.id, meetingTitle(item, t), item.startedAt, item.seconds, item.tasks.filter(task => !task.done).length])]);
    // Every title came from a meeting, so it goes in as text only.
    fill(box, signature, () => recent.map(item => {
      const open = item.tasks.filter(task => !task.done).length;
      return h("button", { type: "button", class: "home-row home-meeting", "data-go": "meetings" },
        h("span", { class: "home-row-title" }, meetingTitle(item, t)),
        h("span", { class: "home-row-meta" }, formatRecent(item.startedAt, locale(), words)),
        h("span", { class: "home-row-meta home-row-num" }, formatMeetingLength(item.seconds)),
        h("span", { class: "home-row-meta home-row-tasks" }, open ? (open === 1 ? t("homeTaskChip") : t("homeTasksChip").replace("{count}", String(open))) : ""),
        icon("chevron-right"));
    }));
  }

  function paintDevices(list: DevicesOverview["devices"]): void {
    const box = el("home-devices");
    if (!devices) {
      fill(box, "reading", () => []);
      return;
    }
    if (!list.length) {
      fill(box, `empty:${t("homeNoDevices")}`, () => [empty("homeNoDevices", { words: "homeConnectDevice", icon: "plus", go: "devices" })]);
      return;
    }
    const first = list.slice(0, DEVICES_SHOWN);
    const signature = JSON.stringify([t("homeOnline"), first.map(device => [device.name, device.kind, device.online])]);
    // Names come from other devices, so they go in as text only.
    fill(box, signature, () => first.map(device => {
      const state = device.online === true ? "online" : device.online === false ? "offline" : "unknown";
      // One line with an ellipsis, and the full name as its tip.
      return h("button", { type: "button", class: "home-row home-device", "data-go": "devices" },
        h("span", { class: "home-badge", "data-tone": "devices" }, icon(device.kind === "laptop" ? "laptop" : "monitor")),
        h("span", { class: "tip home-row-name", "data-tip": device.name }, h("span", { class: "home-row-title" }, device.name)),
        h("span", { class: "home-presence", "data-state": state },
          t(state === "online" ? "homeOnline" : state === "offline" ? "homeOffline" : "homeChecking")));
    }));
  }

  /** Opens a view through its sidebar entry, so the view and its section remember it as any other way in. */
  const go = (view: string) =>
    document.querySelector<HTMLButtonElement>(`.sidebar [data-view="${view}"], .sidebar [data-section-tools~="${view}"]`)?.click();
  /** Recording starts where it always does, in Meetings, so its checks and its permission prompts stay in one place. */
  const record = () => {
    go("meetings");
    document.querySelector<HTMLButtonElement>("[data-meetings-record]")?.click();
  };
  view.addEventListener("click", async event => {
    const target = event.target as Element;
    if (target.closest("#home-record, #home-record-empty")) return record();
    // The number of tasks opens their place in the library; the sidebar entry of the stat shows Meetings.
    if (target.closest("[data-home-tasks]")) document.querySelector<HTMLButtonElement>("[data-lib-tasks]")?.click();
    if (target.closest("#home-unlock")) {
      try {
        await desktop.unlockMeetings();
      } finally {
        await poll();
      }
      return;
    }
    const link = target.closest<HTMLElement>("[data-go]");
    if (link) go(link.dataset.go!);
  });
  live.addEventListener("click", () => go("meetings"));

  void poll();
  window.setInterval(() => void poll(), MEETINGS_EVERY);
  new MutationObserver(() => { if (!view.hidden) void poll(); }).observe(view, { attributes: true, attributeFilter: ["hidden"] });

  return {
    render(nextTranslate) {
      translate = nextTranslate;
      paint();
    },
  };
}
