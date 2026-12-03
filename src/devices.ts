import "./devices.css";
import {
  desktop, levelAllows, type AccessLevel, type CapabilityId, type ActionSchedule, type Controller, type ControllerPermission, type DeclaredCapability,
  type DeviceKind, type DevicesOverview,
  type BridgeChoice, type DiscoveredDevice, type HubShare, type KeysWarning, type MailboxParty, type MailboxSummary, type ProxyNetwork, type RemoteApp, type RemoteDevice,
  type RemoteLogEntry, type RemoteTool, type SavedAction, type ScreenSharing, type ShellState, type Statuses,
} from "./desktop";
import { mountActionWindows, type Target } from "./device-actions";
import { mountFilesExplorer } from "./device-explorer";
import { mailboxBlocked } from "./mailbox";
import { mountFilesGrantWindow } from "./device-files";
import { mountShellWindow } from "./device-shell";
import { levelChoice, levels, mountCapabilityWindow } from "./device-capabilities";
import { formatBytes, type FilesGrant, type FileShare } from "./files";
import guideImage13 from "./assets/guide/remote-login-13.png";
import { messages, type Language, type Message } from "./messages";
import { tools } from "./modules";
import { anyIcon } from "./cards";
import { collapse, disclosure, fill, h, icon, labels, note, setAttribute, setCollapse, setText, type Child } from "./dom";
import { enterNode, fadeText, only, reducedMotion, setHidden } from "./motion";
import { tabset, type TabSpec } from "./tabs";
import { mountWindow } from "./windows";
import { connectVisual, resultPanel } from "./success";
import { isLinkError, isRefusal, refusal, type Session } from "./remote";
import { age, formatClock, formatCountdown, formatMoment, formatSession, type AgeUnit } from "./time";

// Every name and text below comes from data that other devices will send, so it is only ever set as text.
/** The least time a loader shows, in milliseconds, so a fast answer never flashes it. */
const MIN_LOADING = 2000;
/** How long the result of a pairing that worked stays before its window closes by itself, in milliseconds. */
const RESULT_CLOSE = 8000;
/** The least width the name of a controller keeps before the row gives up words. */
const MIN_NAME_WIDTH = 100;
const openKey = "lazy-worker-devices-open";
/** How often the app checks whether each paired device answers, while the view shows, in milliseconds. */
const reachPoll = 5000;
/** How often the log is read while its tab shows, in milliseconds. */
const logPoll = 3000;
/** The spinner of the Refresh button shows at least this long, so the check can be seen. */
const refreshShown = 500;
/** How long a change of tab takes: the panels crossfade while the height moves. */
/** How many applications a device can have pinned, and so how many rows its section shows. */
const pinLimit = 3;
/** The applications that the tab of a device lists before the rest go behind the count: the pinned ones, then the latest used. */
const appRows = 5;
/** How many applications each device remembers a time of use for. */
const recentLimit = 24;
/** How often the applications of an open device are read, in milliseconds. */
const appPoll = 5000;
/** How long an application gets to show as open after the device accepted the request. */
const openSettle = 1000;
const closeDelay = 300;
/** How often what is shared with an open device is read again, in milliseconds. It tells whether its connections are ready. */
const sharePoll = 3000;
/** How long after a change of what is shared it is read again, so the connections that opened show as ready. */
const shareSettle = 1600;
/** How often the tools of an open device are read, in milliseconds. */
const toolPoll = 2000;
/** How often the session of an open device is read again, in milliseconds. It tells what the device allows and whether its shell is on. */
const sessionPoll = 5000;
/** How long the confirmation of a copied command shows, in milliseconds. */
const copiedFor = 1400;
/** How often the actions of an open device are read, in milliseconds. */
const actionPoll = 5000;
const ageMessages: Record<Exclude<AgeUnit, "seconds">, Message> = {
  minutes: "minutesAgo", hours: "hoursAgo", days: "daysAgo",
};
/** The width a name in a controller row keeps before the level and the chips give up their words, in pixels. */
/**
 * What the person here allows apart from the level: the screen, and what is granted for a time. `hint` says in one
 * sentence what it allows, as the tip of the chip.
 */
const permissions: { id: Exclude<ControllerPermission, "mailbox">; icon: string; label: Message; hint?: Message }[] = [
  { id: "screen", icon: "monitor", label: "permScreen", hint: "permScreenHint" },
  { id: "files", icon: "folder", label: "permFiles", hint: "permFilesHint" },
  { id: "shell", icon: "terminal", label: "permShell", hint: "permShellHint" },
];
/** The outcomes that the log shows in words. Any other one shows as it is. */
const logOutcomes: Record<string, Message> = {
  ok: "remoteOutcomeOk", notPermitted: "remoteOutcomeNotPermitted", localOnly: "remoteOutcomeLocalOnly",
  notPaired: "remoteOutcomeNotPaired", badRequest: "remoteOutcomeBadRequest", failed: "remoteOutcomeFailed",
  stopped: "remoteOutcomeStopped", idle: "remoteOutcomeIdle", timedOut: "remoteOutcomeTimedOut", skipped: "remoteOutcomeSkipped",
};
/** The codes that a failed pairing can end with, in plain words. Any other code shows the generic text. */
const pairErrors: Record<string, Message> = {
  wrongCode: "pairWrongCode", pairingCodeInvalid: "pairCodeShort", pairingClosed: "pairClosedThere", pairingBusy: "pairBusy",
  pairingHostMismatch: "pairHostMismatch", pairingFailed: "pairFailed", pairingSaveFailed: "pairSaveFailed", pairingSelf: "pairSelf",
  sshUnreachable: "pairUnreachable", sshRefused: "pairRemoteOff", sshDenied: "pairDenied", sshTimeout: "pairTimeout", pairingTimeout: "pairTimeout",
  sshHostKeyChanged: "pairHostKeyChanged", sshHostKeyUnknown: "pairHostKeyUnknown", destinationInvalid: "addressInvalid",
};
/** After these the window does not let the user press Pair again until the user goes back or changes a field. */
const stopErrors = new Set(["pairingHostMismatch", "sshHostKeyChanged"]);
const kindIcons: Record<DeviceKind, string> = { laptop: "laptop", desktop: "monitor" };

type Host = {
  translate(key: Message): string;
  language(): Language;
  refreshIcons(): void;
  /** Shows the notice of a failed change. `error` is the code that the app sent, when it sent one. */
  fail(error: unknown): void;
  /** Shows a message that is not a failure. */
  notify(message: Message): void;
  /** Opens the mailbox with a device. `online` is nothing for a device that controls this one. */
  openMailbox(party: MailboxParty, name: string, online: boolean | null, trigger: HTMLElement): void;
};
type Row<T> = { root: HTMLElement; update(item: T): void; /** Takes away what the row put outside its own element, when the row goes. */ dispose?(): void };
type AppItem = RemoteApp & { id: string };
type AppsState = {
  /** What the device itself said about the Applications permission, once it has answered. */
  permitted?: boolean;
  apps?: RemoteApp[];
  /** The code that ended the last read. */
  error?: string;
  /** The applications that were asked to open and have not settled yet. */
  opening: Set<string>;
};
type ActionsState = {
  /** What the device itself said about the Actions permission, once it has answered. */
  permitted?: boolean;
  actions?: SavedAction[];
  /** The code that ended the last read. */
  error?: string;
};
type WarningItem = Omit<KeysWarning, "id"> & { id: string };
/** What the last read of a device found. The session is read less often than the tools, because it rarely changes. */
type LiveDevice = {
  tools?: RemoteTool[]; error?: string; permissions?: Session["permissions"]; shell?: ShellState;
  /** What the device shares with this one, and the code that ended the last read of it. */
  files?: FileShare; filesError?: string;
  /** What the last read of its Screen Sharing found, and the code that ended it when it failed. */
  screen?: ScreenSharing; screenError?: string;
};
type Item = {
  id: string; self: boolean; name: string; kind: DeviceKind;
  /** A device forgotten while out of reach, which this Mac still asks to take its key out. */
  leaving?: true;
  data: DevicesOverview["thisDevice"] | RemoteDevice | DevicesOverview["leaving"][number];
};

/** Replaces `{name}` markers. A function does the replacing, so a `$` in a name stays as it is. */
type Stored = { tabs: Record<string, string>; recent: Record<string, Record<string, number>> };

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/**
 * The last tab of each device and the applications used last are a per-viewer convenience: the view works without
 * storage. Every device starts closed, so older data that kept which one was open is not read.
 */
function readStored(): Stored {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(openKey) ?? "{}");
    if (!isRecord(stored)) return { tabs: {}, recent: {} };
    return {
      tabs: Object.fromEntries(Object.entries(isRecord(stored.tabs) ? stored.tabs : {})
        .filter(([, value]) => typeof value === "string")) as Record<string, string>,
      recent: Object.fromEntries(Object.entries(isRecord(stored.recent) ? stored.recent : {}).flatMap(([device, apps]) => isRecord(apps)
        ? [[device, Object.fromEntries(Object.entries(apps).filter(([, time]) => typeof time === "number"))]] : [])) as Record<string, Record<string, number>>,
    };
  } catch {
    return { tabs: {}, recent: {} };
  }
}

