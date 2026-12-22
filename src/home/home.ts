import { desktop, type Controller, type DevicesOverview, type MeetingItem, type MeetingsSettings, type MeetingTask, type MeetingsState, type RemoteDevice } from "../bridge/desktop";
import { h, icon, setAttribute, setText } from "../ui/dom";
import { actionButton, emptyState, tip } from "../ui/ui";
import { messages, type Message } from "../i18n/messages";
import { formatMeetingLength, formatMoment, formatRecent, formatSession, isToday } from "../ui/time";
import { clearMeetingFavorites, meetingGeneration, meetingTaskCount, onMeetingFavoritesChanged, syncMeetingFavorites } from "../bridge/meeting-favorites";
import { saveMeetingTask } from "../bridge/meeting-task";
import { meetingTitle } from "../bridge/meeting-title";
import { fadeThrough, setHidden } from "../ui/motion";
import { refreshGreeting } from "./greeting";
import { mountHomeTools } from "./home-tools";
import { mountHomeStart, type StartItem, type StartStep } from "./home-start";
import { summariesChosen } from "../bridge/meeting-summaries";

/** Home and the sidebar share device status. Tool statuses come from main every second. */
const MEETINGS_EVERY = 3000;
const DEVICES_EVERY = 10000;
/** The meetings a pane lists, newest first; the library holds the rest, with its search and folders. */
const MEETINGS_SHOWN = 3;
const TASKS_SHOWN = 4;
const DEVICES_SHOWN = 3;
/** Home saw a recorded meeting once on this device, so the first step stays checked while the library is locked. */
const RECORDED = "lazy-worker-recorded";

type Translate = (message: Message) => string;

export type HomeHost = {
  refreshIcons(): void;
  /** Opens a meeting in the library. */
  openMeeting(id: string): void;
  /** Opens a device of Devices: one this device controls, or this device itself (where the devices that control it are). */
  showDevice(id: string | "this"): void;
  /**
   * What the first steps read from the rest of the app, or nothing in a window of another device. `accessibility` is
   * whether Appear active has its permission, left out where it does not apply.
   */
  start(): { tour: boolean; quick: boolean; accessibility?: boolean; meetings: MeetingsSettings } | undefined;
  /** Leads to the place of a first step. */
  followStart(step: StartStep): void;
};

/**
 * A dashboard of tools, open tasks, recent meetings and devices.
 * Reading shortcuts must never open a locked vault or prompt the person: only Unlock does, when the person presses it.
 */
