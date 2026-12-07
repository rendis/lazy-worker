import { desktop, type Controller, type DevicesOverview, type MeetingItem, type MeetingsState, type RemoteDevice } from "../bridge/desktop";
import { h, icon, setText } from "../ui/dom";
import { actionButton, countBadge, emptyState, iconButton, segments, tip } from "../ui/ui";
import type { Message } from "../i18n/messages";
import { formatMeetingLength, formatMoment, formatRecent, formatSession, isToday } from "../ui/time";
import { meetingTitle } from "../bridge/meeting-title";
import { setHidden } from "../ui/motion";
import { mountHomeTools } from "./home-tools";

/** How often Inicio reads the meetings and the devices while it shows. Tool statuses come from main every second. */
const MEETINGS_EVERY = 3000;
const DEVICES_EVERY = 10000;
/** The meetings a pane lists, newest first; the library holds the rest, with its search and folders. */
const MEETINGS_SHOWN = 20;

type Translate = (message: Message) => string;
type Side = "all" | "control" | "controlled";

export type HomeHost = {
  refreshIcons(): void;
  /** Opens a meeting in the library. */
  openMeeting(id: string): void;
  /** Opens a device of Devices: one this device controls, or this device itself (where the devices that control it are). */
  showDevice(id: string | "this"): void;
};

/**
 * Inicio: a strip of three numbers of today, then three panes that each scroll inside themselves, so the view never
 * becomes a long page: the tools (search, a filter, Quick start first), the devices in both directions, and the recent
 * meetings by day. Every number is real: a part whose data cannot be read without asking the person (a locked vault)
 * says so and offers to open it, and never prompts by itself.
 */