export function mountDevices(host: Host) {
  const t = host.translate;
  const deviceList = document.getElementById("device-list")!;
  const view = deviceList.closest<HTMLElement>("[data-module-view]")!;
  const addButton = document.getElementById("add-device") as HTMLButtonElement;
  const addTip = addButton.parentElement!;
  // The other way into pairing: let another Mac control this one. It shows the code while the window waits.
  const allowButton = document.getElementById("allow-control") as HTMLButtonElement;
  const allowTip = allowButton.parentElement!;
  const allowLabel = document.getElementById("allow-control-label")!;
  /** Opens the Access tab of this device and puts the focus on Turn on remote access. Set when its card is built. */
  let revealAccess: (() => void) | undefined;
  /** Set when Allow control led to the Access tab, so the pairing window opens once remote access is on. */
  let pairAfterAccess = false;
  /** Whether this device must turn remote access on before another Mac can pair with it. */
  const accessMissing = (): boolean => {
    const remote = overview?.thisDevice.remoteAccess;
    return !remote || remote.remoteLogin === "off" || remote.userAllowed === false || remote.passwordLogin !== "blocked";
  };

  const appsWindow = document.getElementById("device-apps-window")!;
  const appsList = document.getElementById("device-apps-list")!;
  const appsCount = document.getElementById("device-apps-count")!;
  const appsClose = document.getElementById("device-apps-close") as HTMLButtonElement;
  const appsSearch = document.getElementById("device-apps-search") as HTMLInputElement;

  const guideWindow = document.getElementById("remote-guide-window")!;
  const guideTitle = document.getElementById("remote-guide-title")!;
  const guideBody = document.getElementById("remote-guide-body")!;
  const guideClose = document.getElementById("remote-guide-close") as HTMLButtonElement;
  const guideOpen = document.getElementById("remote-guide-open") as HTMLButtonElement;

  let overview: DevicesOverview | undefined;
  /** What the mailbox knows of each conversation: new items, and whether a device allows it. */
  let mailboxes: MailboxSummary[] = [];
  const mailboxOf = (party: MailboxParty) => mailboxes.find(entry =>
    "device" in party ? "device" in entry.party && entry.party.device === party.device : "peer" in entry.party && entry.party.peer === party.peer);
  let enabling = false;
  /** What this device found about its own Screen Sharing. Nothing until the first answer. */
  let localScreen: ScreenSharing | undefined;
  let enablingScreen = false;
  /** Set when the person here just turned Screen Sharing on, so the row offers to let a controller open it. */
  let offerScreen = false;
  /** Which service the guide window explains. */
  let guideKind: "login" | "screen" = "login";
  let requested = 0;
  /** What waits for a second click: a device id, or `cut` for all access. Only one thing waits at a time. */
  let confirming: string | undefined;
  /** Set after Cut all access, until a device is paired again. Remote Login may still be on. */
  let afterCut = false;
  let logEntries: RemoteLogEntry[] = [];
  /** Changes when the entries or the language change, so a list that shows an older version draws again. */
  let logVersion = 0;
  let logTicker: number | undefined;
  const storedState = readStored();
  /** Which device is open. Every device starts closed, also this one, and all close when the person leaves the view. */
  let opened: Record<string, boolean> = { this: false };
  /** The last tab of each device, by key. */
  let tabChoices = storedState.tabs;
  /** When an application was last opened from here, by device and bundle identifier. */
  let recentApps = storedState.recent as Record<string, Record<string, number>>;
  /** How each device row opens and closes, by key. */
  const disclosures = new Map<string, (open: boolean, animate: boolean) => void>();
  let built = false;
  let sequence = 0;
  let shownLanguage: Language | undefined;
  /** What the last read of each device's tools found. `error` is the code that ended the last read, if one did. */
  const live = new Map<string, LiveDevice>();
  const polling = new Set<string>();
  let toolTicker: number | undefined;
  const readingSessions = new Set<string>();
  const readingScreens = new Set<string>();
  const readingFiles = new Set<string>();
  let sessionTicker: number | undefined;
  const appsStates = new Map<string, AppsState>();
  const readingApps = new Set<string>();
  let appTicker: number | undefined;
  let appsDevice: string | undefined;
  let appsSignature = "";
  let appsRows = new Map<string, WindowRow>();
  const appsNote = h("li", { class: "setting-note", hidden: true });
  /** The actions of this device, and of each device that this one controls once its section is open. */
  let localActions: SavedAction[] = [];
  let localActionsError: string | undefined;
  const actionStates = new Map<string, ActionsState>();
  const readingActions = new Set<string>();
  let actionTicker: number | undefined;
  /** The devices whose reachability is being checked now, so a slow check is never started twice. */
  const reaching = new Set<string>();
  /** The devices whose Refresh button was pressed and has not finished. */
  const refreshing = new Set<string>();
  let reachTicker: number | undefined;
  /** The provider servers of this Mac, which it can share with a device. The names are its own. */
  let providerServers: { id: string; name: string; icon: string }[] = [];
  /** The devices whose change of what is shared is on its way, with how many. */
  const savingShares = new Map<string, number>();
  let shareTicker: number | undefined;

  function isOpen(key: string, fallback = false): boolean {
    return opened[key] ?? fallback;
  }

  // Leaving the view closes every device, so it opens again with all of them closed. The view is hidden then, so
  // nothing animates.
  new MutationObserver(() => {
    if (!view.hidden) {
      ensureSelected();
      return;
    }
    for (const key of new Set([...Object.keys(opened), ...disclosures.keys(), "this"])) {
      if (!isOpen(key)) continue;
      remember(key, false);
      disclosures.get(key)?.(false, false);
    }
    // A closed device stops its reading.
    watchTools(true);
    watchApps(true);
    watchActions(true);
    watchSessions(true);
    watchLog(true);
  }).observe(view, { attributes: true, attributeFilter: ["hidden"] });

  function persist(): void {
    try {
      localStorage.setItem(openKey, JSON.stringify({ tabs: tabChoices, recent: recentApps }));
    } catch {
      // Without storage the rows still open and close, and each device starts at its first tab.
    }
  }

  function remember(key: string, open: boolean): void {
    // The key moves to the end, so the order of the keys is the order in which they were last changed.
    const { [key]: _previous, ...rest } = opened;
    opened = { ...rest, [key]: open };
    persist();
  }

  /** Opens or closes one device. Opening it closes the other open one, and both move over a short time. */
  function setOpen(key: string, open: boolean, animate = true): void {
    remember(key, open);
    if (open) {
      for (const other of new Set([...Object.keys(opened), ...disclosures.keys(), "this"])) {
        if (other === key || !isOpen(other, other === "this")) continue;
        remember(other, false);
        disclosures.get(other)?.(false, animate);
      }
    }
    disclosures.get(key)?.(open, animate);
  }

  /** Selects a device: its pane shows beside the list, and it reads itself now. The other devices stop reading. */
  function select(key: string, animate = true): void {
    const was = isOpen(key);
    if (!was) setOpen(key, true, animate);
    watchTools(true);
    watchApps(true);
    watchActions(true);
    watchSessions(true);
    watchLog(true);
    const id = key.startsWith("r:") ? key.slice(2) : undefined;
    if (id !== undefined && !was && !reaching.has(id)) void checkReach(id);
  }

  /** The devices whose pane can show: this one, and each paired device that lets this one in. */
  function selectable(): string[] {
    const leaving = new Set((overview?.leaving ?? []).map(({ id }) => id));
    return ["this", ...(overview?.devices ?? [])
      .filter(device => !leaving.has(device.id) && device.refusal == null)
      .map(device => `r:${device.id}`)];
  }

  /** One device is always selected while the view shows: the first paired one, or this one when there is none. */
  function ensureSelected(): void {
    if (!overview || view.hidden) return;
    const keys = selectable();
    if (keys.some(key => isOpen(key))) return;
    select(keys.find(key => key !== "this") ?? "this", false);
  }

  /** The tab that shows in a device now: the last one chosen, or the first when that one is not a tab of the device. */
  function tabOf(key: string, ids: readonly string[]): string {
    const chosen = tabChoices[key];
    return chosen !== undefined && ids.includes(chosen) ? chosen : ids[0];
  }

  /** True when the device is open and shows this tab. A device that has no stored choice shows its first tab. */
  function showsTab(key: string, id: string, first: string): boolean {
    return isOpen(key, key === "this") && (tabChoices[key] ?? first) === id;
  }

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
    const root = h("span", { class: "tip name-tip" }, name);
    root.addEventListener("pointerenter", () => {
      if (name.scrollWidth > name.clientWidth) root.setAttribute("data-tip", name.textContent ?? "");
      else root.removeAttribute("data-tip");
    });
    return root;
  }

  /** Texts of the windows. They are set again when the language changes. */
  const words = labels(t);
  const { bind, track } = words;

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
    changed: () => void refreshActions(),
  });

  const shells = mountShellWindow({
    translate: key => host.translate(key),
    language: () => host.language(),
    refreshIcons: () => host.refreshIcons(),
    fail: error => host.fail(error),
    changed: () => void refresh(),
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
    changed: () => void refresh(),
    home: () => overview?.thisDevice.home ?? null,
  });

  /** The names of the provider servers of this Mac, for the log. */
  let providerNames = new Map<string, string>();

  const explorer = mountFilesExplorer({
    translate: key => host.translate(key),
    language: () => host.language(),
    refreshIcons: () => host.refreshIcons(),
    fail: error => host.fail(error),
  });

  /** An icon-only button with its name as a tip. The wrapper carries the tip, so a disabled button can still give a reason. */
  function iconButton(label: string, name: string, extra = "") {
    const button = h("button", { type: "button", class: `icon-button ${extra}`.trim(), "aria-label": label }, icon(name));
    const root = h("span", { class: "tip", "data-tip": label }, button);
    return {
      root,
      button,
      /** Turns the button off with the reason as its tip, or back on with its name. */
      disable(reason: string | undefined, name = label): void {
        const off = reason !== undefined;
        if (button.disabled !== off) button.disabled = off;
        setTip(root, reason ?? name);
      },
    };
  }

  /** A button with an icon and a word, with the API of `iconButton`: its wrapper carries the reason when it is off. */
  function labelButton(label: string, name: string, extra = "") {
    const word = h("span", {}, label);
    const button = h("button", { type: "button", class: `add-device-button ${extra}`.trim() }, icon(name), word);
    const root = h("span", { class: "tip", "data-tip": label }, button);
    return {
      root,
      button,
      word,
      disable(reason: string | undefined, name = label): void {
        const off = reason !== undefined;
        if (button.disabled !== off) button.disabled = off;
        setTip(root, reason ?? name);
      },
    };
  }

  /** The mailbox button of a row, with the count of what is new. With `word`, it is a pill with that word and no count of its own. */
  function mailboxButton(word?: string) {
    const base = word ? labelButton(word, "mail", "device-pill mailbox-button") : iconButton(t("mailbox"), "mail", "outlined mailbox-button");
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
   * The card of a device, which selects it. Its `pane` stands in the detail pane beside the list, which shows the selected
   * one only. A button over the whole card keeps the card's own buttons clickable.
   */
  function deviceSelect(key: string, head: HTMLElement, label: HTMLElement, pane: HTMLElement): HTMLButtonElement {
    const id = `device-panel-${++sequence}`;
    label.id = `${id}-label`;
    pane.id = id;
    pane.setAttribute("aria-labelledby", label.id);
    const toggle = h("button", {
      type: "button", class: "device-toggle", "aria-labelledby": label.id, "aria-controls": id, "aria-pressed": "false",
    });
    const apply = (open: boolean): void => {
      head.toggleAttribute("data-open", open);
      pane.toggleAttribute("data-open", open);
      pane.inert = !open;
      toggle.setAttribute("aria-pressed", String(open));
    };
    disclosures.set(key, apply);
    apply(isOpen(key));
    toggle.addEventListener("click", () => select(key));
    head.prepend(toggle);
    detailHost.append(pane);
    return toggle;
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

  /** Fields that hold typed input. They are emptied when the user leaves the view. */
  const searches = new Set<() => boolean>();

  /** A search field for the header line of a tab. `onChange` runs as the user types and when the field is cleared. */
  function searchField(label: Message, onChange: () => void) {
    const input = h("input", { class: "field", type: "text", autocomplete: "off", spellcheck: "false" });
    const clear = iconButton(t("clearSearch"), "x");
    clear.root.hidden = true;
    const root = h("div", { class: "tab-search" }, icon("search"), input, clear.root);
    const change = (): void => {
      clear.root.hidden = input.value === "";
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
      clear.root.hidden = true;
      return true;
    });
    return { root, query: (): string => input.value.trim().toLocaleLowerCase() };
  }

  /** The tabs of a device. The choice is kept for the device. */
  function deviceTabs(key: string, label: string, specs: readonly TabSpec[], summaries: boolean, onSelect: (id: string) => void) {
    const tabs = tabset({
      id: `device-tabs-${++sequence}`, label, translate: t, tabs: specs, summaries,
      initial: tabOf(key, specs.map(spec => spec.id)),
      onSelect: id => {
        tabChoices = { ...tabChoices, [key]: id };
        persist();
        onSelect(id);
      },
    });
    // Each tab is as wide as its icon, words, and badge, so a long one such as Tools 1/3 is never cut.
    tabs.bar.setAttribute("data-fit", "");
    return {
      root: h("div", { class: "device-tabs", "data-device": key === "this" ? "this" : "other" }, tabs.bar, tabs.panels),
      selected: tabs.selected,
      select: tabs.select,
      summary: tabs.summary,
    };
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
            built = true;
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

  /** The actions whose name has `query` in it. The query is already lowercase. */
  function filterActions(actions: readonly SavedAction[], query: string): SavedAction[] {
    return query === "" ? [...actions] : actions.filter(action =>
      action.name.toLocaleLowerCase().includes(query) || (action.description ?? "").toLocaleLowerCase().includes(query));
  }

  /** `2 actions · next 02:00`, `1 action`, or `No actions`. */
  function actionCount(list: readonly SavedAction[]): string {
    const base = list.length === 0 ? t("actionCountNone")
      : list.length === 1 ? t("actionCountOne") : fill(t("actionCountMany"), { count: list.length });
    const next = list.flatMap(action => action.nextRun === null ? [] : [action.nextRun]);
    return next.length ? `${base} · ${fill(t("actionsNextSummary"), { time: formatClock(Math.min(...next), host.language()) })}` : base;
  }

  function weekday(day: number): string {
    const index = Number.isFinite(day) ? ((Math.trunc(day) % 7) + 7) % 7 : 0;
    // 7 January 2024 is a Sunday.
    return new Date(2024, 0, 7 + index).toLocaleDateString(host.language(), { weekday: "long" });
  }

  function scheduleText(schedule: ActionSchedule | null): string {
    if (schedule === null) return t("actionManual");
    if (schedule.kind === "daily") return fill(t("actionDaily"), { time: schedule.time });
    if (schedule.kind === "weekly") return fill(t("actionWeekly"), { day: weekday(schedule.day), time: schedule.time });
    return fill(t("actionOnce"), { time: formatClock(schedule.at, host.language()) });
  }

  /** The schedule, who set it when this is the device itself, and how the last run went. */
  function actionText(action: SavedAction, own: boolean): string {
    const parts = [scheduleText(action.schedule)];
    if (own && action.schedule && action.scheduledBy) {
      parts.push(action.scheduledBy === "local" ? t("actionSetHere")
        : action.scheduledByName ? fill(t("actionSetBy"), { name: action.scheduledByName }) : t("actionSetByOther"));
    }
    const last = action.lastRun;
    if (last) {
      const key: Message = last.ok ? "actionLastOk" : last.timedOut ? "actionLastTimedOut" : "actionLastFailed";
      parts.push(fill(t(key), { age: elapsed(last.end) }));
    }
    return parts.join(" · ");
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

  /** Runs an action and opens the window of its result. A device that refuses, or an action that is busy, says so as a notice. */
  async function startRun(target: Target, action: SavedAction, trigger: HTMLElement): Promise<void> {
    try {
      const { runId } = await desktop.runAction(target.id, action.id);
      windows.openRun(target, action, runId, trigger);
    } catch (error) {
      if (error === "notPermitted" && target.id !== null) actionsOf(target.id).permitted = false;
      else host.fail(error);
    }
    void refreshActions();
  }

  async function deleteAction(action: SavedAction): Promise<void> {
    confirming = undefined;
    try {
      await desktop.deleteAction(action.id);
    } catch (error) {
      host.fail(error);
    }
    await readLocalActions();
  }

  /** The row of an action. Its own device also edits and deletes it. Another device only runs and schedules it. */
  function actionRow(device: { id: string; name: string } | undefined): (action: SavedAction) => Row<SavedAction> {
    const target = (): Target => device ?? { id: null, name: "" };
    return action => {
      let latest = action;
      const name = h("strong", {}, action.name);
      const description = h("span", { class: "setting-note action-description" });
      const summary = h("span", { class: "setting-note" });
      const edit = !device && iconButton(fill(t("editAction"), { action: action.name }), "pencil", "outlined");
      const schedule = iconButton(fill(t("scheduleAction"), { action: action.name }), "calendar-clock", "outlined");
      schedule.button.setAttribute("aria-haspopup", "dialog");
      const remove = !device && iconButton(fill(t("deleteAction"), { action: action.name }), "trash-2");
      const run = appOpenButton();
      const confirm = remove && h("div", { class: "device-confirm", hidden: true });
      const buttons = remove && confirmButtons(t("deleteActionAccept"), () => { void deleteAction(latest); }, () => {
        confirming = undefined;
        render();
        remove.button.focus();
      });
      if (confirm && buttons) confirm.append(h("span", { class: "setting-note" }, t("deleteActionConfirm")), buttons.accept.root, buttons.cancel.root);
      const controls = h("div", { class: "device-end" },
        edit && edit.root, schedule.root, remove && remove.root, confirm, run.root);
      const root = h("div", { class: "device-row" },
        h("span", { class: "action-icon" }, icon("square-terminal")),
        h("div", { class: "device-row-text" }, oneLine(name), description, summary), controls);
      edit && edit.button.addEventListener("click", () => windows.openForm(latest, edit.button));
      schedule.button.addEventListener("click", () => windows.openSchedule(target(), latest, schedule.button));
      run.button.addEventListener("click", () => void startRun(target(), latest, run.button));
      if (remove && buttons) {
        remove.button.addEventListener("click", () => {
          confirming = `action:${latest.id}`;
          render();
          buttons.cancel.button.focus();
        });
      }
      return {
        root,
        update(current) {
          latest = current;
          const about = current.description ?? "";
          setHidden(description, about === "");
          if (about !== "") fadeText(description, about);
          fadeText(summary, actionText(current, device === undefined));
          root.toggleAttribute("data-failed", current.notifyOnFailure && current.lastRun !== null && !current.lastRun.ok);
          const label = fill(t("runAction"), { action: current.name });
          run.set(label, current.busy ? t("runRunning") : t("runNow"), current.busy);
          if (run.button.disabled !== current.busy) run.button.disabled = current.busy;
          if (confirm && edit && remove) {
            const controls = [edit.root, schedule.root, remove.root, run.root];
            if (confirming === `action:${current.id}`) only([confirm, ...controls], [confirm]);
            else only([confirm, ...controls], controls);
          }
        },
      };
    };
  }

  const actionSignature = (action: SavedAction): string => JSON.stringify([host.language(), action.name]);

  /** Saves the level and the screen of a device. A level without the mailbox drops what waits for that device. */
  async function setPermissions(controller: Controller, level: AccessLevel, screen: boolean): Promise<void> {
    try {
      await desktop.setPeerPermissions(controller.id, { level, screen });
    } catch (error) {
      host.fail(error);
      throw error;
    } finally {
      await refresh();
    }
  }

  /** The capabilities that a level can grant, as the app lists them. */
  function registry(): DeclaredCapability[] {
    return overview?.thisDevice.capabilities ?? [];
  }

  async function removeController(controller: Controller): Promise<void> {
    confirming = undefined;
    try {
      await desktop.removePeer(controller.id);
    } catch (error) {
      host.fail(error);
    }
    await refresh();
  }

  async function forgetRemote(device: RemoteDevice): Promise<void> {
    confirming = undefined;
    try {
      const { removeOnDevice, pending } = await desktop.forgetDevice(device.id);
      const { [device.id]: _forgotten, ...rest } = recentApps;
      recentApps = rest;
      persist();
      // A device that answered took the key out itself. One out of reach is asked when it is back. An
      // older version does not know the request, so the person removes the key there.
      if (removeOnDevice) host.notify("forgetRemoveThere");
      else if (pending) host.notify("forgetPending");
    } catch (error) {
      host.fail(error);
    }
    await refresh();
  }

  function confirmButtons(yesLabel: string, yes: () => void, no: () => void) {
    const accept = iconButton(yesLabel, "check", "danger");
    const cancel = iconButton(t("cancel"), "x");
    accept.button.addEventListener("click", yes);
    cancel.button.addEventListener("click", no);
    return { accept, cancel };
  }

  /** Ends the shell of a device now. */
  async function revokeShell(controller: Controller): Promise<void> {
    confirming = undefined;
    try {
      await desktop.revokeShell(controller.id);
    } catch (error) {
      host.fail(error);
    }
    await refresh();
  }

  /** Stops sharing files with a device now. Its transfers in progress end. */
  async function revokeFiles(controller: Controller): Promise<void> {
    confirming = undefined;
    try {
      await desktop.revokeFiles(controller.id);
    } catch (error) {
      host.fail(error);
    }
    await refresh();
  }

  /** `until 17:00` for files that have an end, and `until off` for those that do not. */
  function filesChipText(files: FilesGrant): string {
    return files.until === "untilOff" ? t("permFilesUntilOff")
      : fill(t("permFilesUntil"), { time: formatClock(files.until, host.language()) });
  }

  /** `until 17:00` for a shell that has an end, and `until off` for one that does not. */
  function shellChipText(shell: NonNullable<ShellState>): string {
    return shell.until === "untilOff" ? t("permShellUntilOff")
      : fill(t("permShellUntil"), { time: formatClock(shell.until, host.language()) });
  }

  function controllerRow(controller: Controller): Row<Controller> {
    let current = controller;
    const detail = h("span", { class: "setting-note" });
    const shellConfirm = confirmButtons(t("shellTurnOff"), () => { void revokeShell(current); }, () => {
      confirming = undefined;
      render();
      shellChip?.focus();
    });
    let shellChip: HTMLButtonElement | undefined;
    const filesConfirm = confirmButtons(t("filesTurnOff"), () => { void revokeFiles(current); }, () => {
      confirming = undefined;
      render();
      filesChip?.focus();
    });
    let filesChip: HTMLButtonElement | undefined;
    // A level without the mailbox deletes what waits for that device, so the row asks first when something does.
    let waiting: AccessLevel | undefined;
    const mailboxConfirm = confirmButtons(t("mailboxTurnOff"), () => {
      confirming = undefined;
      const level = waiting;
      waiting = undefined;
      if (level) void setPermissions(current, level, current.permissions.screen).catch(() => undefined);
    }, () => {
      confirming = undefined;
      waiting = undefined;
      render();
      level.group.querySelector<HTMLButtonElement>("[aria-pressed=true]")?.focus();
    });
    mailboxConfirm.cancel.root.dataset.tip = t("mailboxKeep");
    mailboxConfirm.cancel.button.setAttribute("aria-label", t("mailboxKeep"));
    /** Applies a level, or asks first when it ends a mailbox that holds something. */
    const apply = (next: AccessLevel): Promise<void> => {
      if (current.permissions.mailbox && !levelAllows(next, "mailbox") && (mailboxOf({ peer: current.id })?.pending ?? 0) > 0) {
        waiting = next;
        confirming = `mailbox:${current.id}`;
        render();
        mailboxConfirm.cancel.button.focus();
        return Promise.resolve();
      }
      return setPermissions(current, next, current.permissions.screen);
    };
    const level = levelChoice(t, (kind, from) => {
      if (kind !== "custom") {
        if (kind !== current.permissions.level.kind) void apply({ kind }).catch(() => undefined);
        return;
      }
      // Custom brings back its last list at once, and opens its window each time, so the person changes the list there.
      const list = current.permissions.level.kind === "custom" ? current.permissions.level.capabilities : current.permissions.custom;
      if (current.permissions.level.kind !== "custom") void apply({ kind: "custom", capabilities: list }).catch(() => undefined);
      capabilityWindow.open(current.name, registry(), list, from, capabilities => apply({ kind: "custom", capabilities }));
    });
    const chips = permissions.map(permission => {
      const label = h("span", { class: "chip-label" }, t(permission.label));
      // The time that a shell or files end at, as a short suffix. The label and the suffix stay on one line.
      const suffix = h("span", { class: "chip-suffix" });
      const chip = h("button", {
        type: "button", class: "permission-chip", "aria-pressed": "false", "aria-label": t(permission.label),
      }, icon(permission.icon), label, suffix);
      const wrapper = h("span", { class: "tip" }, chip);
      if (permission.id === "shell") shellChip = chip;
      if (permission.id === "files") filesChip = chip;
      chip.addEventListener("click", () => {
        const on = chip.getAttribute("aria-pressed") === "true";
        if (permission.id === "screen") {
          void setPermissions(current, current.permissions.level, !on).catch(() => undefined);
        } else if (on) {
          // Turning the shell or the files off asks first, in the row.
          confirming = `${permission.id}:${current.id}`;
          render();
          (permission.id === "shell" ? shellConfirm : filesConfirm).cancel.button.focus();
        } else if (permission.id === "shell") {
          shells.open({ id: current.id, name: current.name }, chip);
        } else {
          fileGrants.open({ id: current.id, name: current.name }, chip);
        }
      });
      return { permission, chip, suffix, wrapper };
    });
    // Each chip says what it allows, and with a short chip its name, in its tip. The shell has its own window, which says it.
    const chipBox = h("div", { class: "permission-chips" }, ...chips.map(({ wrapper }) => wrapper));
    const mailbox = mailboxButton();
    mailbox.button.addEventListener("click", () => host.openMailbox({ peer: current.id }, current.name, null, mailbox.button));
    const remove = iconButton(fill(t("removeController"), { device: controller.name }), "user-minus");
    const { accept, cancel } = confirmButtons(t("removeAccess"), () => { void removeController(current); }, () => {
      confirming = undefined;
      render();
      remove.button.focus();
    });
    const confirm = h("div", { class: "device-confirm", hidden: true },
      h("span", { class: "setting-note" }, t("removeConfirm")), accept.root, cancel.root);
    const offConfirm = h("div", { class: "device-confirm", hidden: true },
      h("span", { class: "setting-note" }, t("shellOffConfirm")), shellConfirm.accept.root, shellConfirm.cancel.root);
    const filesOffConfirm = h("div", { class: "device-confirm", hidden: true },
      h("span", { class: "setting-note" }, t("filesOffConfirm")), filesConfirm.accept.root, filesConfirm.cancel.root);
    const mailboxOffText = h("span", { class: "setting-note" });
    const mailboxOffConfirm = h("div", { class: "device-confirm", hidden: true },
      mailboxOffText, mailboxConfirm.accept.root, mailboxConfirm.cancel.root);
    remove.button.addEventListener("click", () => {
      confirming = current.id;
      render();
      cancel.button.focus();
    });
    const text = h("div", { class: "device-row-text" }, oneLine(h("strong", {}, controller.name)), detail);
    const root = h("div", { class: "device-row controller-row" },
      kindIcon(controller.kind),
      text,
      level.group, chipBox, mailbox.root, remove.root, confirm, offConfirm, filesOffConfirm, mailboxOffConfirm);
    /**
     * The row is one line, and it shows whole words or icons, never cut words. `need` holds the width that the row
     * without its name takes at each stage: all words, the level as icons (Custom keeps its
     * count), then the chips as icons too. A copy of the row measures it outside the layout, so the stage follows only the width of the row, and a
     * hover or a stage change can never measure again and flicker.
     */
    const stages = ["", "level", "all"] as const;
    let need: number[] = [];
    const measure = (): void => {
      if (!root.isConnected || !root.parentElement) return;
      const probe = root.cloneNode(true) as HTMLElement;
      probe.querySelector(".device-row-text")?.remove();
      probe.classList.add("row-probe");
      probe.setAttribute("aria-hidden", "true");
      root.parentElement.append(probe);
      need = stages.map(stage => {
        if (stage) probe.setAttribute("data-compact", stage); else probe.removeAttribute("data-compact");
        return probe.getBoundingClientRect().width;
      });
      probe.remove();
    };
    const fit = (): void => {
      if (root.clientWidth === 0) return;
      if (need.length === 0) measure();
      if (need.length === 0) return;
      const gap = parseFloat(getComputedStyle(root).columnGap) || 0;
      const room = root.clientWidth - MIN_NAME_WIDTH - gap;
      const at = need.findIndex(width => width <= room);
      const stage = stages[at === -1 ? stages.length - 1 : at];
      if ((root.getAttribute("data-compact") ?? "") === stage) return;
      if (stage) root.setAttribute("data-compact", stage); else root.removeAttribute("data-compact");
    };
    const refit = (): void => { need = []; fit(); };
    new ResizeObserver(fit).observe(root);
    return {
      root,
      update(next) {
        current = next;
        fadeText(detail, next.connected ? t("connectedNow")
          : next.lastAccess === null ? t("noAccessYet") : fill(t("lastAccess"), { age: elapsed(next.lastAccess) }));
        level.show(next.permissions.level, registry().length, next.permissions.custom);
        for (const { permission, chip, suffix, wrapper } of chips) {
          const on = next.permissions[permission.id] === true;
          setAttribute(chip, "aria-pressed", String(on));
          chip.toggleAttribute("data-on", on);
          const name = t(permission.label);
          const until = permission.id === "shell" ? next.shell?.until : permission.id === "files" ? next.files?.until : undefined;
          const full = until === undefined ? name
            : permission.id === "shell" ? shellChipText(next.shell!) : filesChipText(next.files!);
          const when = until === undefined ? "" : until === "untilOff" ? "∞" : formatClock(until, host.language());
          fadeText(suffix, when);
          // A date and a time (`11/25, 02:00`) take the room of the word, which the tip and the label of the button keep.
          chip.toggleAttribute("data-long", when.length > 5);
          setAttribute(chip, "aria-label", full);
          setTip(wrapper, permission.hint ? `${full}. ${t(permission.hint)}` : full);
        }
        const removing = confirming === next.id;
        const turningOff = confirming === `shell:${next.id}`;
        const turningFilesOff = confirming === `files:${next.id}`;
        const turningMailboxOff = confirming === `mailbox:${next.id}`;
        fadeText(mailboxOffText, fill(t("mailboxOffConfirm"), { n: mailboxOf({ peer: next.id })?.pending ?? 0 }));
        const normal = [level.group, chipBox, mailbox.root, remove.root];

        only([...normal, confirm, offConfirm, filesOffConfirm, mailboxOffConfirm],
          removing ? [confirm] : turningOff ? [offConfirm] : turningFilesOff ? [filesOffConfirm]
            : turningMailboxOff ? [mailboxOffConfirm] : normal);
        // The mailbox shows once the person here turned it on for that device. Its place stays, so the chips of every row line up.
        mailbox.root.toggleAttribute("data-absent", !next.permissions.mailbox);
        mailbox.button.inert = !next.permissions.mailbox;
        mailbox.set(mailboxOf({ peer: next.id })?.unread ?? 0);
        refit();
        // The times fade to their new text, so the row is measured once more after they did.
        window.setTimeout(refit, 400);
      },
    };
  }

  /** A change to the keys file that a shell may have made. It stays until the person dismisses it. */
  function warningRow(warning: WarningItem): Row<WarningItem> {
    let current = warning;
    const dismiss = iconButton(t("keysDismiss"), "x");
    dismiss.button.addEventListener("click", () => {
      void desktop.dismissKeysWarning(Number(current.id)).catch(error => host.fail(error)).then(() => refresh());
    });
    const text = h("span", { class: "setting-note" });
    return {
      root: h("div", { class: "device-row keys-warning", role: "alert" },
        icon("triangle-alert"), h("div", { class: "device-row-text" }, text), dismiss.root),
      update(next) {
        current = next;
        setText(text, `${fill(t("keysChanged"), { name: next.name })} · ${formatMoment(next.time, host.language())}`);
      },
    };
  }

  function settingRow(name: string, label: Message, ...end: Child[]) {
    const text = h("span", { class: "setting-label" }, t(label));
    return { text, root: h("div", { class: "setting-row" }, icon(name), text, h("div", { class: "device-end" }, ...end)) };
  }

  function thisDeviceBody() {
    const accessInfo = h("span", { class: "tip option-info", tabindex: "0", role: "img" }, icon("info"));
    const accessLabel = h("span", { class: "setting-label" }, t("remoteAccess"), " ", accessInfo);
    const warnIcon = h("span", { class: "access-icon", "data-kind": "warn" }, icon("triangle-alert"));
    const okIcon = h("span", { class: "access-icon", "data-kind": "ok" }, icon("check"));
    const accessMessage = h("span", {});
    const accessNote = h("p", { class: "setting-note access-note" }, warnIcon, okIcon, accessMessage);
    // After Cut all access, Remote Login may stay on. The note says so, and the button opens Sharing settings.
    const cutNote = h("p", { class: "setting-note access-note", role: "status", hidden: true }, bind(h("span"), "cutAllRemoteLoginOn"));
    const enableLabel = h("span", {}, t("remoteAccessEnable"));
    const enable = h("button", { type: "button", class: "access-action", "data-attention": "" }, icon("power"), enableLabel);
    // Each way to change remote access says in its tip what it does.
    const enableTip = h("span", { class: "tip" }, enable);
    const sharing = iconButton(t("openSharingSettings"), "square-arrow-out-up-right", "outlined");
    // Remote access turns off with one clear button, which asks first in the row.
    const disableLabel = bind(h("span"), "remoteAccessDisable");
    const disable = h("button", { type: "button", class: "access-action outline" }, icon("power"), disableLabel);
    const passwords = { root: h("span", { class: "tip" }, disable), button: disable };
    const passwordButtons = confirmButtons(t("remoteAccessDisableAccept"), () => { void disableAccess(); }, () => {
      confirming = undefined;
      render();
      passwords.button.focus();
    });
    const passwordConfirm = h("div", { class: "device-confirm", hidden: true },
      bind(h("span", { class: "setting-note" }), "remoteAccessDisableConfirm"), passwordButtons.accept.root, passwordButtons.cancel.root);
    const access = {
      root: h("div", { class: "setting-row device-access" },
        icon("shield-check"),
        h("div", { class: "access-text" }, accessLabel, accessNote, cutNote),
        h("div", { class: "device-end" }, enableTip, sharing.root, passwords.root, passwordConfirm)),
    };
    enable.addEventListener("click", () => { void enableAccess(enable); });
    sharing.button.addEventListener("click", () => { void openSharing(); });
    passwords.button.addEventListener("click", () => {
      confirming = "passwords";
      render();
      passwordButtons.cancel.button.focus();
    });
    const screenInfo = h("span", { class: "tip option-info", tabindex: "0", role: "img" }, icon("info"));
    const screenLabel = h("span", { class: "setting-label" }, t("screenSharing"), " ", screenInfo);
    const screenWarn = h("span", { class: "access-icon", "data-kind": "warn" }, icon("triangle-alert"));
    const screenOk = h("span", { class: "access-icon", "data-kind": "ok" }, icon("check"));
    const screenMessage = h("span", {});
    const screenNote = h("p", { class: "setting-note access-note" }, screenWarn, screenOk, screenMessage);
    const screenEnableLabel = h("span", {}, t("screenSharingEnable"));
    const screenEnable = h("button", { type: "button", class: "access-action", "data-attention": "" }, icon("power"), screenEnableLabel);
    const screenSettings = iconButton(t("openSharingSettings"), "square-arrow-out-up-right", "outlined");
    // Right after Screen Sharing turns on, one button lets the device that controls this one open it.
    // With more than one such device, it leads to their list, where the person picks.
    const screenAllowLabel = h("span", { class: "screen-allow-label" });
    const screenAllow = h("button", { type: "button", class: "access-action screen-allow", "data-attention": "" }, icon("monitor"), screenAllowLabel);
    const screenAllowTip = h("span", { class: "tip screen-allow-tip", hidden: true }, screenAllow);
    let screenFor: Controller | undefined;
    const screenRow = h("div", { class: "setting-row device-access" },
      icon("monitor"),
      h("div", { class: "access-text" }, screenLabel, screenNote),
      h("div", { class: "device-end" }, screenEnable, screenAllowTip, screenSettings.root));
    screenEnable.addEventListener("click", () => { void enableScreen(screenEnable); });
    screenAllow.addEventListener("click", () => {
      offerScreen = false;
      if (screenFor) void setPermissions(screenFor, screenFor.permissions.level, true).catch(() => undefined);
      else {
        render();
        tabs.select("who", true);
      }
    });
    screenSettings.button.addEventListener("click", () => { void openScreenSettings(); });
    const pairingLabel = h("span", { class: "setting-label" }, t("addDeviceTitle"));
    // The count of paired devices leads to the Permissions tab, where each of them is listed.
    const pairingCount = h("span", {});
    const pairingLink = h("button", { type: "button", class: "paired-link" }, pairingCount, icon("chevron-right"));
    const pairingState = h("p", { class: "setting-note pairing-state" }, pairingLink);
    pairingLink.addEventListener("click", () => tabs.select("who", true));
    // Allow control, at the top of the view, opens the window. This row says how many devices are paired.
    const pairingRow = h("div", { class: "setting-row device-access" },
      icon("lock-keyhole"),
      h("div", { class: "access-text" }, pairingLabel, pairingState));

    const socketNote = note();
    const controllerRows = h("div", { class: "device-rows" });
    const controllerList = list<Controller>(
      controllerRows, controller => JSON.stringify([host.language(), controller.name, controller.kind]), controllerRow);
    const warningRows = h("div", { class: "device-rows" });
    const warningList = list<WarningItem>(warningRows, warning => JSON.stringify([host.language(), warning.name]), warningRow);

    const actionsSummary = h("span", { class: "section-summary" });
    const actionSearch = searchField("searchActions", () => render());
    const addAction = iconButton(t("addAction"), "plus", "outlined");
    addAction.button.setAttribute("aria-haspopup", "dialog");
    addAction.button.addEventListener("click", () => windows.openForm(undefined, addAction.button));
    const actionRows = h("div", { class: "device-rows" });
    const actionsBody = tabBody(actionRows);
    const actionList = list<SavedAction>(actionRows, actionSignature, actionRow(undefined));

    const logCount = h("span", { class: "setting-note" });
    const logList = h("ol", { class: "proxy-log device-log-list", "data-mode": "log" });
    const logBody = tabBody(logList, bind(h("p", { class: "setting-note" }), "remoteLogNote"));
    // With remote access off, the paired Macs stay, but none of them can connect: a warning says so and leads to the
    // place that turns it on, and their rows dim and take no input, so nothing reads as active.
    const pausedText = bind(h("span", {}), "controllersPaused");
    const pausedLabel = bind(h("span", {}), "controllersPausedGo");
    const pausedGo = h("button", { type: "button", class: "access-action" }, icon("power"), pausedLabel);
    pausedGo.addEventListener("click", () => revealAccess?.());
    const pausedBox = collapse(h("div", { class: "controllers-paused notice-wash", "data-tone": "warning" }, icon("lock-keyhole"), pausedText, pausedGo));
    const controllersBody = tabBody(pausedBox.root, controllerRows);
    let logDrawn = -1;

    const cutLabel = h("span", { class: "setting-label" }, t("cutAll"));
    const cutButton = h("button", { type: "button", class: "setting-row device-cut" }, icon("hand"), cutLabel);
    const cutTip = h("span", { class: "tip device-cut-tip" }, cutButton);
    const cutCancelAction = () => {
      confirming = undefined;
      render();
      cutButton.focus();
    };
    const cutButtons = confirmButtons(t("cutAll"), () => { void cutAll(); }, cutCancelAction);
    const cutAsk = settingRow("hand", "cutConfirm", cutButtons.accept.root, cutButtons.cancel.root);
    cutAsk.root.classList.add("device-cut-confirm");
    cutAsk.root.hidden = true;
    const cut = h("div", { class: "device-cut-box" }, cutTip, cutAsk.root);
    cutButton.addEventListener("click", () => {
      confirming = "cut";
      render();
      cutButtons.cancel.button.focus();
    });

    // The warnings and the note of the socket are alerts, so they stay above the tabs whichever tab shows.
    const accessBody = tabBody(access.root, screenRow, pairingRow, cut);
    // Allow control without remote access leads here: the Access tab opens and its Turn on button takes the focus.
    revealAccess = () => {
      tabs.select("access", true);
      window.setTimeout(() => {
        enable.scrollIntoView({ block: "nearest", behavior: reducedMotion.matches ? "auto" : "smooth" });
        enable.focus({ preventScroll: true });
      }, 320);
    };
    const tabs = deviceTabs("this", t("tabListThis"), [
      { id: "access", title: "tabAccess", icon: "shield-check", panel: tabColumn(accessBody) },
      { id: "who", title: "tabWho", icon: "user-round", panel: tabColumn(controllersBody) },
      {
        id: "actions", title: "sectionActions", icon: "square-terminal",
        panel: tabColumn(actionsBody, h("div", { class: "tab-head" }, actionSearch.root, actionsSummary, addAction.root)),
      },
      { id: "log", title: "deviceLog", icon: "scroll-text", panel: tabColumn(logBody, h("div", { class: "tab-head" }, logCount)) },
    ], false, () => {
      watchActions(true);
      watchLog(true);
    });
    // The log has nothing to focus, so its area takes the focus to scroll with the keys.
    logBody.scroll.tabIndex = 0;
    logBody.scroll.setAttribute("role", "region");
    logBody.scroll.setAttribute("aria-label", t("deviceLog"));
    const root = h("div", { class: "device-body" }, warningRows, socketNote.root, tabs.root);

    return {
      root,
      update(data: DevicesOverview["thisDevice"]): void {
        const remote = data.remoteAccess;
        const off = remote.remoteLogin === "off";
        const noUser = remote.userAllowed === false;
        const needsTurnOn = off || noUser || remote.passwordLogin !== "blocked";
        // An older drop-in still keeps passwords out, so pairing stays open. The same prompt updates it.
        const outdated = !needsTurnOn && remote.managedFile && !remote.managedCurrent;
        const note: Message = off ? "remoteNoteOff" : noUser ? "remoteNoteUser"
          : remote.passwordLogin === "allowed" ? "remoteNotePasswords"
          : remote.passwordLogin === "unknown" ? "remoteNoteUnknown"
          : outdated ? "remoteNoteOutdated" : remote.sshProtected ? "remoteNoteProtected" : "remoteNoteKeys";
        fadeText(accessMessage, t(note));
        const warn = noUser || remote.passwordLogin === "allowed";
        only([warnIcon, okIcon], warn ? [warnIcon] : needsTurnOn || outdated ? [] : [okIcon]);
        accessNote.toggleAttribute("data-warning", warn);
        setTip(accessInfo, t("remoteAccessHelp"));
        setAttribute(accessInfo, "aria-label", t("remoteAccessHelp"));
        fadeText(enableLabel, t(outdated ? (enabling ? "remoteAccessUpdating" : "remoteAccessUpdate")
          : enabling ? "remoteAccessEnabling" : "remoteAccessEnable"));
        setHidden(enableTip, !needsTurnOn && !outdated);
        setTip(enableTip, t(outdated ? "remoteAccessUpdateTip" : "remoteAccessEnableTip"));
        setTip(passwords.root, t("remoteAccessDisableTip"));
        if (enable.disabled !== enabling) enable.disabled = enabling;
        enable.toggleAttribute("data-attention", !enabling);
        enable.setAttribute("aria-busy", String(enabling));
        if (afterCut && (off || data.controllers.length > 0)) afterCut = false;
        setHidden(cutNote, !afterCut);
        setHidden(sharing.root, !(off || noUser || afterCut));
        const canAllow = remote.remoteLogin === "on";
        if (confirming === "passwords" && !canAllow) confirming = undefined;
        only([passwords.root, passwordConfirm],
          canAllow && confirming === "passwords" ? [passwordConfirm] : canAllow ? [passwords.root] : []);
        const screen = localScreen;
        const screenOff = screen !== undefined && !screen.on;
        const screenNoUser = screen?.on === true && screen.userAllowed === false;
        // Until the first answer the note says nothing, so it never shows a state that is not known.
        const screenKey: Message | undefined = !screen ? undefined : screenOff ? "screenNoteOff" : screenNoUser ? "screenNoteUser" : "screenNoteOn";
        fadeText(screenMessage, screenKey ? t(screenKey) : "");
        only([screenWarn, screenOk], screenNoUser ? [screenWarn] : screen?.on ? [screenOk] : []);
        screenNote.toggleAttribute("data-warning", screenNoUser);
        setTip(screenInfo, t("screenSharingHelp"));
        setAttribute(screenInfo, "aria-label", t("screenSharingHelp"));
        fadeText(screenEnableLabel, t(enablingScreen ? "screenSharingEnabling" : "screenSharingEnable"));
        setHidden(screenEnable, !screenOff);
        if (screenEnable.disabled !== enablingScreen) screenEnable.disabled = enablingScreen;
        screenEnable.toggleAttribute("data-attention", !enablingScreen);
        screenEnable.setAttribute("aria-busy", String(enablingScreen));
        setHidden(screenSettings.root, !(screenOff || screenNoUser));
        const waiting = data.controllers.filter(controller => !controller.permissions.screen);
        if (offerScreen && (screen?.on !== true || screenNoUser || waiting.length === 0)) offerScreen = false;
        screenFor = data.controllers.length === 1 ? waiting[0] : undefined;
        const allowText = screenFor ? fill(t("screenAllowOne"), { name: screenFor.name }) : t("screenAllowChoose");
        if (offerScreen) {
          fadeText(screenAllowLabel, allowText);
          setTip(screenAllowTip, allowText);
          setAttribute(screenAllow, "aria-label", allowText);
        }
        setHidden(screenAllowTip, !offerScreen);
        syncGuide();
        const paired = data.controllers.length;
        const pairingText = data.pairing.open && data.pairing.expires !== null
          ? fill(t("pairingWaiting"), { time: formatCountdown(data.pairing.expires - seconds()) })
          : fill(t(paired === 0 ? "pairedNone" : paired === 1 ? "pairedOne" : "pairedMany"), { count: String(paired) });
        // The countdown changes every second and only sets the text. A change of wording fades.
        const pairingKind = data.pairing.open ? "open" : `closed:${paired}`;
        if (pairingState.dataset.kind === pairingKind) setText(pairingCount, pairingText);
        else fadeText(pairingCount, pairingText);
        // While the pairing window counts down, or with no device yet, there is nothing to open.
        const linkOff = data.pairing.open || paired === 0;
        if (pairingLink.disabled !== linkOff) pairingLink.disabled = linkOff;
        pairingState.dataset.kind = pairingKind;
        addAction.disable(localActionsError ? t("actionsUnavailable") : undefined, t("addAction"));
        if (logDrawn !== logVersion) {
          logDrawn = logVersion;
          renderLog(logList, logCount, logBody);
        }
        if (confirming && confirming !== "cut" && confirming !== "passwords" && !confirming.startsWith("forget:") && !confirming.startsWith("drop:") &&
          !(confirming.startsWith("action:") && localActions.some(({ id }) => `action:${id}` === confirming)) &&
          !(confirming.startsWith("shell:") && data.controllers.some(({ id, shell }) => `shell:${id}` === confirming && shell !== null)) &&
          !(confirming.startsWith("files:") && data.controllers.some(({ id, files }) => `files:${id}` === confirming && files !== null)) &&
          !(confirming.startsWith("mailbox:") && data.controllers.some(({ id, permissions }) => `mailbox:${id}` === confirming && permissions.mailbox)) &&
          !data.controllers.some(({ id }) => id === confirming)) confirming = undefined;
        warningList.sync(data.warnings.map(warning => ({ ...warning, id: String(warning.id) })));
        if (data.controllers.length === 0 && confirming === "cut") confirming = undefined;
        controllerList.sync(data.controllers);
        controllersBody.say(data.controllers.length === 0 ? t("noControllers") : "");
        const paused = data.remoteAccess.remoteLogin === "off" && data.controllers.length > 0;
        pausedBox.set(paused);
        controllerRows.toggleAttribute("data-paused", paused);
        controllerRows.inert = paused;
        const reason = data.socket.error;
        socketNote.set(data.socket.listening ? "" : fill(t("socketUnavailable"), {
          reason: reason && Object.prototype.hasOwnProperty.call(messages.en, reason) ? t(reason as Message) : reason ?? "",
        }));
        const matching = filterActions(localActions, actionSearch.query());
        actionList.sync(localActionsError ? [] : matching);
        fadeText(actionsSummary, localActionsError ? "" : actionCount(localActions));
        actionsBody.say(localActionsError ? errorText(localActionsError)
          : localActions.length === 0 ? t("noActions") : matching.length === 0 ? t("actionsNoMatch") : "", localActionsError !== undefined);
        const nobody = data.controllers.length === 0;
        const asking = confirming === "cut";
        if (cutButton.disabled !== nobody) cutButton.disabled = nobody;
        if (nobody) setTip(cutTip, t("noControllers"));
        else cutTip.removeAttribute("data-tip");
        only([cutTip, cutAsk.root], asking ? [cutAsk.root] : [cutTip]);
      },
    };
  }

  async function cutAll(): Promise<void> {
    confirming = undefined;
    try {
      await desktop.cutAllAccess();
      afterCut = true;
    } catch (error) {
      host.fail(error);
    }
    await refresh();
  }

  /** A code that a device sent, in words. A code that has no words shows the generic text. */
  function errorText(code: string): string {
    return Object.prototype.hasOwnProperty.call(messages.en, code) ? t(code as Message) : t("actionsUnavailable");
  }

  function outcomeText(outcome: string): string {
    // An own key only: a word such as `constructor` must not reach the prototype.
    if (Object.prototype.hasOwnProperty.call(logOutcomes, outcome)) return t(logOutcomes[outcome]);
    return Object.prototype.hasOwnProperty.call(messages.en, outcome) ? t(outcome as Message) : outcome;
  }

  /** A request or event name in words. A name that has none shows as it is. */
  function eventText(name: string): string {
    const key = `remoteLogEvent${name.charAt(0).toUpperCase()}${name.slice(1)}`;
    return Object.prototype.hasOwnProperty.call(messages.en, key) ? t(key as Message) : name;
  }

  /** What a file event touched: a path and a size, or for a grant its two choices in words. Text from outside, so only ever set as text. */
  function detailText(entry: RemoteLogEntry): string {
    if (!entry.detail) return "";
    if (entry.request === "filesGranted") {
      const [scope, mode] = entry.detail.split(" ");
      return `${t(scope === "disk" ? "filesScopeDisk" : scope === "home" ? "filesScopeHome" : "filesScopeFolders")} · ${t(mode === "readWrite" ? "filesModeWrite" : "filesModeRead")}`;
    }
    // A use, a refusal, or a gateway change names its server. Each shows the name the server has here.
    if (["providerStream", "providerStreamRefused", "providerGatewayOn", "providerGatewayOff"].includes(entry.request)) return providerNames.get(entry.detail) ?? entry.detail;
    // A shared service names what it was: the Pass-through, or a provider server of this Mac.
    if (entry.request === "hubShareServed" || entry.request === "hubShareRefused") {
      if (entry.detail === "passthrough") return t("hubSharePassThrough");
      if (entry.detail.startsWith("provider:")) {
        const id = entry.detail.slice("provider:".length);
        return providerNames.get(id) ?? id;
      }
    }
    return entry.size === undefined ? entry.detail : `${entry.detail} · ${formatBytes(entry.size, host.language())}`;
  }

  /** Names and request names come from other devices, so they are only ever set as text. */
  function logItem(entry: RemoteLogEntry): HTMLElement {
    const event = eventText(entry.request);
    const detail = detailText(entry);
    return h("li", { class: "proxy-log-entry", "data-outcome": entry.outcome === "ok" ? "ok" : "refused" },
      h("time", {}, formatMoment(entry.time, host.language())),
      h("span", { class: "proxy-log-target" }, entry.name ?? "—"),
      h("span", { class: "proxy-log-target" }, event,
        entry.count && entry.count > 1
          ? h("span", { class: "log-count", "aria-label": fill(t("remoteLogRepeated"), { count: entry.count }) }, `×${entry.count}`)
          : "",
        detail !== "" && h("span", { class: "log-detail" }, detail)),
      h("span", { class: "proxy-log-outcome" }, outcomeText(entry.outcome)));
  }

  /** The entries that the list showed already, so only a new one enters with a motion. `undefined` before the first drawing. */
  let logSeen: Set<string> | undefined;
  let logLoaded = false;
  function renderLog(list: HTMLElement, count: HTMLElement, body: { say(text: string): void }): void {
    // Until the first read there is nothing to say, not even that the log is empty.
    if (!logLoaded) {
      setText(count, "");
      return;
    }
    setText(count, fill(t("remoteLogEntries"), { count: logEntries.length }));
    const seen = logSeen;
    const keys = new Set<string>();
    const items = logEntries.map(entry => {
      const item = logItem(entry);
      const key = JSON.stringify([entry.time, entry.peer, entry.request, entry.name, entry.outcome, entry.count, entry.detail, entry.size]);
      keys.add(key);
      if (seen && !seen.has(key)) window.requestAnimationFrame(() => enterNode(item));
      return item;
    });
    logSeen = keys;
    list.replaceChildren(...items);
    body.say(items.length ? "" : t("remoteLogEmpty"));
  }

  /** Reads the log while its tab shows. A failed read keeps the entries that were shown. */
  async function readLog(): Promise<void> {
    try {
      logEntries = await desktop.getRemoteLog();
    } catch (error) {
      host.fail(error);
      return;
    }
    logLoaded = true;
    logVersion++;
    render();
  }

  function logShows(): boolean {
    return !deviceList.closest("[hidden]") && overview !== undefined && showsTab("this", "log", "access");
  }

  /** Starts or stops the reading of the log. It reads at once when it starts, and when `now` says so. */
  function watchLog(now = false): void {
    if (!logShows()) {
      if (logTicker !== undefined) window.clearInterval(logTicker);
      logTicker = undefined;
      return;
    }
    const starting = logTicker === undefined;
    logTicker ??= window.setInterval(() => {
      if (logShows()) void readLog();
      else watchLog();
    }, logPoll);
    if (starting || now) void readLog();
  }

  // An open window takes Escape first (src/windows.ts). Then Escape drops what waits for a second click.
  document.addEventListener("keydown", event => {
    if (event.key !== "Escape") return;
    if (confirming) {
      confirming = undefined;
      render();
    }
  });

  let guideSignature = "";
  /** True while the service of the guide still needs the user in Sharing. */
  function guideNeeded(): boolean {
    if (guideKind === "screen") return localScreen !== undefined && (!localScreen.on || localScreen.userAllowed === false);
    const access = overview?.thisDevice.remoteAccess;
    return access !== undefined && (access.remoteLogin === "off" || access.userAllowed === false);
  }

  /** Keeps an open guide true to the state, and closes it when the service is ready. */
  function syncGuide(): void {
    if (!guide.isOpen()) return;
    if (guideNeeded()) renderGuide();
    else guide.close(false);
  }

  /** The steps for the user to do in Sharing, when Lazy Worker could not turn a service on by itself. */
  function renderGuide(): void {
    let steps: Message[];
    let picture = false;
    let title: Message = "remoteGuideTitle";
    if (guideKind === "screen") {
      if (!localScreen) return;
      title = "screenGuideTitle";
      steps = ["screenGuideOpen"];
      if (!localScreen.on) steps.push("screenGuideSwitch");
      steps.push("screenGuideUser");
    } else {
      const access = overview?.thisDevice.remoteAccess;
      if (!access) return;
      const off = access.remoteLogin === "off";
      picture = off && access.macosMajor !== null && access.macosMajor >= 13;
      steps = ["remoteGuideOpen"];
      if (off) steps.push(access.macosMajor !== null && access.macosMajor <= 12 ? "remoteGuideTick" : "remoteGuideSwitch");
      steps.push("remoteGuideUser");
    }
    setText(guideTitle, t(title));
    const signature = JSON.stringify([host.language(), guideKind, steps, picture]);
    if (signature === guideSignature) return;
    guideSignature = signature;
    guideBody.replaceChildren(h("div", {},
      h("ol", { class: "guide-steps" }, ...steps.map(step => h("li", {}, t(step)))),
      picture && h("img", {
        class: "guide-image", src: guideImage13, alt: t("remoteGuideImageAlt"), width: "470", height: "406",
      })));
    if (guideBody.firstElementChild && guide.isOpen()) enterNode(guideBody.firstElementChild as HTMLElement);
  }

  const guide = mountWindow(guideWindow, guideClose);
  function openGuide(trigger: HTMLElement | undefined, kind: "login" | "screen" = "login"): void {
    guideKind = kind;
    renderGuide();
    guide.open(trigger, guideOpen);
  }
  guideOpen.addEventListener("click", () => { void (guideKind === "screen" ? openScreenSettings() : openSharing()); });

  async function openSharing(): Promise<void> {
    try {
      await desktop.openSharingSettings();
    } catch (error) {
      host.fail(error);
    }
  }

  /** One administrator prompt does it all. When the system does not let it finish, the guide shows what to do by hand. */
  async function enableAccess(trigger: HTMLElement): Promise<void> {
    if (enabling) return;
    enabling = true;
    render();
    let guide = false;
    try {
      await desktop.enableRemoteAccess();
    } catch (error) {
      if (error === "remoteLoginStillOff" || error === "userStillNotAllowed") guide = true;
      // A cancelled prompt is the user's own choice, so it shows nothing.
      else if (error !== "adminCanceled") host.fail(error);
    }
    enabling = false;
    await refresh();
    if (guide) openGuide(trigger);
    // The person came here from Allow control: the pairing window opens now that remote access is on.
    else if (pairAfterAccess && !accessMissing()) {
      pairAfterAccess = false;
      openPairWindow(allowButton);
    }
  }

  async function openScreenSettings(): Promise<void> {
    try {
      await desktop.openScreenSharingSettings();
    } catch (error) {
      host.fail(error);
    }
  }

  async function readLocalScreen(): Promise<void> {
    try {
      localScreen = await desktop.getScreenSharing();
    } catch {
      // The row keeps its last answer, or says nothing before the first one.
    }
    render();
  }

  /** One administrator prompt turns it on. When the system wants the switch in Settings, the guide shows what to do by hand. */
  async function enableScreen(trigger: HTMLElement): Promise<void> {
    if (enablingScreen) return;
    enablingScreen = true;
    render();
    let guide = false;
    try {
      localScreen = await desktop.enableScreenSharing();
    } catch (error) {
      if (error === "screenStillOff" || error === "userStillNotAllowed") guide = true;
      // A cancelled prompt is the user's own choice, so it shows nothing.
      else if (error !== "adminCanceled") host.fail(error);
    }
    enablingScreen = false;
    // A Screen Sharing that is on now, with a user who may log in, offers the next step in its row.
    offerScreen = localScreen?.on === true && localScreen.userAllowed !== false;
    await readLocalScreen();
    if (guide) openGuide(trigger, "screen");
  }

  async function disableAccess(): Promise<void> {
    confirming = undefined;
    try {
      await desktop.disableRemoteAccess();
    } catch (error) {
      if (error !== "adminCanceled") host.fail(error);
    }
    await refresh();
  }

  /** A line of a window: an icon, a label that follows the language, and the control at the end. */
  function overlayRow(name: string, label: Message, tag: "div" | "label" = "div", ...end: Child[]) {
    const text = h("span", { class: "setting-label" }, bind(h("span"), label));
    return { text, root: h(tag, { class: "setting-row" }, icon(name), text, h("div", { class: "device-end" }, ...end)) };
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

  // ---- Add device: choose a device on this network or type its address, then pair with its code ----
  const addWindow = document.getElementById("add-device-window")!;
  const addBody = document.getElementById("add-device-body")!;
  const addBack = document.getElementById("add-device-back") as HTMLButtonElement;
  const addClose = document.getElementById("add-device-close") as HTMLButtonElement;
  type Found = DiscoveredDevice & { id: string };
  let found: Found[] = [];
  let scanning = false;
  let scanError: Message | undefined;
  let scanSequence = 0;
  type Chosen = { name: string; host: string; port: number; pairing: DiscoveredDevice["pairing"] };
  let selected: Chosen | undefined;
  type AddStep = "choose" | "pair" | "done";
  let step: AddStep = "choose";
  /** The search that repeats while the list shows, so a pairing window that opens later is found. */
  let rescanTimer: number | undefined;
  const rescanEvery = 3000;
  let pairBusy = false;
  let pairLocked = false;
  let pairErrorKey: Message | undefined;
  /** Changes when the window closes or goes back, so the answer of an old pairing does not touch the new screen. */
  let addAttempt = 0;

  const rescan = iconButton(t("addSearchAgain"), "refresh-cw", "outlined");
  bindTip(rescan, "addSearchAgain");
  const foundNote = note();
  const foundRows = h("div", { class: "device-rows" });
  const foundSignature = (device: Found): string => JSON.stringify([host.language(), device.name, device.host, device.port]);
  const foundList = list<Found>(foundRows, foundSignature, foundRow);
  // A device without an open pairing window is only an SSH server on the network. It waits behind a count,
  // so the list shows first the devices that want to pair.
  let showOthers = false;
  const otherRows = h("div", { class: "device-rows found-others-rows" });
  const otherList = list<Found>(otherRows, foundSignature, otherRow);
  const othersLabel = h("span");
  const others = disclosure({
    label: [icon("eye-off"), othersLabel], class: "device-row found-row found-others", chevron: "end",
    onChange: open => {
      showOthers = open;
      renderFound();
    },
  }, otherRows);
  const othersToggleRow = collapse(others.trigger).root;
  const addressField = h("input", {
    class: "field", type: "text", autocomplete: "off", autocapitalize: "off", spellcheck: "false", inputmode: "url",
  });
  bind(addressField, "addAddressPlaceholder", "placeholder");
  bind(addressField, "addAddressLabel", "aria-label");
  const addressNext = iconButton(t("continue"), "arrow-right", "confirm");
  bindTip(addressNext, "continue");
  addressNext.button.type = "submit";
  const addressError = note(true);
  const addressForm = h("form", { class: "pair-form", novalidate: true },
    h("div", { class: "setting-row" }, icon("network"), addressField, h("div", { class: "device-end" }, addressNext.root)),
    addressError.root,
    bind(h("p", { class: "setting-note pair-hint" }), "addAddressHint"));
  const chooseStep = h("div", { class: "pair-step" },
    h("div", { class: "device-subhead" }, bind(h("h3"), "addFound"), rescan.root),
    foundNote.root, foundRows, othersToggleRow, others.root,
    h("div", { class: "device-subhead" }, bind(h("h3"), "addEnterAddress")), addressForm);

  const summaryName = h("strong");
  const summaryWhere = h("span", { class: "setting-note" });
  const accountField = h("input", {
    class: "field pair-field", type: "text", autocomplete: "username", autocapitalize: "off", spellcheck: "false", maxlength: "32",
  });
  const accountInfo = h("span", { class: "tip option-info", tabindex: "0", role: "img" }, icon("info"));
  // The account that an open pairing window announced is shown as text, with a lock, and cannot be changed.
  const accountFixedName = h("span", { class: "pair-account-name" });
  const accountFixed = h("span", { class: "tip pair-account-fixed", tabindex: "0", hidden: true },
    accountFixedName, icon("lock-keyhole"));
  bind(accountFixed, "addAccountShown", "data-tip");
  bind(accountInfo, "addAccountHelp", "data-tip");
  bind(accountInfo, "addAccountHelp", "aria-label");
  bind(accountField, "addAccountPlaceholder", "placeholder");
  bind(accountField, "addAccount", "aria-label");
  const account = overlayRow("user-round", "addAccount", "label", accountField, accountFixed);
  account.text.append(" ", accountInfo);
  const accountError = note(true);
  const codeField = h("input", {
    class: "field pair-code-field", type: "text", inputmode: "numeric", autocomplete: "one-time-code", spellcheck: "false",
    placeholder: "000 000", "aria-describedby": "pair-code-hint",
  });
  const code = overlayRow("key-round", "addCode", "label", codeField);
  const pairLabel = h("span");
  const pairButton = h("button", { type: "submit", class: "access-action" }, icon("link"), pairLabel);
  const pairError = note(true);
  pairError.root.setAttribute("aria-live", "polite");
  const pairStep = h("form", { class: "pair-step pair-form", novalidate: true },
    h("div", { class: "device-row" }, icon("monitor"), h("div", { class: "device-row-text" }, summaryName, summaryWhere)),
    account.root, accountError.root, code.root,
    bind(h("p", { class: "setting-note pair-hint", id: "pair-code-hint" }), "addCodeHint"),
    pairError.root,
    h("div", { class: "guide-actions" }, pairButton));
  // The end of a pairing that worked: the two devices connect, and the window closes by itself after a moment.
  const addDone = h("button", { type: "button", class: "access-action" }, icon("check"), bind(h("span"), "pairDone"));
  const addResult = resultPanel({ visual: connectVisual(), actions: [addDone], closeAfter: RESULT_CLOSE, close: () => addOverlay.close() });
  const doneStep = h("div", { class: "pair-step pair-result" }, addResult.root);
  addBody.append(chooseStep, pairStep, doneStep);

  const addAccountValid = (text: string): boolean => /^[A-Za-z0-9_][A-Za-z0-9_.-]{0,31}$/.test(text);
  const accountFilter = (text: string): string => text.replace(/[^A-Za-z0-9_.-]/g, "").slice(0, 32);
  const addressFilter = (text: string): string => text.replace(/[^A-Za-z0-9.:\-[\]%]/g, "").slice(0, 80);
  const digitsOf = (text: string): string => text.replace(/\D/g, "").slice(0, 6);
  /** The code in two groups of three, as the other device shows it. */
  const codeFilter = (text: string): string => {
    const digits = digitsOf(text);
    return digits.length > 3 ? `${digits.slice(0, 3)} ${digits.slice(3)}` : digits;
  };

  function foundRow(device: Found): Row<Found> {
    let latest = device;
    const where = device.port === 22 ? device.host : `${device.host}:${device.port}`;
    // The badge fades in and out beside the chevron when the device opens or closes its pairing window,
    // so the row keeps its element and its height.
    const open = h("span", { class: "setting-note found-pairing", "aria-hidden": "true" }, icon("radio"), t("addPairingOpen"));
    const root = h("button", { type: "button", class: "device-row found-row" },
      kindIcon("desktop"),
      h("div", { class: "device-row-text" }, oneLine(h("strong", {}, device.name)), h("span", { class: "setting-note" }, where)),
      open,
      icon("chevron-right"));
    root.addEventListener("click", () => choose({
      name: latest.name, host: latest.host, port: latest.port, pairing: latest.pairing,
    }));
    return {
      root,
      update(next) {
        latest = next;
        const announced = next.pairing !== null;
        open.toggleAttribute("data-open", announced);
        open.setAttribute("aria-hidden", String(!announced));
        root.toggleAttribute("data-pairing", announced);
      },
    };
  }

  /** A device without an open pairing window cannot pair, so its row only says that it is there. */
  function otherRow(device: Found): Row<Found> {
    const where = device.port === 22 ? device.host : `${device.host}:${device.port}`;
    const root = h("div", { class: "device-row found-info" },
      kindIcon("desktop"),
      h("div", { class: "device-row-text" }, oneLine(h("strong", {}, device.name)), h("span", { class: "setting-note" }, where)));
    return { root, update() {} };
  }

  function settleIcons(): void {
    if (built) {
      built = false;
      host.refreshIcons();
    }
  }

  function renderFound(): void {
    rescan.disable(scanning ? t("addSearching") : undefined, t("addSearchAgain"));
    rescan.button.toggleAttribute("aria-busy", scanning);
    const pairing = found.filter(device => device.pairing !== null);
    const rest = found.filter(device => device.pairing === null);
    foundList.sync(pairing);
    otherList.sync(rest);
    if (!rest.length) showOthers = false;
    setCollapse(othersToggleRow, rest.length > 0);
    others.set(showOthers);
    const othersText = showOthers ? t("addOthersHide")
      : rest.length === 1 ? t("addOthersOne") : fill(t("addOthersMany"), { count: String(rest.length) });
    // With nothing behind it the row closes, and it keeps its last words while it does.
    if (rest.length > 0 && othersLabel.textContent !== othersText) fadeText(othersLabel, othersText);
    const text = scanning && !found.length ? t("addSearching")
      : scanError ? t(scanError) : !found.length ? t("addNoneFound") : pairing.length ? "" : t("addNonePairing");
    foundNote.set(text);
    settleIcons();
  }

  /** Searches the network. A quiet search is the repeat of the list: it shows no progress, and it keeps the list when it fails. */
  async function scan(quiet = false): Promise<void> {
    window.clearTimeout(rescanTimer);
    const current = ++scanSequence;
    if (!quiet) {
      scanning = true;
      renderFound();
    }
    try {
      const result = await desktop.discoverDevices();
      if (current !== scanSequence) return;
      found = result.map(device => ({ ...device, id: `${device.host}:${device.port}` }));
      scanError = undefined;
    } catch {
      if (current !== scanSequence) return;
      if (!quiet) {
        found = [];
        scanError = "discoveryFailed";
      }
    }
    scanning = false;
    renderFound();
    // Repeat while the list shows, so a window that opens after this one is found.
    rescanTimer = window.setTimeout(() => {
      if (addOverlay.isOpen() && step === "choose") void scan(true);
    }, rescanEvery);
  }

  /** A name or an address, with an optional port. The app checks it again before it connects. */
  function parseAddress(text: string): { host: string; port: number | null } | "invalid" | undefined {
    const value = text.trim();
    if (!value) return undefined;
    const port = (digits: string): number | undefined =>
      /^\d{1,5}$/.test(digits) && Number(digits) >= 1 && Number(digits) <= 65535 ? Number(digits) : undefined;
    const v6 = (address: string): boolean =>
      /^[0-9A-Fa-f:.]{2,45}(%[A-Za-z0-9]{1,15})?$/.test(address) && address.split(":").length > 2;
    if (value.startsWith("[")) {
      const end = value.indexOf("]");
      if (end < 0 || !v6(value.slice(1, end))) return "invalid";
      const rest = value.slice(end + 1);
      if (!rest) return { host: value.slice(1, end), port: null };
      const number = rest.startsWith(":") ? port(rest.slice(1)) : undefined;
      return number === undefined ? "invalid" : { host: value.slice(1, end), port: number };
    }
    const colons = value.split(":").length - 1;
    if (colons > 1) return v6(value) ? { host: value, port: null } : "invalid";
    const [name, digits] = value.split(":");
    const number = colons === 1 ? port(digits) : null;
    if (number === undefined) return "invalid";
    const labels = name.split(".");
    const ipv4 = /^\d{1,3}(\.\d{1,3}){3}$/.test(name) && labels.every(label => Number(label) <= 255);
    const dns = name.length <= 253 && !/^\d+$/.test(labels[labels.length - 1]) &&
      labels.every(label => /^[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?$/.test(label));
    return ipv4 || dns ? { host: name, port: number } : "invalid";
  }

  function renderAddress(): void {
    const parsed = parseAddress(addressField.value);
    const bad = parsed === "invalid";
    addressField.toggleAttribute("aria-invalid", bad);
    addressError.set(bad ? t("addressInvalid") : "");
    addressNext.disable(parsed === undefined || bad ? t(bad ? "addressInvalid" : "continue") : undefined, t("continue"));
  }

  function renderPairForm(): void {
    const user = accountField.value;
    const bad = user !== "" && !addAccountValid(user);
    accountField.toggleAttribute("aria-invalid", bad);
    accountError.set(bad ? t("addAccountInvalid") : "");
    pairError.set(pairErrorKey ? t(pairErrorKey) : "");
    fadeText(pairLabel, t(pairBusy ? "addPairing" : "addPair"));
    const ready = addAccountValid(user) && digitsOf(codeField.value).length === 6 && !pairBusy && !pairLocked;
    if (pairButton.disabled !== !ready) pairButton.disabled = !ready;
    pairButton.setAttribute("aria-busy", String(pairBusy));
    for (const field of [accountField, codeField]) field.readOnly = pairBusy;
    const fixed = selected?.pairing?.account;
    if (fixed !== undefined) {
      setText(accountFixedName, fixed);
      setAttribute(accountFixed, "aria-label", `${t("addAccount")}: ${fixed}. ${t("addAccountShown")}`);
    }
    accountField.hidden = fixed !== undefined;
    accountFixed.hidden = fixed === undefined;
    accountInfo.hidden = fixed !== undefined;
    setText(summaryName, selected?.name ?? "");
    setText(summaryWhere, selected ? (selected.port === 22 ? selected.host : `${selected.host}:${selected.port}`) : "");
  }

  function showStep(next: AddStep): void {
    step = next;
    const shown = { choose: chooseStep, pair: pairStep, done: doneStep }[next];
    only([chooseStep, pairStep, doneStep], [shown]);
    setHidden(addBack, next !== "pair");
    renderPairForm();
  }

  function choose(device: Chosen): void {
    // An answer of the search that is still running must not change the list under this step.
    scanSequence += 1;
    scanning = false;
    window.clearTimeout(rescanTimer);
    selected = device;
    pairLocked = false;
    pairErrorKey = undefined;
    codeField.value = "";
    // The account of an open pairing window fills the field. Without one, the field is empty and the user types it.
    accountField.value = device.pairing?.account ?? "";
    showStep("pair");
    (accountField.value ? codeField : accountField).focus();
  }

  function goBack(): void {
    addAttempt += 1;
    pairBusy = false;
    selected = undefined;
    codeField.value = "";
    pairErrorKey = undefined;
    accountField.value = "";
    showStep("choose");
    addressField.focus();
    void scan(true);
  }

  addDone.addEventListener("click", () => addOverlay.close());
  const addOverlay = mountWindow(addWindow, addClose, { onClose: () => {
    addResult.stop();
    scanSequence += 1;
    window.clearTimeout(rescanTimer);
    scanning = false;
    addAttempt += 1;
    pairBusy = false;
    selected = undefined;
    addressField.value = "";
    accountField.value = "";
    codeField.value = "";
    pairErrorKey = undefined;
    showStep("choose");
    renderAddress();
  } });

  function openAdd(trigger: HTMLElement): void {
    found = [];
    showOthers = false;
    scanError = undefined;
    showStep("choose");
    renderAddress();
    addOverlay.open(trigger, addressField);
    void scan();
  }

  async function submitPair(): Promise<void> {
    if (!selected || pairBusy) return;
    const target = selected;
    const attempt = addAttempt;
    pairBusy = true;
    pairErrorKey = undefined;
    renderPairForm();
    try {
      const device = await desktop.pairDevice(accountField.value, target.host, target.port === 22 ? null : target.port, digitsOf(codeField.value));
      // The new device opens its row when it appears.
      setOpen(`r:${device.id}`, true);
      pairBusy = false;
      if (attempt === addAttempt) {
        showStep("done");
        addResult.show(fill(t("pairPaired"), { name: device.name }), true);
        addDone.focus();
      }
      await refresh();
      return;
    } catch (error) {
      pairBusy = false;
      if (attempt !== addAttempt) return;
      pairErrorKey = typeof error === "string" && Object.prototype.hasOwnProperty.call(pairErrors, error) ? pairErrors[error] : "pairGeneric";
      // A device that cannot prove who it is ends the attempt here. Going back is the way to start again.
      pairLocked = typeof error === "string" && stopErrors.has(error);
      renderPairForm();
      if (error === "wrongCode") {
        // A new code, typed or pasted over the selected one, pairs again by itself.
        codeDigits = 0;
        codeField.focus();
        codeField.select();
      }
    }
  }

  addBack.addEventListener("click", goBack);
  rescan.button.addEventListener("click", () => { void scan(); });
  addressForm.addEventListener("submit", event => {
    event.preventDefault();
    const parsed = parseAddress(addressField.value);
    if (parsed && parsed !== "invalid") choose({ name: parsed.host, host: parsed.host, port: parsed.port ?? 22, pairing: null });
  });
  pairStep.addEventListener("submit", event => {
    event.preventDefault();
    void submitPair();
  });
  filtered(addressField, addressFilter, renderAddress);
  filtered(accountField, accountFilter, () => { pairLocked = false; renderPairForm(); });
  // The sixth digit pairs at once: the code is the only thing left to decide. Pair stays for a code that was pasted early.
  let codeDigits = 0;
  filtered(codeField, codeFilter, () => {
    pairLocked = false;
    renderPairForm();
    const typed = digitsOf(codeField.value).length;
    const completed = typed === 6 && codeDigits < 6;
    codeDigits = typed;
    if (completed && !pairButton.disabled) void submitPair();
  });

  // ---- Pair a device: this device shows a code for ten minutes ----
  const pairWindow = document.getElementById("pair-device-window")!;
  const pairBody = document.getElementById("pair-device-body")!;
  const pairClose = document.getElementById("pair-device-close") as HTMLButtonElement;
  type Stage = "setup" | "open" | "done";
  let stage: Stage = "setup";
  let shown: { code: string; account: string; expires: number } | undefined;
  let baseline = new Set<string>();
  let outcomeName: string | undefined;
  let opening = false;
  let openFailed = false;
  let reach: ProxyNetwork | undefined;
  /** What the new device may do: a level, which starts as the app offers it, and the screen, which starts off. */
  const grant: { level: AccessLevel | undefined; screen: boolean } = { level: undefined, screen: false };
  const pairingLevel = (): AccessLevel => grant.level ?? overview?.thisDevice.pairingLevel ?? { kind: "paired" };

  const levelHint = h("p", { class: "setting-note pair-permission-hint", id: "pair-permission-level" });
  /** Sends a change of the choices to the open window. The code and its time stay. */
  function applyGrant(): void {
    void desktop.setPairingPermissions({ level: pairingLevel(), screen: grant.screen }).catch(error => host.fail(error));
  }
  /** The list that Custom brings back in the pairing window: the last one chosen there, or the one the app offers. */
  let pairCustom: CapabilityId[] | undefined;
  const offeredCustom = (): CapabilityId[] => {
    const offered = overview?.thisDevice.pairingLevel;
    return offered?.kind === "custom" ? offered.capabilities : [];
  };
  const pairLevel = levelChoice(t, (kind, from) => {
    if (kind !== "custom") {
      grant.level = { kind };
      renderPairLevel();
      applyGrant();
      return;
    }
    const current = pairingLevel();
    const list = current.kind === "custom" ? current.capabilities : pairCustom ?? offeredCustom();
    const choose = (capabilities: CapabilityId[]): void => {
      pairCustom = capabilities;
      grant.level = { kind: "custom", capabilities };
      renderPairLevel();
      applyGrant();
    };
    if (current.kind !== "custom") choose(list);
    capabilityWindow.open(t("pairNewDevice"), registry(), list, from, choose);
  });
  // In the pairing window each option is as wide as its words, so the long Custom keeps one line.
  pairLevel.group.setAttribute("data-fit", "");
  pairLevel.group.setAttribute("aria-describedby", levelHint.id);
  const levelRow = h("div", { class: "pair-permission pair-level" },
    // The choice takes its own line under its label, so its three words keep their room in the narrow window.
    h("div", { class: "setting-row" }, icon("shield"), bind(h("span", { class: "setting-label" }), "levelLabel")),
    pairLevel.group, levelHint);
  function renderPairLevel(): void {
    const level = pairingLevel();
    pairLevel.show(level, registry().length, pairCustom ?? offeredCustom());
    setText(levelHint, t(levels.find(item => item.kind === level.kind)!.hint));
  }

  function permissionSwitch(iconName: string, label: Message, hint: Message) {
    const input = h("input", { type: "checkbox", switch: true, role: "switch" });
    input.checked = grant.screen;
    input.addEventListener("change", () => {
      grant.screen = input.checked;
      applyGrant();
    });
    const row = overlayRow(iconName, label, "label", h("span", { class: "switch" }, input, h("span", { "aria-hidden": "true" })));
    // The sentence sits under the switch, so the choice is made with it in view.
    const sentence = bind(h("p", { class: "setting-note pair-permission-hint" }), hint);
    input.setAttribute("aria-describedby", "pair-permission-screen");
    sentence.id = "pair-permission-screen";
    return { root: h("div", { class: "pair-permission" }, row.root, sentence), input };
  }
  const screenSwitch = permissionSwitch("monitor", "permScreen", "permScreenHint");
  const openLabel = h("span");
  const openButton = h("button", { type: "button", class: "access-action" }, icon("lock-keyhole-open"), openLabel);
  const openError = note(true);
  // Allow control opens the window at once. While it opens, this step is a loader in the middle of the window; when
  // it could not open, it says so with a way to try again.
  const loader = h("div", { class: "pair-loader", role: "status" },
    h("span", { class: "pair-loader-spin", "aria-hidden": "true" }, icon("loader-circle")), bind(h("p", { class: "setting-note" }), "pairOpening"),
    bind(h("p", { class: "setting-note pair-wait" }), "pairOpenWait"));
  const retry = h("div", { class: "pair-retry" }, openError.root, h("div", { class: "guide-actions" }, openButton));
  const setupStage = h("div", { class: "pair-step pair-setup" }, loader, retry);
  // The choices start at the safe default and can change while the code waits. The device that pairs gets the last one.
  const choices = h("div", { class: "pair-step" },
    h("div", { class: "device-subhead" }, bind(h("h3"), "pairPermissionsTitle")),
    levelRow, screenSwitch.root,
    bind(h("p", { class: "setting-note pair-hint" }), "pairShellNever"));

  const codeText = h("output", { class: "pair-code" });
  const codeHidden = bind(h("p", { class: "setting-note" }), "pairCodeHidden");
  const accountText = h("dd");
  const reachText = h("dd", { class: "pair-reach" });
  const timeText = h("span", { class: "pair-time" });
  const attemptsText = h("dd");
  const closeLabel = h("span");
  const closePairingButton = h("button", { type: "button", class: "access-action" }, icon("hand"), closeLabel);
  const fact = (label: Message, ...value: Child[]) => [bind(h("dt"), label), ...value];
  const openStage = h("div", { class: "pair-step" },
    h("div", { class: "pair-code-box" },
      bind(h("p", { class: "setting-note" }), "pairCodeLabel"), codeText, codeHidden,
      bind(h("p", { class: "setting-note" }), "pairCodeCopyHint")),
    h("dl", { class: "pair-facts" },
      ...fact("pairAccountLabel", accountText), ...fact("pairReachLabel", reachText),
      ...fact("pairTimeLeft", h("dd", {}, timeText)), ...fact("pairAttemptsLeft", attemptsText)),
    choices);
  // Close pairing sits in the title bar of the window, so it never needs a scroll.
  closePairingButton.classList.add("header-action");
  pairClose.before(closePairingButton);

  const doneButton = h("button", { type: "button", class: "access-action" }, icon("check"), bind(h("span"), "pairDone"));
  // A pairing that worked shows the two devices connect and closes by itself. One that ended without a device stays.
  const pairResult = resultPanel({ visual: connectVisual(), actions: [doneButton], closeAfter: RESULT_CLOSE, close: () => pairOverlay.close() });
  /** The outcome the result shows now, so a new render does not play it again. */
  let resultShown: string | undefined;
  const doneStage = h("div", { class: "pair-step pair-result" }, pairResult.root);
  pairBody.append(setupStage, openStage, doneStage);

  /** Puts the choices back at the safe default, for the next window. */
  function resetGrant(): void {
    Object.assign(grant, { level: undefined, screen: false });
    screenSwitch.input.checked = false;
  }

  const pairOverlay = mountWindow(pairWindow, pairClose, { onClose: () => {
    pairResult.stop();
    resultShown = undefined;
    stage = "setup";
    outcomeName = undefined;
    openFailed = false;
    // A window that stays open keeps what the person chose for it.
    if (overview?.thisDevice.pairing.open !== true) resetGrant();
    renderPairWindow();
  } });

  function ids(): Set<string> {
    return new Set((overview?.thisDevice.controllers ?? []).map(({ id }) => id));
  }

  function stageNode(): HTMLElement {
    return stage === "setup" ? setupStage : stage === "open" ? openStage : doneStage;
  }

  /** Shows the stage at once, before the window opens, so it never fades from the stage it closed on. */
  function placeStage(): void {
    for (const node of [setupStage, openStage, doneStage]) node.hidden = node !== stageNode();
    closePairingButton.hidden = stage !== "open";
  }

  function renderPairWindow(): void {
    renderPairLevel();
    const state = overview?.thisDevice.pairing;
    if (state) {
      // While it opens, the loader keeps its least time; `startPairing` moves on to the code.
      if (stage === "setup" && state.open && pairOverlay.isOpen() && !opening) stage = "open";
      if (stage === "open" && !state.open && !opening) {
        // The window ended: its time ran out, the code was entered, or the attempts ran out.
        const added = (overview?.thisDevice.controllers ?? []).filter(({ id }) => !baseline.has(id));
        outcomeName = added.length ? added[added.length - 1].name : undefined;
        stage = "done";
      }
    }
    only([setupStage, openStage, doneStage], [stageNode()]);
    setText(openLabel, t("pairTryAgain"));
    only([loader, retry], [openFailed && !opening ? retry : loader]);
    openError.set(openFailed ? t("pairOpenFailed") : "");
    setHidden(closePairingButton, stage !== "open");
    setText(closeLabel, t("pairClosePairing"));
    if (state && stage === "open") {
      const current = shown && shown.expires === state.expires ? shown : undefined;
      setText(codeText, current ? codeFilter(current.code) : "");
      only([codeText, codeHidden], [current ? codeText : codeHidden]);
      setText(accountText, current?.account ?? overview?.thisDevice.account ?? "—");
      const names = [reach?.hostname, ...(reach?.addresses ?? [])].filter((name): name is string => Boolean(name));
      reachText.replaceChildren(...(names.length ? names.map(name => h("span", {}, name)) : [h("span", {}, "—")]));
      setText(timeText, formatSession((state.expires ?? 0) - seconds()));
      setText(attemptsText, String(state.attemptsLeft));
    }
    const outcome = stage !== "done" ? undefined : outcomeName === undefined ? t("pairEnded") : fill(t("pairPaired"), { name: outcomeName });
    if (outcome !== resultShown) {
      resultShown = outcome;
      if (outcome !== undefined) pairResult.show(outcome, outcomeName !== undefined);
    }
    settleIcons();
  }

  /** Pair opens the window at once with the safe default. The person changes the choices beside the code. */
  function openPairWindow(trigger: HTMLElement): void {
    const already = overview?.thisDevice.pairing.open === true;
    stage = already ? "open" : "setup";
    baseline = ids();
    openFailed = false;
    reach = undefined;
    void desktop.getProxyNetwork().then(network => {
      reach = network;
      renderPairWindow();
    }, () => undefined);
    placeStage();
    renderPairWindow();
    pairOverlay.open(trigger, stage === "open" ? closePairingButton : pairClose);
    syncTicker();
    if (!already) void startPairing();
  }

  async function startPairing(): Promise<void> {
    if (opening) return;
    opening = true;
    openFailed = false;
    baseline = ids();
    resetGrant();
    renderPairWindow();
    // The loader shows at least `MIN_LOADING`, so a fast answer does not flash it.
    const [answer] = await Promise.allSettled([
      desktop.openPairing({ level: pairingLevel(), screen: grant.screen }),
      new Promise(resolve => window.setTimeout(resolve, MIN_LOADING)),
    ]);
    if (answer.status === "fulfilled") {
      shown = answer.value;
      stage = "open";
    } else {
      openFailed = true;
    }
    await refresh();
    opening = false;
    renderPairWindow();
    if (stage === "open") closePairingButton.focus();
  }

  async function stopPairing(): Promise<void> {
    try {
      await desktop.closePairing();
    } catch (error) {
      host.fail(error);
    }
    outcomeName = undefined;
    stage = "done";
    await refresh();
    renderPairWindow();
    doneButton.focus();
  }

  openButton.addEventListener("click", () => { void startPairing(); });
  closePairingButton.addEventListener("click", () => { void stopPairing(); });
  doneButton.addEventListener("click", () => pairOverlay.close());

  /** While a pairing window is open, the view asks the app once a second, so the countdown and the outcome stay true. */
  let ticker: number | undefined;
  function syncTicker(): void {
    const visible = !deviceList.closest("[hidden]");
    const needed = visible && (pairOverlay.isOpen() || overview?.thisDevice.pairing.open === true);
    if (needed && ticker === undefined) {
      ticker = window.setInterval(() => {
        if (deviceList.closest("[hidden]")) syncTicker();
        else void refresh();
      }, 1000);
    } else if (!needed && ticker !== undefined) {
      window.clearInterval(ticker);
      ticker = undefined;
    }
  }

  /** Puts the words of the windows in the language of the interface. */
  function retranslate(): void {
    words.retranslate();
    renderFound();
    renderAddress();
    renderPairForm();
    renderPairWindow();
    windows.retranslate();
    shells.retranslate();
    capabilityWindow.retranslate();
    fileGrants.retranslate();
    explorer.retranslate();
  }

  /** Leaving the view drops what waits for a second click, closes the windows, and drops what was typed in them. */
  function reset(): void {
    const cleared = [...searches].map(clear => clear()).includes(true);
    offerScreen = false;
    const wasConfirming = confirming !== undefined;
    appsDialog.close(false);
    guide.close(false);
    addOverlay.close(false);
    pairOverlay.close(false);
    windows.closeAll();
    shells.closeAll();
    capabilityWindow.closeAll();
    fileGrants.closeAll();

    explorer.closeAll();
    syncTicker();
    watchTools();
    watchApps();
    watchActions();
    watchSessions();
    watchLog();
    watchReach();
    watchShares();
    confirming = undefined;
    if (cleared || wasConfirming) render();
  }

  /** The tools of a device as the Devices view lists them, from the statuses that it sent. Tools it cannot run are left out. */
  function listTools(statuses: Statuses): RemoteTool[] {
    return tools.filter(({ id }) => statuses[id]?.supported).map(({ id }) => ({ id, running: statuses[id].mode !== "off" }));
  }

  /** Reads the tools of one device. A device that has a read in progress is skipped, so a slow link never piles requests up. */
  async function readTools(id: string): Promise<void> {
    if (polling.has(id)) return;
    polling.add(id);
    try {
      const entry = live.get(id);
      const found = listTools(await desktop.remoteStatuses(id));
      live.set(id, { ...entry, tools: found, error: undefined });
    } catch (error) {
      live.set(id, { ...live.get(id), error: typeof error === "string" ? error : "remoteFailed" });
    } finally {
      polling.delete(id);
    }
    render();
  }

  /** Reads what a device allows and whether its shell is on. A device that has a read in progress is skipped. */
  async function readSession(id: string): Promise<void> {
    if (readingSessions.has(id)) return;
    readingSessions.add(id);
    try {
      const session = await desktop.remoteSession(id);
      live.set(id, { ...live.get(id), permissions: session.permissions, shell: session.shell });
    } catch {
      // The tools and the tabs say that the link failed. The last answer stays.
    } finally {
      readingSessions.delete(id);
    }
    render();
  }

  /** Reads whether Screen Sharing is on at a device. A device that did not allow Control is not asked. */
  async function readScreen(id: string): Promise<void> {
    if (readingScreens.has(id)) return;
    const denied = refusal("getScreenSharing", undefined, live.get(id)?.permissions);
    if (denied) {
      if (live.get(id)?.screenError !== denied) live.set(id, { ...live.get(id), screen: undefined, screenError: denied });
      render();
      return;
    }
    readingScreens.add(id);
    try {
      live.set(id, { ...live.get(id), screen: await desktop.remoteScreenSharing(id), screenError: undefined });
    } catch (error) {
      live.set(id, { ...live.get(id), screenError: typeof error === "string" ? error : "remoteFailed" });
    } finally {
      readingScreens.delete(id);
    }
    render();
  }

  /** Reads what a device shares with this one. Any paired device may ask. */
  async function readFiles(id: string): Promise<void> {
    if (readingFiles.has(id)) return;
    readingFiles.add(id);
    try {
      live.set(id, { ...live.get(id), files: await desktop.remoteFileShare(id), filesError: undefined });
    } catch (error) {
      live.set(id, { ...live.get(id), filesError: typeof error === "string" ? error : "remoteFailed" });
    } finally {
      readingFiles.delete(id);
    }
    render();
  }

  /**
   * The devices whose session, screen, and files are read while the view shows: every one that answers, open or closed,
   * because the Screen and Files buttons of each row show whether they open.
   */
  function watchedSessionDevices(): RemoteDevice[] {
    if (deviceList.closest("[hidden]") || !overview) return [];
    return overview.devices.filter(device => device.online !== false);
  }

  /** Starts or stops the reading of sessions. It reads at once when it starts, and when `now` says so. */
  function watchSessions(now = false): void {
    const wanted = watchedSessionDevices();
    if (wanted.length === 0) {
      if (sessionTicker !== undefined) window.clearInterval(sessionTicker);
      sessionTicker = undefined;
      return;
    }
    const starting = sessionTicker === undefined;
    sessionTicker ??= window.setInterval(() => {
      const current = watchedSessionDevices();
      if (current.length === 0) watchSessions();
      else for (const device of current) void readSession(device.id).then(() => readScreen(device.id)).then(() => readFiles(device.id));
    }, sessionPoll);
    if (starting || now) for (const device of wanted) void readSession(device.id).then(() => readScreen(device.id)).then(() => readFiles(device.id));
  }

  /** The devices whose tools the tab bar shows now: the view and the device row are open. Every tab says something in its title. */
  function watchedDevices(): RemoteDevice[] {
    return watchedSessionDevices().filter(device => isOpen(`r:${device.id}`));
  }

  /** Starts or stops the reading of tools. It reads at once when it starts, and when `now` says so. */
  function watchTools(now = false): void {
    const wanted = watchedDevices();
    if (wanted.length === 0) {
      if (toolTicker !== undefined) window.clearInterval(toolTicker);
      toolTicker = undefined;
      return;
    }
    const starting = toolTicker === undefined;
    toolTicker ??= window.setInterval(() => {
      const current = watchedDevices();
      if (current.length === 0) watchTools();
      else for (const device of current) void readTools(device.id);
    }, toolPoll);
    if (starting || now) for (const device of wanted) void readTools(device.id);
  }

  /** Turns a tool of another device on or off. The device decides, and a refusal is shown in the section. */
  async function changeTool(device: { id: string }, tool: RemoteTool): Promise<void> {
    try {
      const found = listTools(await desktop.remoteSetToolActive(device.id, tool.id, !tool.running));
      live.set(device.id, { ...live.get(device.id), tools: found, error: undefined });
    } catch (error) {
      if (isRefusal(error) || isLinkError(error)) live.set(device.id, { ...live.get(device.id), error });
      else host.fail(error);
    }
    render();
  }

  /** Why a tool of another device cannot be turned on or off from here, in the words of the interface. */
  function toolReason(tool: RemoteTool, name: string, entry: ReturnType<typeof live.get>): string | undefined {
    if (entry?.error && isLinkError(entry.error)) return t("remoteLost");
    const reason = refusal("setToolActive", { tool: tool.id, active: !tool.running }, entry?.permissions);
    return reason && fill(t(reason), { name });
  }

  function toolRow(device: { id: string; name: string }, tool: RemoteTool): Row<RemoteTool> {
    const definition = tools.find(({ id }) => id === tool.id)!;
    const name = t(definition.title);
    const status = h("span", { class: "status" });
    const power = h("button", {
      type: "button", class: "power catalog-power", role: "switch", "aria-label": name, "aria-checked": "false",
    }, icon("power"));
    const tip = h("span", { class: "tip" }, power);
    const root = h("div", { class: "device-row" },
      h("span", { class: "tool-name" }, icon(definition.icon), h("strong", {}, name)), status, tip);
    root.querySelector(".tool-name > i")!.classList.add("tool-icon");
    let latest = tool;
    power.addEventListener("click", () => void changeTool(device, latest));
    return {
      root,
      update(current) {
        latest = current;
        status.dataset.mode = current.running ? "manual" : "off";
        fadeText(status, t(current.running ? "manual" : "off"));
        setAttribute(power, "aria-checked", String(current.running));
        const reason = toolReason(current, device.name, live.get(device.id));
        if (power.disabled !== (reason !== undefined)) power.disabled = reason !== undefined;
        setTip(tip, reason ?? fill(t(current.running ? "toolPowerOff" : "toolPowerOn"), { tool: name }));
      },
    };
  }

  function appsOf(id: string): AppsState {
    let state = appsStates.get(id);
    if (!state) {
      state = { opening: new Set() };
      appsStates.set(id, state);
    }
    return state;
  }

  /** Reads the applications of one device. A device that has a read in progress is skipped. */
  async function readApps(id: string): Promise<void> {
    if (readingApps.has(id)) return;
    readingApps.add(id);
    const state = appsOf(id);
    try {
      // The device's own answer says whether it allowed applications, so a refused request is not sent again and again.
      if (state.permitted !== true) state.permitted = (await desktop.remoteSession(id)).permissions.applications === true;
      if (state.permitted) {
        state.apps = await desktop.remoteApplications(id);
        state.error = undefined;
      } else {
        state.apps = undefined;
        state.error = undefined;
      }
    } catch (error) {
      if (error === "notPermitted") {
        state.permitted = false;
        state.apps = undefined;
        state.error = undefined;
      } else {
        state.error = typeof error === "string" ? error : "remoteFailed";
      }
    } finally {
      readingApps.delete(id);
    }
    render();
  }

  /** The devices whose applications the user can see now: the device is open, or the window of the list is. */
  function watchedAppDevices(): RemoteDevice[] {
    if (!overview) return [];
    const viewing = !deviceList.closest("[hidden]");
    return overview.devices.filter(device => device.online !== false && (device.id === appsDevice
      || (viewing && isOpen(`r:${device.id}`))));
  }

  /** Starts or stops the reading of applications. It reads at once when it starts, and when `now` says so. */
  function watchApps(now = false): void {
    const wanted = watchedAppDevices();
    if (wanted.length === 0) {
      if (appTicker !== undefined) window.clearInterval(appTicker);
      appTicker = undefined;
      return;
    }
    const starting = appTicker === undefined;
    appTicker ??= window.setInterval(() => {
      const current = watchedAppDevices();
      if (current.length === 0) watchApps();
      else for (const device of current) void readApps(device.id);
    }, appPoll);
    if (starting || now) for (const device of wanted) void readApps(device.id);
  }

  function actionsOf(id: string): ActionsState {
    let state = actionStates.get(id);
    if (!state) {
      state = {};
      actionStates.set(id, state);
    }
    return state;
  }

  /** Reads the actions of this device. */
  async function readLocalActions(): Promise<void> {
    try {
      localActions = await desktop.listActions();
      localActionsError = undefined;
    } catch (error) {
      localActionsError = typeof error === "string" ? error : "actionsUnavailable";
    }
    render();
  }

  /** Reads the actions of one device. A device that has a read in progress is skipped. */
  async function readActions(id: string): Promise<void> {
    if (readingActions.has(id)) return;
    readingActions.add(id);
    const state = actionsOf(id);
    try {
      // The device's own answer says whether it allowed actions, so a refused request is not sent again and again.
      if (state.permitted !== true) state.permitted = (await desktop.remoteSession(id)).permissions.actions === true;
      if (state.permitted) {
        state.actions = await desktop.remoteListActions(id);
        state.error = undefined;
      } else {
        state.actions = undefined;
        state.error = undefined;
      }
    } catch (error) {
      if (error === "notPermitted") {
        state.permitted = false;
        state.actions = undefined;
        state.error = undefined;
      } else {
        state.error = typeof error === "string" ? error : "remoteFailed";
      }
    } finally {
      readingActions.delete(id);
    }
    render();
  }

  /** The devices whose actions the user can see now: the view and the device row are open. */
  function watchedActionDevices(): RemoteDevice[] {
    return watchedSessionDevices();
  }

  /** Starts or stops the reading of actions. It reads at once when it starts, and when `now` says so. */
  function watchActions(now = false): void {
    const viewing = !deviceList.closest("[hidden]") && overview !== undefined;
    const own = viewing && isOpen("this", true);
    const wanted = watchedActionDevices();
    if (!own && wanted.length === 0) {
      if (actionTicker !== undefined) window.clearInterval(actionTicker);
      actionTicker = undefined;
      return;
    }
    const read = (): void => {
      if (!deviceList.closest("[hidden]") && isOpen("this", true)) void readLocalActions();
      for (const device of watchedActionDevices()) void readActions(device.id);
    };
    const starting = actionTicker === undefined;
    actionTicker ??= window.setInterval(() => {
      if (deviceList.closest("[hidden]")) watchActions();
      else read();
    }, actionPoll);
    if (starting || now) read();
  }

  /** Reads again what a change may have touched: this device, and the devices whose actions are shown. */
  async function refreshActions(): Promise<void> {
    await Promise.all([readLocalActions(), ...watchedActionDevices().map(device => readActions(device.id))]);
  }

  /** Asks the app whether a device answers right now, and shows the answer. A check that fails leaves the last answer. */
  async function checkReach(id: string): Promise<boolean | undefined> {
    reaching.add(id);
    try {
      // The answer says whether the device can be used: it answers, and it lets this Mac in. A change reads the list
      // again, which says why, so a device that removed this Mac or turned its remote access off says so at once.
      const online = await desktop.checkDevice(id);
      const device = overview?.devices.find(item => item.id === id);
      if (device && (device.online === true && !device.refusal) !== online) void refresh();
      return online;
    } catch {
      return undefined;
    } finally {
      reaching.delete(id);
    }
  }

  function watchingReach(): boolean {
    return !deviceList.closest("[hidden]") && (overview?.devices.length ?? 0) > 0;
  }

  /** Checks every paired device that has no check in progress, so a slow one never piles checks up. */
  function checkAll(): void {
    if (!watchingReach()) return;
    for (const device of overview!.devices) if (!reaching.has(device.id)) void checkReach(device.id);
  }

  /** Starts or stops the checks of reachability. They run while the view shows, and at once when it starts or `now` says so. */
  function watchReach(now = false): void {
    if (!watchingReach()) {
      if (reachTicker !== undefined) window.clearInterval(reachTicker);
      reachTicker = undefined;
      return;
    }
    const starting = reachTicker === undefined;
    reachTicker ??= window.setInterval(() => {
      if (watchingReach()) checkAll();
      else watchReach();
    }, reachPoll);
    if (starting || now) checkAll();
  }

  window.addEventListener("focus", () => watchReach(true));

  /** The Refresh button: checks the device now and reads its session, tools, applications, and actions again. */
  async function refreshDevice(device: RemoteDevice): Promise<void> {
    if (refreshing.has(device.id)) return;
    refreshing.add(device.id);
    render();
    const shown = new Promise(resolve => window.setTimeout(resolve, reducedMotion.matches ? 0 : refreshShown));
    const online = await checkReach(device.id);
    if (online !== false) {
      await Promise.all([
        readSession(device.id), readTools(device.id), readApps(device.id), readActions(device.id),
        // Asks the mailbox too, so a mailbox turned on there shows here at once.
        desktop.mailboxCheck({ device: device.id }).catch(() => {}),
      ]);
      void readMailboxes();
    }
    await shown;
    refreshing.delete(device.id);
    render();
  }

  /** The icons that were found, by device, application, and version. They are addresses in the asset protocol. */
  const iconSources = new Map<string, string>();
  const iconJobs: (() => Promise<void>)[] = [];
  const iconLoaders = new WeakMap<Element, () => void>();
  let iconsLoading = 0;
  // An icon is asked for only when its row shows, so a list of hundreds loads a screenful.
  const iconWatcher = new IntersectionObserver(entries => {
    for (const entry of entries) {
      const load = iconLoaders.get(entry.target);
      if (!load || !entry.isIntersecting || entry.intersectionRect.height === 0) continue;
      iconLoaders.delete(entry.target);
      iconWatcher.unobserve(entry.target);
      load();
    }
  }, { rootMargin: "60px 0px" });

  function pumpIcons(): void {
    while (iconsLoading < 2 && iconJobs.length > 0) {
      iconsLoading++;
      void iconJobs.shift()!().finally(() => {
        iconsLoading--;
        pumpIcons();
      });
    }
  }

  /** The icon of an application. The generic icon stays while the real one loads, and when it cannot. */
  function appIcon(deviceId: string, app: RemoteApp): HTMLElement {
    const root = h("span", { class: "app-icon", "data-loading": true }, icon("app-window"));
    const key = `${deviceId}/${app.bundleId}/${app.version}`;
    const show = (src: string): void => {
      const image = h("img", { src, alt: "", width: "26", height: "26", draggable: "false" });
      image.addEventListener("error", () => {
        iconSources.delete(key);
        root.replaceChildren(icon("app-window"));
        host.refreshIcons();
      });
      root.replaceChildren(image);
    };
    iconLoaders.set(root, () => {
      const known = iconSources.get(key);
      if (known) {
        root.removeAttribute("data-loading");
        show(known);
        return;
      }
      iconJobs.push(async () => {
        try {
          const src = await desktop.remoteAppIcon(deviceId, app.bundleId, app.version);
          if (src) {
            iconSources.set(key, src);
            show(src);
          }
        } catch {
          // The generic icon stays.
        } finally {
          root.removeAttribute("data-loading");
        }
      });
      pumpIcons();
    });
    iconWatcher.observe(root);
    return root;
  }

  /** The round button that opens an application. It turns into a spinner while the device opens it. */
  function appOpenButton() {
    const button = h("button", { type: "button", class: "round-button" },
      h("span", { class: "play-idle" }, icon("play")), h("span", { class: "play-busy" }, icon("refresh-cw")));
    const root = h("span", { class: "tip" }, button);
    return {
      root,
      button,
      set(label: string, tip: string, busy: boolean): void {
        setAttribute(button, "aria-label", label);
        setTip(root, tip);
        setAttribute(button, "aria-busy", String(busy));
      },
    };
  }

  function paintApp(state: HTMLElement, open: ReturnType<typeof appOpenButton>, app: RemoteApp, busy: boolean): void {
    state.toggleAttribute("data-on", app.open);
    fadeText(state, t(app.open ? "stateOpen" : "stateClosed"));
    open.set(`${t("open")} ${app.name}`, busy ? t("appsOpening") : t("open"), busy);
  }

  /** Notes the time an application was opened from here, so the tab lists the ones used last. Only the newest few are kept. */
  function rememberApp(deviceId: string, bundleId: string): void {
    const kept = Object.entries({ ...recentApps[deviceId], [bundleId]: Date.now() })
      .sort(([, a], [, b]) => b - a).slice(0, recentLimit);
    recentApps = { ...recentApps, [deviceId]: Object.fromEntries(kept) };
    persist();
  }

  /** Asks the device to open an application, shows progress on its button, and reads the list again a moment later. */
  async function openApp(deviceId: string, app: RemoteApp): Promise<void> {
    const state = appsOf(deviceId);
    if (state.opening.has(app.bundleId)) return;
    state.opening.add(app.bundleId);
    render();
    try {
      await desktop.remoteOpenApplication(deviceId, app.bundleId);
      rememberApp(deviceId, app.bundleId);
      await new Promise(resolve => window.setTimeout(resolve, openSettle));
    } catch (error) {
      if (error === "notPermitted") {
        state.permitted = false;
        state.apps = undefined;
      } else {
        host.fail(error);
      }
    } finally {
      state.opening.delete(app.bundleId);
    }
    render();
    void readApps(deviceId);
  }

  function appRow(device: { id: string }): (app: AppItem) => Row<AppItem> {
    return app => {
      const state = h("span", { class: "device-state" });
      const open = appOpenButton();
      const root = h("div", { class: "device-row" },
        appIcon(device.id, app), h("div", { class: "device-row-text" }, oneLine(h("strong", {}, app.name))), state, open.root);
      let latest = app;
      open.button.addEventListener("click", () => void openApp(device.id, latest));
      return {
        root,
        update(current) {
          latest = current;
          paintApp(state, open, current, appsOf(device.id).opening.has(current.bundleId));
        },
      };
    };
  }

  /** The rows of the Applications tab: the pinned applications, then the ones used or opened last, up to the row limit. */
  function shownApps(device: RemoteDevice, listed: readonly RemoteApp[]): AppItem[] {
    const used = recentApps[device.id] ?? {};
    const byId = new Map(listed.map(app => [app.bundleId, app]));
    const pinned = device.apps.pinned.flatMap(id => byId.has(id) ? [byId.get(id)!] : []);
    const taken = new Set(pinned.map(app => app.bundleId));
    // Opened from here comes first, newest first. The apps that the device says are open follow in its own order.
    // The id comes from the other device, so only an own key counts.
    const recent = listed.filter(app => !taken.has(app.bundleId) && Object.prototype.hasOwnProperty.call(used, app.bundleId))
      .sort((a, b) => used[b.bundleId] - used[a.bundleId]);
    for (const app of recent) taken.add(app.bundleId);
    const open = listed.filter(app => !taken.has(app.bundleId) && app.open);
    return [...pinned, ...recent, ...open].slice(0, appRows).map(app => ({ ...app, id: app.bundleId }));
  }

  function moreApps(onClick: (button: HTMLElement) => void) {
    const label = h("span", {});
    const button = h("button", { type: "button", class: "device-more", "aria-haspopup": "dialog" }, label, icon("chevron-right"));
    button.addEventListener("click", () => onClick(button));
    const root = collapse(button).root;
    return {
      root,
      update(count: number): void {
        setText(label, fill(t("moreApps"), { count }));
        setCollapse(root, count > 0);
      },
    };
  }

  /** Saves the pins at once in the view, and on disk after. A failed save shows its notice and reads the device list again. */
  function togglePin(id: string, bundleId: string): void {
    const device = overview?.devices.find(item => item.id === id);
    if (!device) return;
    const current = device.apps.pinned;
    const next = current.includes(bundleId) ? current.filter(item => item !== bundleId) : [...current, bundleId];
    if (next.length > pinLimit) return;
    device.apps.pinned = next;
    render();
    void desktop.setPinnedApps(id, next).catch(error => {
      host.fail(error);
      void refresh();
    });
  }

  type WindowRow = { root: HTMLElement; search: string; update(app: RemoteApp, pinned: boolean, full: boolean, busy: boolean): void };

  function windowRow(device: { id: string }, app: RemoteApp): WindowRow {
    const state = h("span", { class: "device-state" });
    const open = appOpenButton();
    const pin = h("button", { type: "button", class: "icon-button outlined pin-button" }, icon("pin"));
    const pinTip = h("span", { class: "tip" }, pin);
    const root = h("li", { class: "apps-row" },
      appIcon(device.id, app), h("div", { class: "device-row-text" }, oneLine(h("strong", {}, app.name))), state, pinTip, open.root);
    let latest = app;
    open.button.addEventListener("click", () => void openApp(device.id, latest));
    pin.addEventListener("click", () => togglePin(device.id, app.bundleId));
    return {
      root,
      search: app.name.toLocaleLowerCase(),
      update(current, pinned, full, busy) {
        latest = current;
        paintApp(state, open, current, busy);
        const blocked = full && !pinned;
        const label = fill(t(pinned ? "unpinApp" : "pinApp"), { app: current.name });
        setAttribute(pin, "aria-pressed", String(pinned));
        setAttribute(pin, "aria-label", label);
        setTip(pinTip, blocked ? t("pinFull") : label);
        if (pin.disabled !== blocked) pin.disabled = blocked;
      },
    };
  }

  /** Shows the rows that match what is typed, and says why there are none when there are none. */
  function filterApps(name: string): void {
    const query = appsSearch.value.trim().toLocaleLowerCase();
    const state = appsDevice ? appsOf(appsDevice) : undefined;
    let shown = 0;
    for (const row of appsRows.values()) {
      const match = query === "" || row.search.includes(query);
      if (row.root.hidden === match) row.root.hidden = !match;
      if (match) shown++;
    }
    setText(appsCount, fill(t("appsCount"), { count: shown }));
    let message = "";
    if (state?.permitted === false) message = fill(t("appsNotAllowed"), { name });
    else if (appsRows.size === 0) message = state?.error ? t(isLinkError(state.error) ? "remoteLost" : "appsUnavailable") : t("appsLoading");
    else if (shown === 0) message = t("appsEmpty");
    if (message) fadeText(appsNote, message);
    setHidden(appsNote, message === "");
  }

  /** The window of every application of a device. Its rows are kept and updated in place, and rebuilt only when the list or the language changes. */
  function renderAppsWindow(): void {
    if (!appsDialog.isOpen() || !appsDevice || !overview) return;
    const device = overview.devices.find(item => item.id === appsDevice);
    if (!device) {
      appsDialog.close(false);
      return;
    }
    const state = appsOf(device.id);
    const apps = state.apps ?? [];
    const signature = JSON.stringify([host.language(), device.id, apps.map(app => [app.bundleId, app.name, app.version])]);
    if (signature !== appsSignature) {
      appsSignature = signature;
      appsRows = new Map(apps.map(app => [app.bundleId, windowRow(device, app)]));
      appsList.replaceChildren(...[...appsRows.values()].map(row => row.root), appsNote);
      host.refreshIcons();
    }
    const pinned = new Set(device.apps.pinned);
    for (const app of apps) {
      appsRows.get(app.bundleId)?.update(app, pinned.has(app.bundleId), pinned.size >= pinLimit, state.opening.has(app.bundleId));
    }
    filterApps(device.name);
  }

  const appsDialog = mountWindow(appsWindow, appsClose, { onClose: () => {
    appsDevice = undefined;
    watchApps();
  } });
  function openApps(device: RemoteDevice, trigger: HTMLElement): void {
    appsDevice = device.id;
    appsSearch.value = "";
    appsSignature = "";
    appsDialog.open(trigger);
    renderAppsWindow();
    watchApps(true);
    appsSearch.focus();
  }
  appsSearch.addEventListener("input", () => {
    const device = overview?.devices.find(item => item.id === appsDevice);
    if (device) filterApps(device.name);
  });
  bind(appsSearch, "appsSearch", "placeholder");
  bind(appsSearch, "appsSearch", "aria-label");

  /** What is kept back, with nothing said for what is shared, so an equal choice compares equal. */
  function cleanShare(share: HubShare): HubShare {
    const clean: HubShare = {};
    if (share.noPassThrough) clean.noPassThrough = true;
    if (share.noProviders?.length) clean.noProviders = [...share.noProviders];
    if (share.noBridged?.length) clean.noBridged = [...share.noBridged];
    return clean;
  }

  /** How many choices are kept back from a device. A server that is gone, here or on the device it is bridged from, counts no more. */
  function keptBack(device: RemoteDevice): number {
    const { share } = device;
    const servers = (share.noProviders ?? []).filter(id => providerServers.some(server => server.id === id)).length;
    const bridged = (share.noBridged ?? []).filter(name => device.shareBridged?.some(choice => choice.name === name)).length;
    return (share.noPassThrough ? 1 : 0) + servers + bridged;
  }

  /**
   * Saves what this Mac keeps back from a device. The row shows the change at once, and a failure puts it back and says
   * why. Keeping something back ends its connections there at once.
   */
  async function saveShare(id: string, next: HubShare): Promise<void> {
    const device = overview?.devices.find(item => item.id === id);
    if (!device) return;
    const share = cleanShare(next);
    if (JSON.stringify(cleanShare(device.share)) === JSON.stringify(share)) {
      render();
      return;
    }
    const before = device.share;
    device.share = share;
    savingShares.set(id, (savingShares.get(id) ?? 0) + 1);
    render();
    try {
      await desktop.setHubShare(id, share);
    } catch (error) {
      const current = overview?.devices.find(item => item.id === id);
      if (current) current.share = before;
      host.fail(error);
    }
    const left = (savingShares.get(id) ?? 1) - 1;
    if (left > 0) savingShares.set(id, left);
    else savingShares.delete(id);
    render();
    void readShares();
    window.setTimeout(() => void readShares(), shareSettle);
  }

  /** Reads what is kept back from each device again, and how many connections wait there. A device that saves now keeps its choice. */
  async function readShares(): Promise<void> {
    if (!overview) return;
    try {
      const next = await desktop.getDevices();
      for (const device of overview.devices) {
        const fresh = next.devices.find(item => item.id === device.id);
        if (!fresh || savingShares.has(device.id)) continue;
        device.share = fresh.share;
        device.shareChannels = fresh.shareChannels;
        device.shareServices = fresh.shareServices;
      }
      render();
    } catch {
      // The tab keeps what it showed.
    }
  }

  function watchingShares(): boolean {
    return !deviceList.closest("[hidden]") && (overview?.devices ?? []).some(device => showsTab(`r:${device.id}`, "share", "tools"));
  }

  /** Reads the shares while a device shows its Share tab. */
  function watchShares(): void {
    if (!watchingShares()) {
      if (shareTicker !== undefined) window.clearInterval(shareTicker);
      shareTicker = undefined;
      return;
    }
    shareTicker ??= window.setInterval(() => {
      if (watchingShares()) void readShares();
      else watchShares();
    }, sharePoll);
  }

  /**
   * What this Mac shares with a device it controls. Everything that is on here goes to every device it controls, so
   * the tab says so on one line. Customize opens the choices to keep something back from this device. The device never
   * connects here. This Mac opens the connections, so the device only needs to wait for them.
   */
  function shareTab(device: RemoteDevice) {
    let latest = device;
    const ownSwitch = (input: HTMLInputElement) => h("span", { class: "switch" }, input, h("span", { "aria-hidden": "true" }));

    const summary = h("strong");
    const summaryRow = h("div", { class: "device-row" },
      h("span", { class: "action-icon" }, icon("layers")),
      h("div", { class: "device-row-text" }, summary, bind(h("span", { class: "setting-note" }), "hubShareEverythingNote")));


    const passInput = h("input", { type: "checkbox", switch: true, role: "switch" });
    bind(passInput, "hubSharePassThrough", "aria-label");
    passInput.addEventListener("change", () => void saveShare(latest.id, { ...latest.share, noPassThrough: !passInput.checked }));
    const passRow = h("label", { class: "device-row" },
      h("span", { class: "action-icon" }, icon("server")),
      h("div", { class: "device-row-text" }, bind(h("strong"), "hubSharePassThrough"), bind(h("span", { class: "setting-note" }), "hubSharePassThroughNote")),
      h("div", { class: "device-end" }, ownSwitch(passInput)));

    type ServerItem = { id: string; name: string; icon: string };
    const serverHost = h("div", {});
    const serverList = list<ServerItem>(serverHost, server => JSON.stringify([server.name, server.icon]), server => {
      const input = h("input", { type: "checkbox", switch: true, role: "switch", "aria-label": server.name });
      input.addEventListener("change", () => {
        const kept = (latest.share.noProviders ?? []).filter(id => id !== server.id);
        if (!input.checked) kept.push(server.id);
        void saveShare(latest.id, { ...latest.share, noProviders: kept });
      });
      return {
        root: h("label", { class: "device-row share-server-row" },
          h("span", { class: "action-icon" }, anyIcon(server.icon)),
          h("div", { class: "device-row-text" }, h("strong", {}, server.name)),
          h("div", { class: "device-end" }, ownSwitch(input))),
        update(): void {
          input.checked = !latest.share.noProviders?.includes(server.id);
        },
      };
    });
    const noServers = bind(h("p", { class: "setting-note share-none" }), "hubShareNoServers");
    // What this Mac bridges from the other devices it controls, each with the name of the device that serves it, as text.
    const bridgedHost = h("div", {});
    const bridgedList = list<BridgeChoice & { id: string }>(bridgedHost, choice => JSON.stringify([host.language(), choice.name, choice.device, choice.title, choice.icon]), choice => {
      const title = choice.title ?? t("hubSharePassThrough");
      const input = h("input", { type: "checkbox", switch: true, role: "switch", "aria-label": title });
      input.addEventListener("change", () => {
        const kept = (latest.share.noBridged ?? []).filter(name => name !== choice.name);
        if (!input.checked) kept.push(choice.name);
        void saveShare(latest.id, { ...latest.share, noBridged: kept });
      });
      return {
        root: h("label", { class: "device-row share-server-row" },
          h("span", { class: "action-icon" }, anyIcon(choice.icon)),
          h("div", { class: "device-row-text" }, h("strong", {}, title), h("span", { class: "setting-note" }, fill(t("hubShareFromDevice"), { device: choice.device }))),
          h("div", { class: "device-end" }, ownSwitch(input))),
        update(): void {
          input.checked = !latest.share.noBridged?.includes(choice.name);
        },
      };
    });
    // Customize opens the choices to keep something back. Each device keeps its own while the view stays.
    const customize = disclosure({
      label: [bind(h("span", { class: "setting-label" }), "hubShareCustomize"), bind(h("span", { class: "setting-note" }), "hubShareCustomizeNote")],
    }, passRow, serverHost, noServers, bridgedHost);

    const status = h("span", { class: "section-summary share-status", role: "status" });
    const tip = bind(bind(h("span", { class: "tip option-info", tabindex: "0", role: "img" }, icon("info")), "hubShareTip", "data-tip"), "hubShareTip", "aria-label");
    const head = h("div", { class: "tab-head" }, h("span", { class: "share-title" }, bind(h("span", { class: "setting-label" }), "hubShareTitle"), tip), status);
    const body = tabBody(h("div", { class: "device-rows" }, summaryRow, customize.trigger, customize.root));

    return {
      panel: tabColumn(body, head),
      update(current: RemoteDevice): { ready: boolean; shared: boolean } {
        latest = current;
        const kept = keptBack(current);
        setText(summary, kept === 0 ? t("hubShareEverything") : kept === 1 ? t("hubShareExceptOne") : fill(t("hubShareExcept"), { count: kept }));
        passInput.checked = !current.share.noPassThrough;
        serverList.sync(providerServers);
        bridgedList.sync((current.shareBridged ?? []).map(choice => ({ ...choice, id: choice.name })));
        noServers.hidden = providerServers.length > 0 || (current.shareBridged?.length ?? 0) > 0;
        const shared = current.shareServices > 0;
        const ready = shared && current.online === true && current.shareChannels > 0;
        fadeText(status, current.online === false ? t("routeNotAvailable") : !shared ? t("hubShareNothingOn") : ready ? t("hubShareReady") : t("hubShareConnecting"));
        return { ready, shared };
      },
    };
  }

  function remoteBody(device: RemoteDevice) {
    const key = `r:${device.id}`;
    const toolRows = h("div", {});
    const toolList = list<RemoteTool>(toolRows, tool => JSON.stringify([host.language(), tool.id, device.name]),
      tool => toolRow(device, tool));
    const appHost = h("div", {});
    const appList = list<AppItem>(appHost, app => JSON.stringify([host.language(), app.name, app.version]), appRow(device));
    let latest = device;
    const more = moreApps(button => openApps(latest, button));
    const actionHost = h("div", {});
    const actionList = list<SavedAction>(actionHost, actionSignature, actionRow(device));
    const actionSearch = searchField("searchActions", () => render());
    const toolsBody = tabBody(toolRows);
    const appsBody = tabBody(appHost, more.root);
    const actionsBody = tabBody(actionHost);

    const shellNote = h("span", { class: "setting-note" });
    const terminal = iconButton(t("openTerminalDefault"), "terminal", "outlined");
    const copy = iconButton(t("copyShellCommand"), "copy", "outlined");
    const copied = h("span", { class: "copy-confirm", role: "status" });
    let copiedTimer: number | undefined;
    terminal.button.addEventListener("click", () => {
      void desktop.openShell(latest.id).catch(error => host.fail(error));
    });
    copy.button.addEventListener("click", () => {
      // The app writes the pasteboard. The webview loses the click after an awaited call, so it could not.
      void desktop.copyShellCommand(latest.id).then(() => {
        setText(copied, t("shellCommandCopied"));
        copied.setAttribute("data-show", "");
        window.clearTimeout(copiedTimer);
        copiedTimer = window.setTimeout(() => copied.removeAttribute("data-show"), copiedFor);
      }).catch(error => host.fail(error));
    });
    // Each way into the other device is one row. A new way is another row in this list.
    const terminalRow = h("div", { class: "device-row" },
      h("span", { class: "action-icon" }, icon("square-terminal")),
      h("div", { class: "device-row-text" }, h("strong", {}, t("connectTerminal")), shellNote),
      h("div", { class: "device-end shell-buttons" }, copied, terminal.root, copy.root));
    const screenState = h("span", { class: "setting-note" });
    const screen = iconButton(t("openScreenTip"), "monitor-up", "outlined");
    screen.button.addEventListener("click", () => {
      void desktop.openScreen(latest.id).catch(error => host.fail(error));
    });
    const screenRow = h("div", { class: "device-row" },
      h("span", { class: "action-icon" }, icon("monitor")),
      h("div", { class: "device-row-text" }, h("strong", {}, t("connectScreen")), screenState),
      h("div", { class: "device-end shell-buttons" }, screen.root));
    const filesState = h("span", { class: "setting-note" });
    const filesOpen = iconButton(t("openFilesTip"), "folder-open", "outlined");
    filesOpen.button.addEventListener("click", () => explorer.open({ id: latest.id, name: latest.name }, filesOpen.button));
    const filesRow = h("div", { class: "device-row" },
      h("span", { class: "action-icon" }, icon("folder")),
      h("div", { class: "device-row-text" }, h("strong", {}, t("connectFiles")), filesState),
      h("div", { class: "device-end shell-buttons" }, filesOpen.root));
    const connectBody = tabBody(h("div", { class: "device-rows" }, terminalRow, screenRow, filesRow));

    const share = shareTab(device);
    const tabs = deviceTabs(key, fill(t("tabListOther"), { name: device.name }), [
      { id: "tools", title: "tools", icon: "layout-grid", panel: tabColumn(toolsBody) },
      { id: "apps", title: "sectionApplications", icon: "app-window", panel: tabColumn(appsBody) },
      { id: "actions", title: "sectionActions", icon: "square-terminal", panel: tabColumn(actionsBody, h("div", { class: "tab-head" }, actionSearch.root)) },
      { id: "connect", title: "tabConnect", icon: "plug-zap", panel: tabColumn(connectBody) },
      { id: "share", title: "tabShare", icon: "share-2", panel: share.panel },
    ], true, () => {});

    const offline = h("p", { class: "setting-note device-offline" }, t("deviceOfflineNote"));
    const root = h("div", { class: "device-body", "data-remote": "" }, tabs.root, offline);

    return {
      root,
      update(current: RemoteDevice): void {
        only([tabs.root, offline], [current.online === true ? tabs.root : offline]);
        const found = live.get(current.id);
        const known = (found?.tools ?? current.tools).filter(tool => tools.some(({ id }) => id === tool.id));
        toolList.sync(known);
        // A device that refuses, or a link that fails, says so where the tools would count.
        const toolsError = found?.error
          ? (isLinkError(found.error) ? t("remoteLost") : fill(t(found.error as "localOnly"), { name: current.name }))
          : "";
        toolsBody.say(toolsError || (known.length === 0 ? t("toolsNone") : ""), toolsError !== "");
        tabs.summary("tools", toolsError ? "" : fill(t("tabToolsSummary"), { on: known.filter(tool => tool.running).length, total: known.length }));

        latest = current;
        const shareState = share.update(current);
        // The tab shows a dot while the connections wait ready there, and three dots while they open.
        tabs.summary("share", shareState.ready ? t("hubShareReady") : shareState.shared && current.online === true ? "…" : "", shareState.ready);
        const state = appsOf(current.id);
        const listed = state.apps ?? [];
        const denied = state.permitted === false;
        const shown = denied ? [] : shownApps(current, listed);
        appList.sync(shown);
        more.update(denied ? 0 : Math.max(0, listed.length - shown.length));
        // The device says whether it allowed applications. Until it answers, the tab says that it is reading.
        let message = "";
        if (denied) message = fill(t("appsNotAllowed"), { name: current.name });
        else if (!state.apps) message = state.error ? t(isLinkError(state.error) ? "remoteLost" : "appsUnavailable") : t("appsLoading");
        if (!message && listed.length === 0) message = t("appsNone");
        appsBody.say(message);
        // Off says so inside the tab, so the tab name keeps its room.
        tabs.summary("apps", !denied && state.apps ? String(listed.filter(app => app.open).length) : "");

        const actionState = actionsOf(current.id);
        const actionsDenied = actionState.permitted === false;
        const listedActions = actionsDenied ? [] : actionState.actions ?? [];
        const matching = filterActions(listedActions, actionSearch.query());
        actionList.sync(matching);
        // The device says whether it allowed actions. Until it answers, the tab says that it is reading.
        let actionsMessage = "";
        if (actionsDenied) actionsMessage = fill(t("actionsNotAllowed"), { name: current.name });
        else if (!actionState.actions) {
          actionsMessage = actionState.error ? t(isLinkError(actionState.error) ? "remoteLost" : "actionsUnavailable") : t("actionsLoading");
        }
        if (!actionsMessage && actionState.actions) {
          actionsMessage = listedActions.length === 0 ? t("remoteActionsNone") : matching.length === 0 ? t("actionsNoMatch") : "";
        }
        actionsBody.say(actionsMessage);
        tabs.summary("actions", actionsDenied || !actionState.actions ? "" : String(listedActions.length));

        // The device says whether its shell is on. Only the person at that device turns it on.
        const grant = found?.shell ?? null;
        const on = grant !== null && (grant.until === "untilOff" || grant.until > seconds());
        const until = !on ? t("off") : grant.until === "untilOff" ? t("deviceShellOnUntilOff")
          : fill(t("deviceShellOn"), { time: formatClock(grant.until, host.language()) });
        const { sharing, screenText, screenReady, filesText, filesReady } = connectState(current);
        // The tab shows a dot while a way in is on, and nothing while all are off.
        tabs.summary("connect", on || sharing ? t("tabOn") : "", on || sharing !== undefined);
        fadeText(shellNote, on ? until : t("connectOff"));
        terminal.disable(on ? undefined : t("connectOff"), t("openTerminalTip"));
        copy.disable(on ? undefined : t("connectOff"), t("copyShellCommand"));

        fadeText(filesState, filesText);
        filesOpen.disable(filesReady ? undefined : filesText, t("openFilesTip"));
        setAttribute(filesOpen.button, "aria-label", filesReady ? t("openFilesTip") : filesText);
        fadeText(screenState, screenText);
        screen.disable(screenReady ? undefined : screenText, t("openScreenTip"));
        setAttribute(screen.button, "aria-label", screenReady ? t("openScreenTip") : screenText);
      },
    };
  }

  /**
   * What the Screen and Files ways into a device say, and whether they open. The Connect tab and the buttons of the row
   * read it here, so both say the same. Only the person at that device turns either on.
   */
  function connectState(current: RemoteDevice) {
    const found = live.get(current.id);
    const sharing = found?.files?.on === true && (found.files.until === "untilOff" || found.files.until > seconds()) ? found.files : undefined;
    const screenFound = found?.screen;
    const screenError = found?.screenError;
    const screenText = screenError
      ? (isLinkError(screenError) ? t("remoteLost") : screenError === "notPermitted" ? t("screenNotAllowed") : isRefusal(screenError) ? fill(t(screenError), { name: current.name }) : t("screenOpenFailed"))
      : !screenFound ? t("screenReading")
      : !screenFound.on ? t("screenOffThere")
      : screenFound.userAllowed === false ? t("screenNoUserThere") : t("screenOn");
    const screenReady = !screenError && screenFound?.on === true && screenFound.userAllowed !== false;
    const filesError = found?.filesError;
    const filesText = filesError
      ? (isLinkError(filesError) ? t("remoteLost") : isRefusal(filesError) ? fill(t(filesError), { name: current.name }) : t("filesIo"))
      : !found?.files ? t("filesReading") : !sharing ? t("filesOffThere") : filesSummary(sharing);
    const filesReady = !filesError && sharing !== undefined;
    return { sharing, screenText, screenReady, filesText, filesReady };
  }

  /** `2 shared folders · read and write`, `Home folder · read only`, or `Whole disk · read only`. */
  function filesSummary(files: FileShare & { on: true }): string {
    const mode = t(files.mode === "read" ? "filesModeReadShort" : "filesModeWriteShort");
    if (files.scope === "disk") return fill(t("filesOnDisk"), { mode });
    if (files.scope === "home") return fill(t("filesOnHome"), { mode });
    return files.roots.length === 1 ? fill(t("filesOnFolder"), { mode }) : fill(t("filesOnFolders"), { mode, count: files.roots.length });
  }

  /**
   * A device forgotten while out of reach. It cannot be opened or used: it only says that its access
   * goes when it is back online, and offers to bring it back or to stop asking.
   */
  function leavingRow(item: Item): Row<Item> {
    const entry = item.data as DevicesOverview["leaving"][number];
    const state = h("span", { class: "device-state device-pending" }, t("leavingState"));
    // When the access goes on both, and what to do to stop waiting.
    const info = h("span", { class: "tip option-info", tabindex: "0", role: "img", "aria-label": t("leavingTip"), "data-tip": t("leavingTip") }, icon("info"));
    const undo = iconButton(t("leavingUndo"), "rotate-ccw", "outlined");
    const drop = iconButton(t("leavingDrop"), "user-minus");
    const { accept, cancel } = confirmButtons(t("leavingDrop"), () => void dropLeaving(entry), () => {
      confirming = undefined;
      render();
      drop.button.focus();
    });
    const confirm = h("div", { class: "device-confirm", hidden: true },
      h("span", { class: "setting-note" }, t("leavingDropConfirm")), accept.root, cancel.root);
    undo.button.addEventListener("click", () => void undoLeaving(entry));
    drop.button.addEventListener("click", () => {
      confirming = `drop:${entry.id}`;
      render();
      cancel.button.focus();
    });
    const head = h("div", { class: "device-head" },
      kindTile(item.kind),
      h("span", { class: "device-name" }, oneLine(h("strong", {}, item.name)), h("span", { class: "device-sub" }, state, info)),
      h("span", { class: "device-card-end" }, undo.root, drop.root), confirm);
    const root = h("div", { class: "device", "data-leaving": "" }, head);
    return {
      root,
      update() {
        const asking = confirming === `drop:${entry.id}`;
        const normal = [state, info, undo.root, drop.root];
        only([...normal, confirm], asking ? [confirm] : normal);
      },
    };
  }

  async function undoLeaving(entry: DevicesOverview["leaving"][number]): Promise<void> {
    confirming = undefined;
    try {
      await desktop.undoForgetDevice(entry.id);
    } catch (error) {
      host.fail(error);
    }
    await refresh();
  }

  async function dropLeaving(entry: DevicesOverview["leaving"][number]): Promise<void> {
    confirming = undefined;
    try {
      await desktop.dropForgetDevice(entry.id);
      host.notify("forgetRemoveThere");
    } catch (error) {
      host.fail(error);
    }
    await refresh();
  }

  /**
   * A device is two things: its card in the list, which selects it, and its pane in the detail pane, which holds its
   * header, its actions and its tabs. The pane is taken away with the row (`dispose`).
   */
  function deviceRow(item: Item): Row<Item> {
    if (item.leaving) return leavingRow(item);
    const name = h("strong", {}, item.name || t("thisDevice"));
    const paneName = h("strong", {}, item.name || t("thisDevice"));
    // The state of a paired device, in the card and in its pane. A device that does not let this one in says why in a line of its own.
    const state = h("span", { class: "device-state" });
    const paneState = h("span", { class: "device-state" });
    const why = h("span", { class: "device-why", hidden: true });
    // One labeled action on the card: Open, the window of that device. Screen and Files are rows of its Connect tab.
    const open = labelButton(t("openInterface"), "square-arrow-out-up-right", "device-open");
    const refreshButton = iconButton(t("refreshDevice"), "refresh-cw", "outlined");
    const forget = iconButton(t("forgetDevice"), "user-minus");
    // The three ways into a device sit on its card as pills: Screen and Files do what their rows in Connect do, and
    // Message opens the mailbox. They read `connectState`, so a row and its pill always say the same.
    const mailbox = mailboxButton(t("pillMessage"));
    const pillScreen = labelButton(t("connectScreen"), "monitor", "device-pill");
    const pillFiles = labelButton(t("connectFiles"), "folder", "device-pill");
    const pills = h("div", { class: "device-pills" }, pillScreen.root, pillFiles.root, mailbox.root);
    // What is new in the mailbox shows on the card as a count on the tile.
    const unread = h("span", { class: "device-unread tip", hidden: true });
    const remote = item.self ? undefined : item.data as RemoteDevice;
    let latestRemote = remote;
    mailbox.button.addEventListener("click", () => {
      if (latestRemote) host.openMailbox({ device: latestRemote.id }, latestRemote.name, latestRemote.online === true, mailbox.button);
    });
    const { accept, cancel } = confirmButtons(t("forgetAccept"), () => { if (remote) void forgetRemote(remote); }, () => {
      confirming = undefined;
      render();
      forget.button.focus();
    });
    // It says what happens on the other device: its access goes now, or when it is back online.
    const confirmText = h("span", { class: "setting-note" }, t("forgetConfirm"));
    const confirm = h("div", { class: "device-confirm", hidden: true }, confirmText, accept.root, cancel.root);
    open.button.addEventListener("click", () => {
      if (remote) void desktop.openRemoteWindow(remote.id).catch(error => host.fail(error));
    });
    pillScreen.button.addEventListener("click", () => {
      if (latestRemote) void desktop.openScreen(latestRemote.id).catch(error => host.fail(error));
    });
    pillFiles.button.addEventListener("click", () => {
      if (latestRemote) explorer.open({ id: latestRemote.id, name: latestRemote.name }, pillFiles.button);
    });
    refreshButton.button.addEventListener("click", () => {
      if (remote) void refreshDevice(remote);
    });
    forget.button.addEventListener("click", () => {
      if (!remote) return;
      confirming = `forget:${remote.id}`;
      render();
      cancel.button.focus();
    });
    const nameTip = oneLine(name);
    // The tip lies above the card's toggle, so a click on the name goes on to it.
    nameTip.addEventListener("click", () => head.querySelector<HTMLElement>(".device-toggle")?.click());
    // This device says in a second line whether others can reach it, and how many devices control it.
    const sub = h("span", { class: "device-sub" });
    const paneSub = h("span", { class: "device-sub" });
    if (!item.self) {
      sub.append(state);
      paneSub.append(paneState);
    }
    const cardEnd = h("span", { class: "device-card-end" }, !item.self && unread, !item.self && open.root);
    const head = h("div", { class: "device-head" },
      kindTile(item.kind),
      h("span", { class: "device-name" },
        item.self ? h("span", { class: "device-line" }, nameTip, h("span", { class: "device-badge" }, t("thisDevice"))) : nameTip,
        sub, !item.self && why),
      cardEnd, !item.self && pills);
    // The actions of the selected device sit in the header of its pane. A device that refuses this Mac has no pane to
    // select, so they move to its card.
    const bar = h("div", { class: "device-actions" }, refreshButton.root, forget.root);
    const content = item.self ? thisDeviceBody() : remoteBody(item.data as RemoteDevice);
    const paneHead = h("div", { class: "pane-head" },
      h("div", { class: "pane-title" },
        item.self ? h("span", { class: "device-line" }, oneLine(paneName), h("span", { class: "device-badge" }, t("thisDevice"))) : oneLine(paneName),
        paneSub),
      !item.self && bar, !item.self && confirm);
    const pane = h("section", { class: "device-pane", "data-kind": item.self ? "this" : "other" }, paneHead, content.root);
    const toggle = deviceSelect(item.id, head, name, pane);
    const root = h("div", { class: item.self ? "device device-self-row" : "device" }, head);
    let onCard: boolean | undefined;
    const place = (locked: boolean): void => {
      if (onCard === locked) return;
      onCard = locked;
      if (locked) {
        cardEnd.append(refreshButton.root, forget.root);
        head.append(confirm);
      } else {
        bar.append(refreshButton.root, forget.root);
        paneHead.append(confirm);
      }
    };
    const paint = (node: HTMLElement, on: boolean, warning: boolean, text: string): void => {
      node.toggleAttribute("data-on", on);
      node.toggleAttribute("data-warning", warning);
      fadeText(node, text);
    };
    return {
      root,
      dispose() {
        disclosures.delete(item.id);
        pane.remove();
      },
      update(current) {
        if (current.self) {
          const data = current.data as DevicesOverview["thisDevice"];
          const count = data.controllers.length;
          const summary = accessMissing() ? t("thisSummaryOff")
            : count === 0 ? t("thisSummaryOn").replace(" · {count}", "") : fill(t("thisSummaryOn"), { count: fill(t(count === 1 ? "controllersOne" : "controllersMany"), { count }) });
          setText(sub, summary);
          setText(paneSub, summary);
          (content as ReturnType<typeof thisDeviceBody>).update(data);
          return;
        }
        const device = current.data as RemoteDevice;
        latestRemote = device;
        const asking = confirming === `forget:${device.id}`;
        if (!asking) setText(confirmText, t(device.refusal === "denied" ? "forgetConfirmDenied"
          : device.online === true ? "forgetConfirm" : "forgetConfirmOffline"));
        // The mailbox is always there. Until that device allows it for this one, it is off and says where to turn it on.
        const box = mailboxOf({ device: device.id });
        const why0 = device.refusal === "denied" || device.refusal === "remoteOff";
        place(why0);
        const normal = why0 ? [state, refreshButton.root, forget.root] : [state, open.root, refreshButton.root, forget.root];
        only([state, open.root, refreshButton.root, forget.root, confirm],
          asking ? (why0 ? [confirm] : [state, open.root, confirm]) : normal);
        // The tip of an off button explains it in the words of the mailbox window: off there, not reached, or not answered yet.
        const blocked = mailboxBlocked(box?.granted ?? null, box?.check ?? null, device.name, t, host.language());
        const checking = refreshing.has(device.id);
        const refusal = device.refusal ?? undefined;
        const reason = refusal === "denied" ? t("deviceDeniedTip") : refusal === "remoteOff" ? t("deviceRemoteOffTip") : undefined;
        // A device that allows it but was not reached keeps the button on, so what came before stays readable. A
        // device that refuses this Mac takes no message either.
        mailbox.set(box?.unread ?? 0, reason ?? (box?.granted === true ? undefined
          : blocked ? `${blocked.text} ${blocked.checked}`.trim() : fill(t("mailboxNotOn"), { name: device.name })));
        const news = box?.unread ?? 0;
        setText(unread, news > 99 ? "99+" : String(news));
        setTip(unread, fill(t("mailboxUnread"), { n: news }));
        setHidden(unread, news === 0 || reason !== undefined);
        // A device that refuses this Mac has nothing to open: it is not selected, and only Check again and Forget stay,
        // until it lets this Mac in again. The person decides whether to forget it.
        const locked = reason !== undefined;
        if (locked && isOpen(item.id)) setOpen(item.id, false);
        toggle.disabled = locked;
        head.toggleAttribute("data-locked", locked);
        // A device that refuses this Mac is not one to use, even when it answers on the network.
        const usable = device.online === true && refusal === undefined;
        const word = checking ? t("deviceChecking")
          : refusal === "denied" ? t("deviceDenied") : refusal === "remoteOff" ? t("deviceRemoteOff")
            : t(device.online === true ? "deviceOnline" : "deviceOffline");
        paint(state, usable && !checking, refusal !== undefined && !checking, word);
        paint(paneState, usable && !checking, refusal !== undefined && !checking, word);
        // The cause and what to do show in a line of the card, not in a tip.
        setText(why, refusal === "denied" ? t("deviceDeniedLine") : refusal === "remoteOff" ? t("deviceRemoteOffLine") : "");
        setHidden(why, refusal === undefined);
        setAttribute(refreshButton.button, "aria-busy", String(checking));
        const offline = usable ? undefined : reason ?? t("deviceOfflineTip");
        open.disable(offline, t("openDeviceTip"));
        // A pill that is off says why in its tip: the device is not reachable, or the way in is off there.
        const way = connectState(device);
        pillScreen.disable(offline ?? (way.screenReady ? undefined : way.screenText), t("openScreenTip"));
        pillFiles.disable(offline ?? (way.filesReady ? undefined : way.filesText), t("openFilesTip"));
        setHidden(pills, locked);
        setText(open.word, t("openInterface"));
        (content as ReturnType<typeof remoteBody>).update(device);
      },
    };
  }

  const selfHost = h("div", { class: "device-self" });
  const groupTitle = h("h2", {});
  const groupCount = h("span", { class: "setting-note" });
  const groupEmpty = h("p", { class: "setting-note device-none" });
  const groupHost = h("div", { class: "device-group" });
  // The list is a column of cards, and the pane of the selected device stands beside it and takes the height of the view.
  const detailHost = h("div", { class: "device-detail" });
  deviceList.append(
    h("div", { class: "device-master" }, selfHost, h("div", { class: "device-section" }, groupTitle, groupCount), groupEmpty, groupHost),
    detailHost);
  const rowSignature = (item: Item) => JSON.stringify([host.language(), item.self, item.leaving, item.name, item.kind]);
  const selfList = list<Item>(selfHost, rowSignature, deviceRow);
  const devices = list<Item>(groupHost, rowSignature, deviceRow);

  /** The two ways into pairing at the top of the view, each with its tip. Allow control needs remote access here. */
  function renderHeaderActions(): void {
    if (!overview) return;
    const needsTurnOn = accessMissing();
    const open = overview.thisDevice.pairing.open;
    fadeText(allowLabel, t(open ? "showCode" : "pairButton"));
    // Without remote access it stays on: it leads to the place that turns it on.
    setTip(allowTip, t(needsTurnOn ? "allowControlNeedsAccess" : "allowControlTip"));
    setAttribute(allowButton, "aria-label", t(needsTurnOn ? "allowControlNeedsAccess" : open ? "showCode" : "pairButton"));
    setTip(addTip, t("addDeviceTip"));
  }

  function render(): void {
    if (!overview) return;
    const { thisDevice } = overview;
    if (confirming?.startsWith("forget:") && !overview.devices.some(({ id }) => `forget:${id}` === confirming)) confirming = undefined;
    if (confirming?.startsWith("drop:") && !overview.leaving.some(({ id }) => `drop:${id}` === confirming)) confirming = undefined;
    // A forgotten device takes a row of its own, so its row closes and the pending one opens in its place.
    const leavingIds = new Set(overview.leaving.map(({ id }) => id));
    selfList.sync([{ id: "this", self: true, name: thisDevice.name, kind: thisDevice.kind, data: thisDevice }]);
    const controlled = overview.devices.length + overview.leaving.filter(entry => !overview!.devices.some(({ id }) => id === entry.id)).length;
    setText(groupTitle, t("controlledHeading"));
    setText(groupCount, controlled ? String(controlled) : "");
    setText(groupEmpty, t("controlledNone"));
    setHidden(groupEmpty, controlled > 0);
    groupHost.toggleAttribute("data-empty", controlled === 0);
    devices.sync([
      ...overview.devices.filter(device => !leavingIds.has(device.id)).map(device => ({
        id: `r:${device.id}`, self: false, name: device.name, kind: device.kind, data: device,
      })),
      ...overview.leaving.map(entry => ({
        id: `l:${entry.id}`, self: false, leaving: true as const, name: entry.name, kind: entry.kind, data: entry,
      })),
    ]);
    ensureSelected();
    renderAppsWindow();
    renderHeaderActions();
    if (shownLanguage !== host.language()) {
      shownLanguage = host.language();
      retranslate();
    } else {
      renderPairWindow();
    }
    syncTicker();
    watchTools();
    watchApps();
    watchActions();
    watchSessions();
    watchLog();
    watchReach();
    watchShares();
    if (built) {
      built = false;
      host.refreshIcons();
    }
  }

  async function refresh(): Promise<void> {
    const current = ++requested;
    try {
      const [next, servers] = await Promise.all([
        desktop.getDevices(),
        desktop.getProviderServers().catch(() => undefined),
      ]);
      if (current !== requested) return;
      overview = next;
      if (servers) {
        providerNames = new Map(servers.map(server => [server.id, server.name]));
        providerServers = servers.map(({ id, name, icon }) => ({ id, name, icon }));
      }
    } catch {
      // Keep the last list. A first failure still shows this device, without its details.
      overview ??= {
        thisDevice: {
          name: "", kind: "desktop",
          remoteAccess: { remoteLogin: "off", passwordLogin: "unknown", userAllowed: null, managedFile: false, managedCurrent: false, sshProtected: false, macosMajor: null },
          pairing: { open: false, expires: null, attemptsLeft: 0 }, account: null, home: null, controllers: [],
          capabilities: [], pairingLevel: { kind: "paired" },
          socket: { listening: true, error: null }, warnings: [],
        },
        devices: [],
        leaving: [],
        shared: { passThrough: 0, providers: {} },
      };
    }
    render();
    void readLocalActions();
    void readLocalScreen();
    void readMailboxes();
  }

  /** Reads the mailbox summary and shows its counts. */
  async function readMailboxes(): Promise<void> {
    try {
      mailboxes = await desktop.mailboxSummary();
      render();
    } catch {
      // The buttons keep what they showed.
    }
  }

  addButton.setAttribute("aria-haspopup", "dialog");
  addButton.addEventListener("click", () => openAdd(addButton));
  allowButton.setAttribute("aria-haspopup", "dialog");
  allowButton.addEventListener("click", () => {
    if (!accessMissing()) {
      openPairWindow(allowButton);
      return;
    }
    pairAfterAccess = true;
    select("this");
    revealAccess?.();
  });
  addButton.disabled = false;
  host.refreshIcons();

  // A device that controlled this one may end its own access from there.
  void desktop.onPeersChanged(() => void refresh());
  return { refresh, render, reset, readMailboxes };
}