export function mountHome(host: HomeHost): { render: (translate: Translate) => void; refreshTools: () => void; updateDevices: (overview: DevicesOverview) => void } {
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
  /** Why the last Unlock pressed on Home failed, shown on the line until the next press. */
  let unlockError: Message | undefined;
  let devices: DevicesOverview | undefined;
  let lastDevices = 0;

  const t = (message: Message) => translate?.(message) ?? message;
  const locale = () => document.documentElement.lang || "en";
  const tools = mountHomeTools({ translate: () => translate, refreshIcons: host.refreshIcons, revealOptions: () => { if (!page.hasAttribute("data-manage")) toggleOptions(true); } });
  const page = view.querySelector<HTMLElement>(".home")!;
  const start = mountHomeStart({ place: page.querySelector<HTMLElement>(".home-panes")!, follow: host.followStart, refreshIcons: host.refreshIcons });
  /** The first steps, once both Meetings and the devices were read, so the pane never shows a step done a moment later. */
  function startItems(): StartItem[] | undefined {
    const app = host.start();
    if (!app || !state || !devices) return undefined;
    const items: StartItem[] = [{ id: "tour", done: app.tour }];
    if (state.supported) {
      // A vault also opens without a recording (a voice to read, a notes document), so only a meeting in the library
      // counts. The library is read only while unlocked, so the step remembers that it saw one.
      if (meetings?.some(item => item.seconds > 0)) localStorage.setItem(RECORDED, "recorded");
      items.push({ id: "summaries", done: summariesChosen(app.meetings) }, { id: "record", done: localStorage.getItem(RECORDED) === "recorded" });
    }
    items.push({ id: "quick", done: app.quick });
    if (app.accessibility !== undefined) items.push({ id: "accessibility", done: app.accessibility });
    items.push({ id: "pair", done: devices.devices.length > 0 || devices.thisDevice.controllers.length > 0 });
    return items;
  }
  const paintStart = () => { if (translate) start.update(startItems(), t); };
  const manage = el("home-manage");
  function toggleOptions(open: boolean): void {
    page.toggleAttribute("data-manage", open);
    manage.setAttribute("aria-expanded", String(open));
    if (!open) tools.reset();
    setHidden(el("home-options"), !open);
  }
  manage.addEventListener("click", () => toggleOptions(!page.hasAttribute("data-manage")));
  el("home-active").addEventListener("click", () => {
    toggleOptions(true);
    tools.showActive();
  });

  // A poll started before a task edit must never restore an older task list.
  let taskRevision = 0;
  async function readMeetings(): Promise<void> {
    const revision = taskRevision;
    const readAt = meetingGeneration();
    try {
      const next = await desktop.getMeetingsState();
      if (revision !== taskRevision || readAt !== meetingGeneration()) return;
      state = next;
      stateAt = Date.now();
      // The entry of a recording shows only while one runs, and Record only while none does.
      setHidden(live, state.recording === null);
      const recordButton = document.getElementById("home-record");
      if (recordButton) setHidden(recordButton, state.recording !== null || !state.supported);
      if (!state.supported) { meetingsGap = "unsupported"; meetings = undefined; }
      // Reading an empty vault would make it; the library makes it with the first meeting.
      else if (!state.vault.exists) { meetingsGap = "none"; meetings = []; }
      else if (state.vault.locked) { meetingsGap = "locked"; meetings = undefined; }
      if (state.vault.locked || !state.vault.exists || !state.supported) clearMeetingFavorites();
      else if (view.hidden) { meetingsGap = undefined; meetings = undefined; }
      else {
        const items = (await desktop.listMeetings()).meetings;
        if (revision !== taskRevision || readAt !== meetingGeneration()) return;
        syncMeetingFavorites(items, readAt);
        meetings = view.hidden ? undefined : [...items].sort((a, b) => b.startedAt - a.startedAt);
        meetingsGap = undefined;
      }
    } catch (error) {
      if (revision !== taskRevision || readAt !== meetingGeneration()) return;
      meetings = undefined;
      meetingsGap = error === "meetingsLocked" || error === "vaultKeyMissing" ? "locked" : "unsupported";
      clearMeetingFavorites();
    }
  }

  function updateDevices(overview: DevicesOverview): void {
    devices = overview;
    lastDevices = Date.now();
    paint();
  }

  async function poll(): Promise<void> {
    await readMeetings();
    // The sidebar stays visible outside Home. Reuse the latest Devices refresh when available.
    if (!desktop.remote && !document.hidden && Date.now() - lastDevices > DEVICES_EVERY) {
      const previous = devices;
      lastDevices = Date.now();
      const next = await desktop.getDevices().catch(() => undefined);
      if (next && devices === previous) devices = next;
    }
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
    paintStart();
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
    const online = new Set(controllers().filter(peer => peer.connected).map(peer => peer.id));
    for (const device of controlled()) {
      if (device.online && !device.refusal && !devices?.leaving.some(entry => entry.id === device.id)) online.add(device.id);
    }
    const badge = el("devices-online");
    const button = badge.parentElement!;
    const summary = online.size ? t("devices") + " · " + t("navDevicesOnline").replace("{count}", String(online.size)) : t("devices");
    setText(badge, online.size > 9 ? "9+" : online.size ? String(online.size) : "");
    setAttribute(button, "aria-label", summary);
    setAttribute(badge, "title", summary);
    const known = new Set([...controlled().map(device => device.id), ...controllers().map(peer => peer.id)]);
    stat("devices", String(online.size), known.size ? t("homeDevicesOf").replace("{count}", String(known.size)) : t("homeNoDevicesShort"));
    paintMeetings();
    paintTasks();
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
  function empty(text: Message, action?: { words: Message; icon: string; id: string }): HTMLElement {
    const line = h("div", { class: "home-empty" }, h("span", {}, t(text)));
    if (action) {
      line.append(actionButton({ icon: action.icon, label: h("span", {}, t(action.words)), class: "home-link", attributes: { id: action.id } }));
    }
    return line;
  }

  const taskList = el("home-task-list");
  const taskEmpty = el("home-task-empty");
  let taskError = false;
  let writes = Promise.resolve();

  type Task = { id: string; title: string; index: number; task: MeetingTask };

  function taskRow({ id, title, index, task }: Task): HTMLElement {
    const epoch = meetingGeneration();
    const current = () => epoch === meetingGeneration();
    const check = h("input", { type: "checkbox", "aria-label": task.text, disabled: !!desktop.remote });
    const source = h("button", { class: "home-meeting-text", type: "button", "data-meeting": id },
      h("span", { class: "home-row-title", title: task.text }, task.text),
      h("span", { class: "home-row-meta", title }, title), icon("chevron-right"));
    check.addEventListener("change", () => {
      if (desktop.remote || !current()) return;
      // Keep keyboard focus on the row until it fades away.
      if (document.activeElement === check) source.focus({ preventScroll: true });
      check.disabled = true;
      // Serialize rapid clicks, including two tasks from the same meeting.
      writes = writes.then(async () => {
        if (!current()) return;
        try {
          const result = await saveMeetingTask(id, index, task, { done: true }, current);
          if (!current()) return;
          taskRevision++;
          taskError = result === "conflict";
          await readMeetings();
          paint();
        } catch (error) {
          if (!current()) return;
          check.checked = false;
          check.disabled = false;
          taskError = true;
          if (error === "meetingsLocked" || error === "vaultKeyMissing") clearMeetingFavorites();
          else paintTasks();
        }
      });
    });
    return h("div", { class: "home-row home-task" }, check, source);
  }

  /** Use the same order as Meetings → Tasks. Stop as soon as the dashboard is full. */
  function paintTasks(): void {
    const pending: Task[] = [];
    for (const item of meetings ?? []) {
      for (const [index, task] of item.tasks.entries()) {
        if (!task.done) pending.push({ id: item.id, title: meetingTitle(item, t), index, task });
        if (pending.length === TASKS_SHOWN) break;
      }
      if (pending.length === TASKS_SHOWN) break;
    }
    const reason = meetingsGap === "locked" ? t("homeLocked") : meetingsGap === "unsupported" ? t("homeMeetingsUnsupported")
      : taskError ? t("homeTaskFailed") : meetings && !pending.length ? t("homeNoTasks") : "";
    setText(taskEmpty, reason);
    setHidden(taskEmpty, !reason);
    if (!meetings) {
      shown.delete(taskList);
      taskList.replaceChildren();
      return;
    }
    const signature = JSON.stringify(pending);
    if (shown.get(taskList) === signature) return;
    shown.set(taskList, signature);
    fadeThrough(taskList, () => {
      // A lock or navigation during the fade discards sensitive content immediately.
      if (shown.get(taskList) !== signature) return;
      const focus = [...taskList.children].findIndex(row => row.contains(document.activeElement));
      taskList.replaceChildren(...pending.map(taskRow));
      host.refreshIcons();
      if (focus >= 0) {
        const checks = taskList.querySelectorAll("input");
        (checks[Math.min(focus, checks.length - 1)] ?? el("home-pending-pane").querySelector("button"))?.focus({ preventScroll: true });
      }
    });
  }

  function paintMeetings(): void {
    const box = el("home-meetings");
    if (meetingsGap === "locked") {
      const line = unlockError ?? "homeUnlockMeetings";
      fill(box, `locked:${t(line)}`, () => [empty(line, { words: "homeUnlock", icon: "fingerprint", id: "home-unlock" })]);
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
    const recording = state?.recording ?? null;
    // The meeting that is recorded has its own row at the top, so it is not listed again under its day.
    const recent = meetings.filter(item => item.id !== recording?.id).slice(0, MEETINGS_SHOWN);
    if (!recent.length && !recording) {
      fill(box, `none:${t("homeNoMeetings")}`, () => [empty("homeNoMeetings")]);
      return;
    }
    const words = { today: `${t("homeGroupToday")}, {time}`, yesterday: `${t("homeGroupYesterday")}, {time}` };
    const liveTitle = recording ? recording.title || meetingTitle({ title: "", titleAuto: true, app: recording.app ?? null }, t) : "";
    const signature = JSON.stringify([locale(), t("homeGroupToday"), recording?.id ?? null, liveTitle, meetings.length, recent.map(item => [item.id, meetingTitle(item, t), item.startedAt, item.seconds, item.tasks.filter(task => !task.done).length])]);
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
      for (const item of recent) {
        const title = meetingTitle(item, t);
        rows.push(h("button", { type: "button", class: "home-row home-meeting", "data-meeting": item.id },
          icon(item.seconds ? "file-audio" : "file-text"),
          tip({ class: "home-row-name", text: title }, h("span", { class: "home-row-title" }, title)),
          h("span", { class: "home-row-meta" }, formatRecent(item.startedAt, locale(), words)), icon("chevron-right")));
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
    // A device paired in both directions takes one place, as in the online count.
    const sorted = [...mine, ...theirs].sort((a, b) => Number(b.state === "online") - Number(a.state === "online")
      || a.name.localeCompare(b.name, locale(), { sensitivity: "base" }));
    const seen = new Set<string>();
    return sorted.filter(row => {
      if (seen.has(row.id)) return false;
      seen.add(row.id);
      return true;
    }).slice(0, DEVICES_SHOWN);
  }

  function paintDevices(): void {
    const box = el("home-devices");
    if (!devices) {
      fill(box, "reading", () => []);
      return;
    }
    const rows = deviceRows();
    const signature = JSON.stringify([t("homeOnline"), rows]);
    fill(box, signature, () => {
      if (!rows.length) {
        return [emptyState({
          icon: "monitor-smartphone", title: h("h2", {}, t("homeNoDevicesBoth")), text: t("homeNoDevicesBothHint"), class: "home-devices-empty",
          more: [h("div", { class: "home-empty-actions" },
            desktop.system.can.remoteLogin && actionButton({ icon: "lock-keyhole-open", label: h("span", {}, t("pairButton")), tone: "secondary", attributes: { "data-pair": "allow-control" } }),
            actionButton({ icon: "link", label: h("span", {}, t("addDevice")), tone: "secondary", attributes: { "data-pair": "add-device" } }))],
        })];
      }
      return rows.map(item => h("button", { type: "button", class: "home-row home-device",
        "aria-label": [item.name, item.words, t(item.direction === "control" ? "homeSideControl" : "homeSideControlled")].join(", "),
        "data-device": item.direction === "control" ? item.id : "this" },
        h("span", { class: "home-badge", "data-tone": "devices" }, icon(item.kind === "laptop" ? "laptop" : "monitor"),
          h("span", { class: "home-direction", "aria-hidden": "true" }, icon(item.direction === "control" ? "arrow-up-right" : "arrow-down-left"))),
        // Names come from other devices, so they go in as text only; one line with an ellipsis, and the full name as its tip.
        h("span", { class: "home-meeting-text" },
          tip({ class: "home-row-name", text: item.name }, h("span", { class: "home-row-title" }, item.name)),
          h("span", { class: "home-presence", "data-state": item.state }, item.words)),
        icon("chevron-right")));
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
  view.addEventListener("click", event => {
    const target = event.target as Element;
    if (target.closest("#home-record")) return record();
    const unlock = target.closest<HTMLButtonElement>("#home-unlock");
    if (unlock) return void unlockHere(unlock);
    // The two ways into pairing open their windows in Devices, as its header does.
    const pair = target.closest<HTMLElement>("[data-pair]");
    if (pair) {
      go("devices");
      document.getElementById(pair.dataset.pair!)?.click();
      return;
    }
    const meeting = target.closest<HTMLElement>("[data-meeting]");
    if (meeting) {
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
  /**
   * Opens the vault from Home, the same call as the Unlock of the library, so the meetings show here without a second
   * press there. Recovery with the phrase lives in the library, so a missing key leads there; another failure says why
   * on the line.
   */
  async function unlockHere(button: HTMLButtonElement): Promise<void> {
    if (button.getAttribute("aria-busy") === "true") return;
    button.setAttribute("aria-busy", "true");
    unlockError = undefined;
    try {
      await desktop.unlockMeetings();
      await poll();
    } catch (error) {
      if (typeof error === "string" && error !== "vaultKeyMissing" && error in messages.en) {
        unlockError = error as Message;
        paint();
      } else go("meetings");
    } finally {
      button.removeAttribute("aria-busy");
    }
  }
  live.addEventListener("click", () => {
    if (state?.recording) host.openMeeting(state.recording.id);
  });

  // When the toolbar gets narrow, keep the filter icons and their accessible labels.
  const filter = view.querySelector<HTMLElement>(".home-tools-pane .home-filter")!;
  const toolsPane = view.querySelector<HTMLElement>(".home-tools-pane")!;
  new ResizeObserver(() => {
    const width = toolsPane.clientWidth;
    if (width) filter.toggleAttribute("data-compact", width < 735);
  }).observe(toolsPane);

  // A vault lock can arrive through search or the library while the device list is still loading.
  onMeetingFavoritesChanged(() => {
    if (meetingTaskCount() !== undefined) return;
    meetings = undefined;
    taskError = false;
    meetingsGap ??= "locked";
    paint();
  });
  void poll();
  window.setInterval(() => void poll(), MEETINGS_EVERY);
  new MutationObserver(() => {
    if (!view.hidden) void poll();
    // Leaving Inicio drops its search and filters, as every view drops unsaved input.
    else {
      toggleOptions(false);
      meetings = undefined;
      taskError = false;
      paintMeetings();
      paintTasks();
    }
  }).observe(view, { attributes: true, attributeFilter: ["hidden"] });

  return {
    render(nextTranslate) {
      translate = nextTranslate;
      refreshGreeting(t);
      tools.retranslate();
      paint();
    },
    updateDevices,
    refreshTools: () => {
      tools.refresh();
      paintStart();
    },
  };
}
