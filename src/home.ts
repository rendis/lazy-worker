import { desktop, type DevicesOverview, type MeetingItem, type MeetingsState, type Statuses } from "./desktop";
import { h, icon, setText } from "./dom";
import type { Message } from "./messages";
import { formatMeetingDate, formatMeetingLength, formatSession, isToday } from "./time";

/** How often Inicio reads the meetings and the devices while it shows. Tool statuses come from main every second. */
const MEETINGS_EVERY = 3000;
const DEVICES_EVERY = 10000;
const RECENT = 4;
const DEVICES_SHOWN = 3;

type Translate = (message: Message) => string;

/**
 * Inicio: what happens on this device today, in four numbers, the tools with their power and Quick start, how to
 * start, the recent meetings and the devices. Every number is real: a part whose data cannot be read without asking
 * the person (the locked vault) says so and offers to open it, and never prompts by itself.
 */
export function mountHome(refreshIcons: () => void): { render: (statuses: Statuses | undefined, translate: Translate) => void } {
  const view = document.querySelector<HTMLElement>('[data-module-view="tools"]')!;
  const el = (id: string) => document.getElementById(id)!;
  const live = document.getElementById("live-nav") as HTMLButtonElement;
  let translate: Translate | undefined;
  let state: MeetingsState | undefined;
  let meetings: MeetingItem[] | undefined;
  /** Why the meetings cannot be read: locked by Touch ID, none yet, or not on this device. */
  let meetingsGap: "locked" | "none" | "unsupported" | undefined;
  let devices: DevicesOverview | undefined;
  let statuses: Statuses | undefined;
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
      else if (view.hidden) meetings = undefined;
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
    // Meetings today and what they recorded.
    const today = meetings?.filter(item => isToday(item.startedAt)) ?? [];
    const open = meetings?.flatMap(item => item.tasks.filter(task => !task.done)) ?? [];
    const unlock = el("home-unlock");
    unlock.hidden = meetingsGap !== "locked";
    if (meetingsGap === "locked") {
      stat("meetings", "—", t("homeLocked"));
      stat("tasks", "—", t("homeLocked"));
    } else if (meetingsGap === "unsupported") {
      stat("meetings", "—", t("homeMeetingsUnsupported"));
      stat("tasks", "—", t("homeMeetingsUnsupported"));
    } else if (!meetings) {
      // Not read yet, or Inicio is hidden and its titles left the page.
      stat("meetings", "—", "");
      stat("tasks", "—", "");
    } else {
      const seconds = today.reduce((sum, item) => sum + item.seconds, 0);
      stat("meetings", String(today.length), today.length ? t("homeRecorded").replace("{time}", formatMeetingLength(seconds)) : t("homeNoneToday"));
      const withTasks = new Set(meetings?.filter(item => item.tasks.some(task => !task.done)).map(item => item.id)).size;
      stat("tasks", String(open.length), open.length ? (withTasks === 1 ? t("homeTasksFromOne") : t("homeTasksFrom").replace("{count}", String(withTasks))) : t("homeNoTasks"));
    }

    // Awake: the longer of Activity and Caffeinate while either runs.
    const awake = statuses && (["activity", "caffeinate"] as const).map(id => statuses![id]).filter(status => status.mode !== "off");
    const bar = el("home-awake-bar");
    if (awake?.length) {
      const left = Math.max(...awake.map(status => status.secondsLeft ?? 0));
      const elapsed = Math.max(...awake.map(status => status.elapsedSeconds ?? 0));
      stat("awake", formatSession(left || elapsed), t(left ? "homeAwakeLeft" : "homeAwakeOn"));
      bar.style.width = left ? `${Math.round((left / Math.max(left + elapsed, 1)) * 100)}%` : "100%";
    } else {
      stat("awake", t("off"), t("homeAwakeOff"));
      bar.style.width = "0%";
    }

    // Devices: the paired ones that are online.
    const list = devices?.devices ?? [];
    const online = list.filter(device => device.online === true);
    stat("devices", list.length ? `${online.length}` : "0",
      list.length ? t("homeDevicesOnline").replace("{count}", String(list.length)) : t("homeNoDevices"));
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

  function paintMeetings(): void {
    const box = el("home-meetings");
    const recent = [...(meetings ?? [])].sort((a, b) => b.startedAt - a.startedAt).slice(0, RECENT);
    if (!meetings && !meetingsGap) {
      fill(box, "reading", () => []);
      return;
    }
    if (!recent.length) {
      const text = meetingsGap === "locked" ? "homeLocked" : meetingsGap === "unsupported" ? "homeMeetingsUnsupported" : "homeNoMeetings";
      fill(box, `empty:${t(text)}`, () => [h("p", { class: "home-empty" }, t(text))]);
      return;
    }
    const signature = JSON.stringify([locale(), t("homeUpToDate"), recent.map(item => [item.id, item.title, item.startedAt, item.seconds, item.tasks.filter(task => !task.done).length])]);
    // Every title and name came from a meeting, so it goes in as text only.
    fill(box, signature, () => recent.map(item => {
      const open = item.tasks.filter(task => !task.done).length;
      const chip = open
        ? h("span", { class: "home-chip", "data-tone": "pending" }, open === 1 ? t("homeTaskChip") : t("homeTasksChip").replace("{count}", String(open)))
        : h("span", { class: "home-chip", "data-tone": "done" }, t("homeUpToDate"));
      return h("button", { type: "button", class: "home-row", "data-view": "meetings" },
        h("span", { class: "home-row-title" }, item.title),
        h("span", { class: "home-row-meta" }, formatMeetingDate(item.startedAt, locale())),
        h("span", { class: "home-row-meta home-row-num" }, formatMeetingLength(item.seconds)),
        chip,
        icon("chevron-right"));
    }));
  }

  function paintDevices(list: DevicesOverview["devices"]): void {
    const box = el("home-devices");
    if (!list.length) {
      fill(box, `empty:${t("homeNoDevices")}`, () => [h("p", { class: "home-empty" }, t("homeNoDevices"))]);
      return;
    }
    const first = list.slice(0, DEVICES_SHOWN);
    const signature = JSON.stringify([t("homeOnline"), first.map(device => [device.name, device.kind, device.online])]);
    // Names come from other devices, so they go in as text only.
    fill(box, signature, () => first.map(device => {
      const state = device.online === true ? "online" : device.online === false ? "offline" : "unknown";
      return h("button", { type: "button", class: "home-row home-device", "data-view": "devices" },
        h("span", { class: "home-badge", "data-tone": "devices" }, icon(device.kind === "laptop" ? "laptop" : "monitor")),
        h("span", { class: "home-row-title" }, device.name),
        h("span", { class: "home-chip", "data-tone": state === "online" ? "done" : "quiet" },
          t(state === "online" ? "homeOnline" : state === "offline" ? "homeOffline" : "homeChecking")));
    }));
  }

  // The rows open a view through the shared `data-view` buttons, which are wired at mount, so a click on a row made
  // later goes to the sidebar entry of that view.
  view.addEventListener("click", event => {
    const row = (event.target as Element).closest<HTMLElement>(".home-row[data-view]");
    if (!row) return;
    document.querySelector<HTMLButtonElement>(`.sidebar [data-view="${row.dataset.view}"], .sidebar [data-section-tools~="${row.dataset.view}"]`)?.click();
  });
  // Recording starts where it always does, in Meetings, so its checks and its permission prompts stay in one place.
  el("home-record").addEventListener("click", () => {
    document.querySelector<HTMLButtonElement>('.sidebar [data-view="meetings"]')?.click();
    document.querySelector<HTMLButtonElement>("[data-meetings-record]")?.click();
  });
  el("home-unlock").addEventListener("click", async () => {
    try {
      await desktop.unlockMeetings();
    } finally {
      await poll();
    }
  });
  live.addEventListener("click", () => document.querySelector<HTMLButtonElement>('.sidebar [data-view="meetings"]')?.click());

  void poll();
  window.setInterval(() => void poll(), MEETINGS_EVERY);
  new MutationObserver(() => { if (!view.hidden) void poll(); }).observe(view, { attributes: true, attributeFilter: ["hidden"] });

  return {
    render(next, nextTranslate) {
      statuses = next;
      translate = nextTranslate;
      paint();
    },
  };
}