export function mountHome(host: HomeHost): { render: (translate: Translate) => void; refreshTools: () => void } {
  const view = document.querySelector<HTMLElement>('[data-module-view="tools"]')!;
  const el = (id: string) => document.getElementById(id)!;
  const live = document.getElementById("live-nav") as HTMLButtonElement;
  let translate: Translate | undefined;
  let state: MeetingsState | undefined;
  /** When the state was read, so the time of the recording moves on between reads. */
  let stateAt = Date.now();
  let meetings: MeetingItem[] | undefined;
  /** Why the meetings cannot be read: locked by Touch ID, none yet, or not on this device. */
  let meetingsGap: "locked" | "none" | "unsupported" | undefined;
  let devices: DevicesOverview | undefined;
  let lastDevices = 0;
  let side: Side = "all";

  const t = (message: Message) => translate?.(message) ?? message;
  const locale = () => document.documentElement.lang || "en";
  const tools = mountHomeTools({ translate: () => translate, refreshIcons: host.refreshIcons });

  // The direction of the devices: all, the ones this device controls, the ones that control it, each with its count.
  const sideCounts = { all: countBadge(), control: countBadge(), controlled: countBadge() };
  const sideChoice = (value: Side, glyph: string, key: Message) => ({
    value, icon: glyph, tip: true, attributes: { "data-tip": t(key), "aria-label": t(key) }, label: [h("span", { "data-text": key }, t(key)), sideCounts[value]],
  });
  const sides = segments({
    name: "home-side", icons: true, fit: true, class: "home-filter",
    choices: [sideChoice("all", "layers", "homeSideAll"), sideChoice("control", "arrow-up-right", "homeSideControl"), sideChoice("controlled", "arrow-down-left", "homeSideControlled")],
  });
  // Its words are whole phrases, so the choice shows its icons and counts, with the phrase as its tip; the labels of the
  // groups in the list below say them in full.
  sides.toggleAttribute("data-compact", true);
  el("home-devices-side").replaceWith(sides);
  const setSide = (next: Side) => {
    side = next;
    for (const button of sides.querySelectorAll<HTMLButtonElement>("[data-home-side]")) button.setAttribute("aria-pressed", String(button.dataset.homeSide === next));
    paintDevices();
  };
  sides.addEventListener("click", event => {
    const button = (event.target as Element).closest<HTMLButtonElement>("[data-home-side]");
    if (button) setSide(button.dataset.homeSide as Side);
  });
  // Its two ways in, as the header of Devices names them.
  const connect = iconButton({ icon: "link", label: t("addDevice"), attributes: { "data-pair": "add-device" } });
  const allow = iconButton({ icon: "lock-keyhole-open", label: t("pairButton"), attributes: { "data-pair": "allow-control" } });
  el("home-devices-actions").replaceChildren(allow.root, connect.root);

  async function readMeetings(): Promise<void> {
    try {
      state = await desktop.getMeetingsState();
      stateAt = Date.now();
      // The entry of a recording shows only while one runs, and Record only while none does.
      setHidden(live, state.recording === null);
      const recordButton = document.getElementById("home-record");
      if (recordButton) setHidden(recordButton, state.recording !== null);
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

  const controlled = () => devices?.devices ?? [];
  const controllers = () => devices?.thisDevice.controllers ?? [];

  function paint(): void {
    if (!translate) return;
    const today = meetings?.filter(item => isToday(item.startedAt)) ?? [];
    const open = meetings?.flatMap(item => item.tasks.filter(task => !task.done)) ?? [];
    if (meetingsGap === "locked" || meetingsGap === "unsupported") {
      const why = t(meetingsGap === "locked" ? "homeLocked" : "homeMeetingsUnsupported");
      stat("meetings", "—", why);
      stat("tasks", "—", why);
    } else if (!meetings) {
      stat("meetings", "—", "");
      stat("tasks", "—", "");
    } else {
      const seconds = today.reduce((sum, item) => sum + item.seconds, 0);
      stat("meetings", String(today.length), today.length ? t("homeRecorded").replace("{time}", formatMeetingLength(seconds)) : t("homeNoneToday"));
      const withTasks = meetings.filter(item => item.tasks.some(task => !task.done)).length;
      stat("tasks", String(open.length), !open.length ? t("homeNoTasks")
        : withTasks === 1 ? t("homeTasksFromOne") : t("homeTasksFrom").replace("{count}", String(withTasks)));
    }
    // A device in both directions counts once.
    const online = new Set([...controlled().filter(device => device.online === true).map(device => device.id), ...controllers().filter(peer => peer.connected).map(peer => peer.id)]);
    const known = new Set([...controlled().map(device => device.id), ...controllers().map(peer => peer.id)]);
    stat("devices", String(online.size), known.size ? t("homeDevicesOf").replace("{count}", String(known.size)) : t("homeNoDevicesShort"));
    paintMeetings();
    paintDevices();
  }

  /** Each list is made again only when what it shows changes, so a row under the pointer never flickers. */
  const shown = new Map<HTMLElement, string>();
  function fill(box: HTMLElement, signature: string, rows: () => HTMLElement[]): void {
    if (shown.get(box) === signature) return;
    shown.set(box, signature);
    box.replaceChildren(...rows());
    host.refreshIcons();
  }

  /** A line that says why a list is empty, with the one action that changes it. */
  function empty(text: Message, action?: { words: Message; icon: string; id?: string; pair?: string }): HTMLElement {
    const line = h("div", { class: "home-empty" }, h("span", {}, t(text)));
    if (action) {
      line.append(actionButton({ icon: action.icon, label: h("span", {}, t(action.words)), class: "home-link", attributes: { id: action.id, "data-pair": action.pair } }));
    }
    return line;
  }

  /** The label of a group inside a pane's list: its name and its count. */
  const groupLabel = (text: string, count: number) => h("p", { class: "home-group-label" }, h("span", {}, text), countBadge(String(count), { class: "home-group-count" }));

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
    const sorted = [...meetings].sort((a, b) => b.startedAt - a.startedAt);
    const recording = state?.recording ?? null;
    // The meeting that is recorded has its own row at the top, so it is not listed again under its day.
    const recent = sorted.filter(item => item.id !== recording?.id).slice(0, MEETINGS_SHOWN);
    if (!recent.length && !recording) {
      fill(box, `none:${t("homeNoMeetings")}`, () => [empty("homeNoMeetings")]);
      return;
    }
    // By day: today, yesterday, this week, earlier. A day name says it, so a row needs no date column.
    const now = new Date();
    const dayStart = (date: Date) => new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
    const group = (item: MeetingItem): Message => {
      const days = Math.round((dayStart(now) - dayStart(new Date(item.startedAt * 1000))) / 86_400_000);
      return days <= 0 ? "homeGroupToday" : days === 1 ? "homeGroupYesterday" : days < 7 ? "homeThisWeek" : "homeEarlier";
    };
    // The day is the group, so a row shows its hour for today and yesterday, and its date before.
    const words = { today: "{time}", yesterday: "{time}" };
    const liveTitle = recording ? recording.title || meetingTitle({ title: "", titleAuto: true, app: recording.app ?? null }, t) : "";
    const signature = JSON.stringify([locale(), t("homeGroupToday"), recording?.id ?? null, liveTitle, sorted.length, recent.map(item => [item.id, meetingTitle(item, t), item.startedAt, item.seconds, item.tasks.filter(task => !task.done).length])]);
    fill(box, signature, () => {
      const rows: HTMLElement[] = [];
      if (recording) {
        // The recording, as a row of its own: its name, how long it runs, and the way back to it.
        rows.push(h("button", { type: "button", class: "home-row home-meeting home-meeting-live", "data-home-live": "" },
          h("span", { class: "live-nav-dot", "aria-hidden": "true" }),
          h("span", { class: "home-meeting-text" },
            h("span", { class: "home-row-title" }, liveTitle),
            h("span", { class: "home-row-meta home-live-meta" })),
          icon("chevron-right")));
      }
      let last: Message | undefined;
      for (const item of recent) {
        const named = group(item);
        if (named !== last) {
          rows.push(groupLabel(t(named), recent.filter(other => group(other) === named).length));
          last = named;
        }
        const open = item.tasks.filter(task => !task.done).length;
        // Every title came from a meeting, so it goes in as text only.
        rows.push(h("button", { type: "button", class: "home-row home-meeting", "data-meeting": item.id },
          h("span", { class: "home-meeting-text" },
            h("span", { class: "home-row-title" }, meetingTitle(item, t)),
            h("span", { class: "home-row-meta" }, `${formatRecent(item.startedAt, locale(), words)} · ${formatMeetingLength(item.seconds)}`)),
          open ? h("span", { class: "home-row-meta home-row-tasks" }, open === 1 ? t("homeTaskChip") : t("homeTasksChip").replace("{count}", String(open))) : h("span"),
          icon("chevron-right")));
      }
      if (sorted.length > recent.length) {
        rows.push(h("button", { type: "button", class: "home-row home-more-row", "data-go": "meetings" },
          h("span", { class: "home-row-meta" }, t("homeSeeAllMeetings").replace("{count}", String(sorted.length))), icon("chevron-right")));
      }
      return rows;
    });
    tickLive();
  }

  /** The time of the recording's row moves every second, in place, so the row is not built again. */
  function tickLive(): void {
    const recording = state?.recording;
    const meta = el("home-meetings").querySelector<HTMLElement>(".home-live-meta");
    if (!meta || !recording) return;
    const seconds = recording.seconds + (recording.paused ? 0 : Math.max(0, Date.now() - stateAt) / 1000);
    setText(meta, `${t(recording.paused ? "homeRecordingPaused" : "homeRecordingNow")} · ${formatSession(seconds)}`);
  }
  window.setInterval(() => {
    if (!view.hidden) tickLive();
  }, 1000);

  type Row = { id: string; name: string; kind: string; direction: "control" | "controlled"; state: "online" | "offline" | "unknown" | "refused"; words: string };
  function deviceRows(): Row[] {
    const mine: Row[] = controlled().map((device: RemoteDevice) => {
      const refused = device.refusal === "denied" || device.refusal === "remoteOff";
      const state = refused ? "refused" : device.online === true ? "online" : device.online === false ? "offline" : "unknown";
      const words = device.refusal === "denied" ? t("homeRemoved") : device.refusal === "remoteOff" ? t("homeRemoteOff")
        : t(state === "online" ? "homeOnline" : state === "offline" ? "homeOffline" : "homeChecking");
      return { id: device.id, name: device.name, kind: device.kind, direction: "control", state, words };
    });
    const theirs: Row[] = controllers().map((peer: Controller) => ({
      id: peer.id, name: peer.name, kind: peer.kind, direction: "controlled",
      state: peer.connected ? "online" : "offline",
      words: peer.connected ? t("homeConnectedNow") : peer.lastAccess ? t("homeLastSeen").replace("{time}", formatMoment(peer.lastAccess, locale())) : t("homeNeverConnected"),
    }));
    // By name, never by state: a device that goes offline stays where it is.
    const byName = (a: Row, b: Row) => a.name.localeCompare(b.name, locale(), { sensitivity: "base" });
    return [...mine.sort(byName), ...theirs.sort(byName)];
  }

  function paintDevices(): void {
    const box = el("home-devices");
    if (!devices) {
      fill(box, "reading", () => []);
      return;
    }
    const rows = deviceRows();
    const mine = rows.filter(row => row.direction === "control");
    const theirs = rows.filter(row => row.direction === "controlled");
    setText(sideCounts.all, String(rows.length));
    setText(sideCounts.control, String(mine.length));
    setText(sideCounts.controlled, String(theirs.length));
    setHidden(sides, rows.length === 0);
    const signature = JSON.stringify([side, t("homeOnline"), rows]);
    fill(box, signature, () => {
      if (!rows.length) {
        return [emptyState({
          icon: "monitor-smartphone", title: h("h2", {}, t("homeNoDevicesBoth")), text: t("homeNoDevicesBothHint"), class: "home-devices-empty",
          more: [h("div", { class: "home-empty-actions" },
            actionButton({ icon: "lock-keyhole-open", label: h("span", {}, t("pairButton")), tone: "secondary", attributes: { "data-pair": "allow-control" } }),
            actionButton({ icon: "link", label: h("span", {}, t("addDevice")), tone: "secondary", attributes: { "data-pair": "add-device" } }))],
        })];
      }
      const row = (item: Row) => h("button", { type: "button", class: "home-row home-device", "data-device": item.direction === "control" ? item.id : "this" },
        h("span", { class: "home-badge", "data-tone": "devices" }, icon(item.kind === "laptop" ? "laptop" : "monitor"),
          h("span", { class: "home-direction", "aria-hidden": "true" }, icon(item.direction === "control" ? "arrow-up-right" : "arrow-down-left"))),
        // Names come from other devices, so they go in as text only; one line with an ellipsis, and the full name as its tip.
        h("span", { class: "home-meeting-text" },
          tip({ class: "home-row-name", text: item.name }, h("span", { class: "home-row-title" }, item.name)),
          h("span", { class: "home-presence", "data-state": item.state }, item.words)),
        icon("chevron-right"));
      const section = (items: Row[], label: Message, none: HTMLElement) =>
        [...(side === "all" ? [groupLabel(t(label), items.length)] : []), ...(items.length ? items.map(row) : [none])];
      const noMine = empty("homeNoDevices", { words: "addDevice", icon: "link", pair: "add-device" });
      const noTheirs = empty("homeNoControllers", { words: "pairButton", icon: "lock-keyhole-open", pair: "allow-control" });
      return [
        ...(side !== "controlled" ? section(mine, "homeGroupControl", noMine) : []),
        ...(side !== "control" ? section(theirs, "homeGroupControlled", noTheirs) : []),
      ];
    });
  }

  /** Opens a view through its sidebar entry, so the view and its section remember it as any other way in. */
  const go = (target: string) =>
    document.querySelector<HTMLButtonElement>(`.sidebar [data-view="${target}"], .sidebar [data-section-tools~="${target}"]`)?.click();
  /** Recording starts where it always does, in Meetings, so its checks and its permission prompts stay in one place. */
  const record = () => {
    go("meetings");
    document.querySelector<HTMLButtonElement>("[data-meetings-record]")?.click();
  };
  view.addEventListener("click", async event => {
    const target = event.target as Element;
    if (target.closest("#home-record")) return record();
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
    // The two ways into pairing open their windows in Devices, as its header does.
    const pair = target.closest<HTMLElement>("[data-pair]");
    if (pair) {
      go("devices");
      document.getElementById(pair.dataset.pair!)?.click();
      return;
    }
    const meeting = target.closest<HTMLElement>("[data-meeting]");
    if (meeting) {
      go("meetings");
      host.openMeeting(meeting.dataset.meeting!);
      return;
    }
    const device = target.closest<HTMLElement>("[data-device]");
    if (device) {
      go("devices");
      host.showDevice(device.dataset.device!);
      return;
    }
    // The row of the recording leads to it, as its sidebar entry does.
    if (target.closest("[data-home-live]")) return live.click();
    const link = target.closest<HTMLElement>("[data-go]");
    if (link) go(link.dataset.go!);
  });
  live.addEventListener("click", () => go("meetings"));

  // Two columns in a usual window, three in a wide one; a narrow pane keeps the icons and counts of its choices. Measured
  // here, because the WebKit of macOS 12 has no container queries.
  const panes = view.querySelector<HTMLElement>(".home-panes")!;
  new ResizeObserver(() => {
    const width = panes.clientWidth;
    if (width === 0) return;
    panes.dataset.columns = width >= 1200 ? "3" : "2";
    const filter = view.querySelector<HTMLElement>(".home-tools-pane .home-filter");
    filter?.toggleAttribute("data-compact", (filter.parentElement?.clientWidth ?? 0) < 420);
  }).observe(panes);

  void poll();
  window.setInterval(() => void poll(), MEETINGS_EVERY);
  new MutationObserver(() => {
    if (!view.hidden) void poll();
    // Leaving Inicio drops its search and filters, as every view drops unsaved input.
    else {
      tools.reset();
      setSide("all");
    }
  }).observe(view, { attributes: true, attributeFilter: ["hidden"] });
  setSide("all");

  return {
    render(nextTranslate) {
      translate = nextTranslate;
      connect.setLabel(t("addDevice"));
      allow.setLabel(t("pairButton"));
      for (const node of sides.querySelectorAll<HTMLElement>("[data-text]")) setText(node, t(node.dataset.text as Message));
      for (const button of sides.querySelectorAll<HTMLElement>("[data-home-side]")) {
        const words = button.querySelector<HTMLElement>("[data-text]")!.textContent ?? "";
        button.dataset.tip = words;
        button.setAttribute("aria-label", words);
      }
      tools.retranslate();
      shown.clear();
      paint();
    },
    refreshTools: () => tools.refresh(),
  };
}
