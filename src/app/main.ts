import "../ui/style.css";
import "../ui/tips";
import { renderIcons } from "./icons";
import { BELL_AGE_WIDTH, mountBell } from "./bell";
import { mountGuide, type GuideStep } from "./guide";
import { mountHelp } from "../help/help";
import { mountQuickTips } from "./quick-tips";
import { createRouter } from "./routes";
import { mountAwake } from "../awake/awake";
import { mountSettings } from "../settings/settings";
import { mountDevices } from "../devices/devices";
import { mountMailbox } from "../devices/mailbox";
import { mountWhiteboardLibrary } from "../whiteboard/library-view";
import {
  defaults, desktop, offStatus, type ActivityAccessibility, type Preferences, type ProxySettings, type Statuses,
} from "../bridge/desktop";
import { messages, type Language, type Message } from "../i18n/messages";
import { setAttribute, setCollapse, setDisabled, setIconRenderer, setText } from "../ui/dom";
import { mountSegments } from "../ui/segments";
import { askKnown } from "../ui/permission";
import { fitBulkActions, mountUi } from "../ui/ui";
import { mountSidebar } from "./sidebar";
import { mountNavigation } from "./navigation";
import { mountTools, mountViewHeader, tools, updateQuickStartMode, updateToolStatus, type ToolId } from "./modules";
import { mountHome } from "../home/home";
import { mountOperationProgress } from "./operation-progress";
import { mountChangelog, releasesSince } from "./changelog";
import { mountReport } from "./report";
import { mountOnboarding } from "./onboarding";
import { mountKeychainRequest } from "./keychain";
import { offerDisplayRepair } from "./old-displays";
import { mountMeetings } from "../meetings/meetings";
import { mountPassThroughCard, mountProxy } from "../ai/proxy";
import { mountRemoteBanner } from "./remote-banner";
import { setHidden, swapPage } from "../ui/motion";
import { dropUnsupported } from "../bridge/system";
import { isLinkError, refusal, type Reason, type Session } from "../bridge/remote";
import { SESSION_WIDTH } from "../ui/time";
import { setSessionTimer } from "../ui/session-timer";
import { mountUpdateNotice } from "./update-notice";

function element<T extends HTMLElement = HTMLElement>(id: string): T {
  return document.getElementById(id) as T;
}

/** Builds every piece the page leaves as a slot, before anything looks for an id. */
mountUi();
setHidden(element("window-titlebar"), false);
dropUnsupported(document);

/** The device that this window controls, or `null` in the panel. Rust decides it by the window label, and this only shapes the interface. */
const remote = desktop.remote;
let remoteName = "";
let session: Session | undefined;
if (remote) {
  document.querySelector<HTMLElement>(".workspace")!.dataset.remote = "";
  for (const node of document.querySelectorAll<HTMLElement>("[data-local-only]")) setHidden(node, true);
}
document.documentElement.style.setProperty("--session-width", `${SESSION_WIDTH}ch`);
document.documentElement.style.setProperty("--bell-age-width", `${BELL_AGE_WIDTH}ch`);
/** The title bar follows the window buttons where macOS drew them. It listens before the page says it is ready. */
const windowButtons = desktop.onWindowButtons(({ center, end }) => {
  document.documentElement.style.setProperty("--window-buttons-center", `${center}px`);
  document.documentElement.style.setProperty("--window-buttons-end", `${end}px`);
}).catch(() => {});
setIconRenderer(() => renderIcons());
const translateSidebar = mountSidebar();
mountSegments();
const openView = mountTools(Boolean(remote));
// The entries and the rows that it made also say what this system lacks.
dropUnsupported(document);
// Inicio leads into the other views; those are made below, and its links run only on a click.
const accessibilityPlace = { view: "settings", press: "#settings-tab-permissions", spot: '[data-permission-row="accessibility"]' } as const;
const home = mountHome({
  refreshIcons: () => renderIcons(),
  openMeeting: id => { openView("meetings"); meetings.open(id); },
  showDevice: id => devices.showDevice(id),
  start: () => remote ? undefined : {
    tour: guide?.seen() ?? true,
    quick: preferences.quickStart.activity || preferences.quickStart.caffeinate || preferences.quickStart.proxy,
    accessibility: !desktop.showsAccessibility ? undefined : accessibility === "granted" ? true : accessibility === "required" || accessibility === "unavailable" ? false : undefined,
    meetings: preferences.meetings,
  },
  followStart: step => {
    if (step === "tour") return guide?.tour();
    if (step === "accessibility") return showAccessibility();
    const places: Record<Exclude<typeof step, "tour" | "accessibility">, Omit<GuideStep, "text">> = {
      summaries: { view: "meetings", route: "meetings:downloads" },
      record: { view: "meetings", spot: ".lib-record, [data-meetings-record]" },
      quick: { view: "tools", spot: ".home-tools-columns .home-column-label" },
      pair: { view: "devices", spot: "#add-device" },
    };
    followGuide(places[step]);
  },
});
const homeQuick = document.getElementById("home-quick")!;
mountPassThroughCard();
const awake = mountAwake({
  translate: key => translate(key),
  preferences: () => preferences,
  saved: () => savedPreferences,
  remember(patch, shown = false) {
    savedPreferences = { ...savedPreferences, ...patch };
    if (shown) preferences = { ...preferences, ...patch };
  },
  statuses: () => statuses,
  setStatuses: current => setStatuses(current),
  invalidateStatus: () => { ++statusRevision; },
  ready: () => ready,
  loaded: () => loaded,
  queue: () => queue,
  enqueue: task => { queue = queue.then(task); },
  change: (key, apply) => updatePreference("activity", { key, apply }),
  clearFeedback: target => clearFeedback(target),
  setFeedback: (target, message) => { feedback[target] = message; },
  reopenFeedback: target => { delete dismissedFeedback[target]; },
  dropFailures: id => { toolFailures = toolFailures.filter(({ tool }) => tool !== id); },
  errorMessage: (error, fallback) => errorMessage(error, fallback),
  runProgress: steps => progress.run(steps),
  renderFeedback: () => renderFeedback(),
  renderStatus: () => renderStatus(),
  renderPendingPreferences: () => renderPendingPreferences(),
});
renderIcons();
const progress = mountOperationProgress(element("operation-progress"));
const banner = mountRemoteBanner({ translate: key => translate(key), language: preferredLanguage });
if (remote) {
  let wasLost = false;
  desktop.onLink(error => {
    banner.setLink(error);
    // The link came back, possibly after the other device restarted. Its version and settings may have changed.
    if (error === undefined && wasLost) void reloadRemote();
    wasLost = error !== undefined;
  });
  // A device about to restart by itself to update says so in its session, a minute ahead, so it is read again often.
  window.setInterval(() => {
    if (loaded) void desktop.getSession().then(next => banner.setSession(next)).catch(() => {});
  }, 15_000);
}
const startSelected = element<HTMLButtonElement>("start-selected");
const stopSelected = element<HTMLButtonElement>("stop-selected");
const sessionTimers = document.querySelectorAll<HTMLElement>("[data-tool-timer]");
const statusLabels = document.querySelectorAll<HTMLElement>("[data-tool-status]");
const toolNavButtons = document.querySelectorAll<HTMLButtonElement>(".tool-nav-button");
const sectionTabs = document.querySelectorAll<HTMLElement>("[data-section-tab]");
const powerButtons = document.querySelectorAll<HTMLButtonElement>("[data-tool-power]");
/** Home: 30 min and 1 h on the row of Keep awake. */
const awakeForButtons = document.querySelectorAll<HTMLButtonElement>("[data-awake-for]");
/** The Quick start marks: switches in the cards, and the bolt buttons of the rows of Home (`aria-pressed`). */
const includeSwitches = document.querySelectorAll<HTMLInputElement | HTMLButtonElement>("[data-tool-include]");
const isMarked = (toggle: HTMLInputElement | HTMLButtonElement): boolean => (toggle instanceof HTMLButtonElement ? toggle.getAttribute("aria-pressed") === "true" : toggle.checked);
function mark(toggle: HTMLInputElement | HTMLButtonElement, on: boolean): void {
  if (toggle instanceof HTMLButtonElement) setAttribute(toggle, "aria-pressed", String(on));
  else if (toggle.checked !== on) toggle.checked = on;
}

// The words are looked up at each change of language, so a piece that a module builds later (a builder of `src/ui.ts`) follows it too.
const translatedTips = () => document.querySelectorAll<HTMLElement>("[data-tip-text]");
// A tip inside a label must not switch the option of that label.
translatedTips().forEach(node => {
  if (node.classList.contains("option-info")) node.addEventListener("click", event => event.preventDefault());
});
const noticeRegion = element("notice-region");
const noticeTitle = element("notice-title");
const noticeDescription = element("notice-description");
const noticeAnnouncement = element("notice-announcement");
const noticeAccessibility = element<HTMLButtonElement>("notice-accessibility");
const noticeDismiss = element<HTMLButtonElement>("notice-dismiss");
type FeedbackTarget = ToolId | "tools" | "settings" | "devices" | "help" | "whiteboard";
type FeedbackLine = { message: Message; tool?: ToolId };
type PreferenceChoice = "activityAwake" | "language" | "theme" | "hideWhileSharing" | "launcherWhileSharing" | "boardsWhileSharing" | "startToolsOnLaunch" | "seenVersion" | "notifications" | "updateChannel" | "autoUpdate" | "launcherShortcut" | "whiteboardShortcut";
type PreferenceChange = {
  key: PreferenceChoice | ToolId | "proxySettings" | "meetingsSettings" | "activityRun" | "schedule";
  apply: (current: Preferences) => Preferences;
};
/** The notices that report no failure: a saved change, and a request that another device keeps for itself. */
const calmMessages = new Set<Message>([
  "saved", "forgetRemoveThere", "localOnly", "notPermitted", "lidNeedsLocalPermission", "remoteLost", "meetingsNotYet",
]);

let savedPreferences = defaults;
let preferences = savedPreferences;
let systemLanguage: Language = "en";
let renderedLanguage: Language | undefined;
const pendingPreferences: PreferenceChange[] = [];
let queue = Promise.resolve();
let statuses: Statuses = { activity: offStatus, caffeinate: offStatus, proxy: offStatus, meetings: offStatus };
const startFailures: Record<ToolId, Message> = {
  activity: "workerUnavailable", caffeinate: "caffeinateStartFailed", proxy: "proxyStartFailed", meetings: "workerUnavailable",
};
const unsupportedTools: Record<ToolId, Message> = {
  activity: "activityUnsupported", caffeinate: "caffeinateUnsupported", proxy: "proxyUnsupported", meetings: "meetingsUnsupported",
};
let workerAction: { target: FeedbackTarget; running: boolean; keepQuickStartLayout: boolean } | undefined;
let ready = false;
let loaded = false;
let statusRevision = 0;
let statusesKnown = false;
/** When this window saw each tool turn on. */
let toolFailures: FeedbackLine[] = [];
let toolFailureTitle: Message = "selectedStartFailed";
const feedback: Partial<Record<FeedbackTarget, Message>> = {};
const dismissedFeedback: Partial<Record<FeedbackTarget, string>> = {};
let visibleNotice: { target: FeedbackTarget; key: string } | undefined;
let accessibility: ActivityAccessibility | undefined;
let accessibilityRefresh: Promise<void> | undefined;
let accessibilityOpening = false;
let accessibilityRequestIssue: FeedbackTarget | undefined;
let activityResultRevision = 0;
let activityPermissionErrorRetired = false;


function preferredLanguage(): Language {
  return preferences.language === "system" ? systemLanguage : preferences.language;
}

function translate(key: Message): string {
  const text = messages[preferredLanguage()][key];
  // In a window that controls a device, `{name}` is that device. No other text has one there.
  return remote ? text.split("{name}").join(remoteName) : text;
}

const settings = mountSettings({
  translate: key => translate(key),
  remote: !!remote,
  preferences: () => preferences,
  loaded: () => loaded,
  accessibility: () => accessibility,
  accessibilityOpening: () => accessibilityOpening,
  change: (key, apply) => {
    updatePreference("settings", { key, apply });
    // The other channel may hold another version, so look once the choice is saved.
    if (key === "updateChannel") void queue.then(() => updates.check());
  },
  errorMessage: (error, fallback) => errorMessage(error, fallback),
  fail(message) {
    feedback.settings = message;
    delete dismissedFeedback.settings;
    renderFeedback();
  },
  clearFeedback: () => clearFeedback("settings"),
  renderFeedback: () => renderFeedback(),
  openAccessibility: () => { void openAccessibility("settings"); },
  openRoute: route => openRoute(route),
});

function errorMessage(error: unknown, fallback: Message): Message {
  if (remote && isLinkError(error)) return "remoteLost";
  return typeof error === "string" && Object.prototype.hasOwnProperty.call(messages.en, error)
    ? error as Message : fallback;
}




function activeView(): HTMLElement {
  return document.querySelector<HTMLElement>("[data-module-view]:not([hidden])")!;
}

function toolError(tool: ToolId): Message | undefined {
  const { error, supported } = statuses[tool];
  if (error && !(tool === "activity" && error === "permissionRequired" && activityPermissionErrorRetired)) {
    return errorMessage(error, startFailures[tool]);
  }
  // A tool that this system does not have says so in its own view, and is no problem to tell.
  if (tool === "meetings" && !(session?.system ?? desktop.system).can.meetings) return undefined;
  if (ready && !supported) return unsupportedTools[tool];
}

/** The row of the permission in Settings. A system without that list asks for it here. */
function showAccessibility(): void {
  if (desktop.showsPermissions) followGuide(accessibilityPlace);
  else void openAccessibility("activity");
}

function needsAccessibility(): boolean {
  return desktop.showsAccessibility && (accessibility === "required" || accessibility === "unavailable");
}

/** The features that wait for Accessibility say so in their own row, with Allow beside the name. */
function renderPermissionMissing(): void {
  const missing = needsAccessibility();
  for (const notice of document.querySelectorAll<HTMLElement>('[data-permission-missing="activity"]')) setHidden(notice, !missing);
  for (const allow of document.querySelectorAll<HTMLButtonElement>('[data-permission-allow="activity"]')) allow.disabled = accessibilityOpening;
}

document.addEventListener("click", event => {
  if (event.target instanceof Element && event.target.closest('[data-permission-details="activity"]')) {
    showAccessibility();
    return;
  }
  const allow = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-permission-allow="activity"]') : null;
  if (allow && !allow.hasAttribute("data-blocked")) void openAccessibility("activity");
});

function setNoticeOpen(region: HTMLElement, open: boolean): void {
  setCollapse(region, open);
  setAttribute(region, "aria-hidden", String(!open));
}

mountKeychainRequest(translate);
const onboarding = mountOnboarding({
  translate,
  permissions: {
    host: {
      translate: key => translate(key), remote: false, accessibility: () => accessibility, accessibilityOpening: () => accessibilityOpening,
      // The permission rows already say what it is for, so macOS asks at once.
      openAccessibility: () => { void openAccessibility("settings", true); }, openRoute: route => openRoute(route), notificationMode: () => preferences.notifications.mode,
      fail: message => { feedback.settings = message; delete dismissedFeedback.settings; renderFeedback(); },
      errorMessage: (error, fallback) => errorMessage(error, fallback),
    },
    read: refreshAccessibility,
  },
  detection: { supported: () => statusesKnown && statuses.meetings.supported, on: () => preferences.quickStart.meetings, records: () => preferences.meetings.onStart === "record" },
  locksMeetings: () => preferences.meetings.requireTouchId,
  onClose: ({ detect, record, lock, awake: keepAwake }) => {
    markVersionSeen();
    // The switch of the Keep awake step: on now and at every launch.
    if (keepAwake && canChangeTool("caffeinate", true)) {
      setQuickStart("caffeinate", "caffeinate", true);
      updateWorker("caffeinate", async () => setToolActive("caffeinate", true), { fallback: "workerUnavailable" });
    }
    // What a detected meeting does is saved before detection starts: record by itself after the count, or ask.
    if (record !== undefined && record !== (preferences.meetings.onStart === "record")) {
      updatePreference("meetings", { key: "meetingsSettings", apply: current => ({ ...current, meetings: { ...current.meetings, onStart: record ? "record" : "ask" } }) });
    }
    if (lock !== undefined && lock !== preferences.meetings.requireTouchId) {
      updatePreference("meetings", { key: "meetingsSettings", apply: current => ({ ...current, meetings: { ...current.meetings, requireTouchId: lock } }) });
    }
    // The switch of the first screen decides: only On starts detection.
    if (detect && canChangeTool("meetings", true)) {
      updateWorker("tools", async () => {
        if (!savedPreferences.quickStart.meetings) throw "saveFailed";
        await setToolActive("meetings", true);
      }, { fallback: "workerUnavailable" });
    } else if (!detect && preferences.quickStart.meetings) {
      // Turned off: the mark that the screen set up is taken back, so detection is off now and at every launch.
      setQuickStart("meetings", "meetings", false);
      if (statuses.meetings.mode !== "off" && canChangeTool("meetings", false)) {
        updateWorker("tools", async () => setToolActive("meetings", false), { fallback: "workerUnavailable" });
      }
    }
    activeView().querySelector("h1")?.focus({ preventScroll: true });
    // The tour is not offered here: Home's first steps and the guide button of the title bar lead to it when wanted.
    // The update notice waits for the setup guide to close.
    updates.render();
  },
});
const changelog = mountChangelog({ translate, language: preferredLanguage, version: () => runningVersion, onClose: markVersionSeen });
const report = mountReport(translate);
const { openPlace, openRoute, followGuide } = createRouter({
  remote: !!remote,
  openView: id => openView(id),
  openMailbox: (party, name, online) => mailbox.open(party, name, online),
  showDevicesAccess: () => devices.showAccess(),
  showDevice: id => devices.showDevice(id),
  showPermissions: (peer, focus) => devices.showPermissions(peer, focus),
  showMeetingsDownloads: () => meetings.showDownloads(),
  showMeetingsSummaries: () => meetings.showSummaries(),
  showMeetingsPrivacy: () => meetings.showPrivacy(),
  showMeetingsModels: role => meetings.showModels(role),
  selectSettings: tab => settings.select(tab),
  openHelp: id => help.open(id),
  openReport: () => report.open(),
});
if (!remote) {
  // "Abrir" in the floating window brings the panel to the Reuniones view, where the meeting runs.
  void desktop.onMeetingOpen(id => {
    openView("meetings");
    meetings.open(id);
  }).catch(() => {});
  void desktop.onStoppedHiding(() => {
    savedPreferences = { ...savedPreferences, hideWhileSharing: false };
    preferences = { ...preferences, hideWhileSharing: false };
    renderPreferences();
  });
  void desktop.onMeetingsLockOff(() => {
    savedPreferences = { ...savedPreferences, meetings: { ...savedPreferences.meetings, requireTouchId: false } };
    preferences = { ...preferences, meetings: { ...preferences.meetings, requireTouchId: false } };
    renderPreferences();
  });
  void desktop.onLauncherOpenRoute(route => {
    const setup = document.getElementById("onboarding");
    if (setup && !setup.hidden) return;
    openRoute(route);
  }).catch(() => {});
}
const help = mountHelp({ translate, refreshIcons: renderIcons, openView: () => openView("help"), follow: followGuide });
const whiteboard = remote ? undefined : (() => {
  const headerActions = document.createElement("div");
  headerActions.className = "wb-header-actions";
  const headerEl = mountViewHeader("whiteboard", { title: "whiteboard", help: "whiteboard", actions: headerActions });
  return mountWhiteboardLibrary(element("whiteboard-body"), {
    translate,
    refreshIcons: renderIcons,
    headerActions,
    headerEl,
  });
})();
if (whiteboard) {
  void desktop.onWhiteboardLibraryChanged(() => {
    if (activeView().dataset.moduleView === "whiteboard") void whiteboard.refresh(true);
  });
  for (const link of document.querySelectorAll('[data-view="whiteboard"]')) {
    link.addEventListener("click", () => void whiteboard.refresh(false));
  }
}
const guide = remote ? undefined : mountGuide({ translate, refreshIcons: renderIcons, follow: followGuide, read: id => help.open(id) });
const bell = remote ? undefined : mountBell({ translate, language: preferredLanguage, refreshIcons: renderIcons, navigate: openRoute });
if (bell) {
  void desktop.onNotificationOpen(route => {
    if (route === "bell") bell.open();
    else openRoute(route);
  });
}
/** The problem of each view that the bell already has, so a notice that stays open is listed once. */
const recordedFeedback: Partial<Record<FeedbackTarget, string>> = {};
let runningVersion: string | undefined;
/** Records that the user saw the setup or the changes of the running version. */
function markVersionSeen(): void {
  if (runningVersion && !remote) updateChoice("settings", "seenVersion", runningVersion);
}
const updates = mountUpdateNotice({
  translate,
  setNoticeOpen,
  beforeRestart: () => {
    awake.flush();
    return queue;
  },
  moveFocus: () => activeView().querySelector("h1")?.focus({ preventScroll: true }),
  held: () => onboarding.isOpen(),
  showWaiting: waiting => settings.pending("about", waiting ? translate("updates") : ""),
});

const quickTips = mountQuickTips({
  translate,
  startToolsOnLaunch: () => preferences.startToolsOnLaunch,
});
const { quickStartHint } = quickTips;

const proxy = mountProxy({
  openDeviceShare: id => {
    document.querySelector<HTMLButtonElement>('.sidebar [data-view="devices"]')?.click();
    devices.showShare(id);
  },
  translate,
  quickStartHint,
  update: apply => updatePreference("proxy", {
    key: "proxySettings",
    apply: current => ({ ...current, proxy: apply(current.proxy) }),
  }),
  saved: () => queue,
  fail: message => {
    feedback.proxy = message;
    delete dismissedFeedback.proxy;
    renderFeedback();
  },
  refreshIcons: renderIcons,
  // The proxy's role, port, address list, and client commands are kept by the person at the device.
  lockTip: () => remote ? translate(refusal("setProxyRole", undefined, session?.permissions) ?? "localOnly") : undefined,
  // Provider servers hold this device's keys, so only the person there changes or starts them.
  providerLockTip: () => remote ? translate(refusal("saveProviderServer", undefined, session?.permissions) ?? "localOnly") : undefined,
});

const meetings = mountMeetings({
  translate,
  openMeetings: () => openView("meetings"),
  async saveBeforeRecording() {
    const requested = JSON.stringify(preferences.meetings);
    await queue;
    // A failed save rolls the form back. Never capture a different source or share setting than the one just confirmed.
    if (requested !== JSON.stringify(savedPreferences.meetings)) throw "saveFailed";
  },
  language: preferredLanguage,
  refreshIcons: renderIcons,
  remote: !!remote,
  openDevices: () => document.querySelector<HTMLButtonElement>(".sidebar [data-view=\"devices\"]")?.click(),
  update: apply => updatePreference("meetings", {
    key: "meetingsSettings",
    apply: current => ({ ...current, meetings: apply(current.meetings) }),
  }),
  fail: error => {
    feedback.meetings = errorMessage(error, "meetingsNotYet");
    delete dismissedFeedback.meetings;
    renderFeedback();
  },
});

const navigation = mountNavigation({
  translate, openView, openPlace, meetings, remote: !!remote,
  guide: () => help.places(),
  openRoute: route => openRoute(route),
  prepare: async () => { if (!remote && activeView().dataset.moduleView !== "devices") await devices.refresh(); },
});
const devices = mountDevices({
  updateDevices: home.updateDevices,
  translate,
  language: preferredLanguage,
  refreshIcons: renderIcons,
  fail(error) {
    feedback.devices = errorMessage(error, "remoteChangeFailed");
    renderFeedback();
  },
  notify(message) {
    feedback.devices = message;
    renderFeedback();
  },
  openMailbox(party, name, online, trigger) {
    mailbox.open(party, name, online, trigger);
  },
  openRoute: route => openRoute(route),
});
/** The mailbox window. Only the panel has one: a window that controls a device has no mailbox. */
const mailbox = mountMailbox({ translate, language: preferredLanguage, refreshIcons: renderIcons, onChange: () => void devices.readMailboxes(), openRoute });

function renderFeedback(): void {
  const unsupported = accessibility === "unsupported";
  settings.renderPermission();
  setAttribute(noticeAccessibility, "aria-disabled", String(accessibilityOpening));

  const view = activeView();
  renderPermissionMissing();
  // A view that holds several modules (Awake) shows the notice of the first of them that has one.
  const holds = tools.filter(tool => tool.view === view.dataset.moduleView).map(({ id }) => id as FeedbackTarget);
  const target = (holds.find(id => feedback[id] || toolError(id as ToolId) || accessibilityRequestIssue === id
    || (workerAction?.running && workerAction.target === id)) ?? view.dataset.moduleView) as FeedbackTarget;
  const explicit = feedback[target];
  const applying = workerAction?.running && workerAction.target === target;
  const message = applying ? undefined
    : explicit ?? (target !== "tools" && target !== "settings" && target !== "devices" && target !== "help" && target !== "whiteboard" ? toolError(target) : undefined);
  const toolActionFailure = !applying && target === "tools" && !explicit && toolFailures.length > 0;
  const lines: FeedbackLine[] = toolActionFailure ? [...toolFailures] : message ? [{ message }] : [];
  if (accessibilityRequestIssue === target) lines.push({ message: "accessibilityRequestFailed" });

  const title = toolActionFailure ? toolFailureTitle : lines.length && !message ? "accessibility" : target;
  const key = JSON.stringify([title, lines]);
  const open = lines.length > 0 && dismissedFeedback[target] !== key;
  if (dismissedFeedback[target] !== key) delete dismissedFeedback[target];
  if (open) {
    const description = lines.map(({ message, tool }) =>
      tool && tool !== title ? `${translate(tool)} — ${translate(message)}` : translate(message)).join("\n");
    const titleText = translate(title);
    const canOpenAccessibility = !unsupported && lines.some(({ message }) =>
      message === "permissionRequired" || message === "accessibilityRequestFailed");
    const informational = lines.every(({ message }) => calmMessages.has(message));
    if (!canOpenAccessibility && document.activeElement === noticeAccessibility) view.querySelector("h1")?.focus();
    setHidden(noticeAccessibility, !canOpenAccessibility);
    setAttribute(noticeRegion, "data-tone", informational ? "info" : canOpenAccessibility ? "permission" : "error");
    setText(noticeTitle, titleText);
    setText(noticeDescription, description);
    setText(noticeAnnouncement, `${titleText}. ${description}`);
    visibleNotice = { target, key };
    if (bell && !informational && recordedFeedback[target] !== key) {
      recordedFeedback[target] = key;
      void desktop.recordNotification("error", title, { detail: lines[0].message }, target).catch(() => {});
    }
  } else {
    if (lines.length === 0 && recordedFeedback[target]) {
      // The problem is gone, so the bell no longer lists it.
      delete recordedFeedback[target];
      void desktop.dismissNotificationRoute(target, "error").catch(() => {});
    }
    if (noticeRegion.contains(document.activeElement)) view.querySelector("h1")?.focus();
    setText(noticeAnnouncement, "");
    visibleNotice = undefined;
  }
  setNoticeOpen(noticeRegion, open);
  renderBlocks();
}

/** Turns off a control with the reason as its tip. The reason shows on hover and focus, so the control keeps its place. */
function setBlock(control: HTMLElement, reason: Reason | undefined): void {
  if (reason) {
    const tip = translate(reason);
    control.classList.add("reason");
    setAttribute(control, "data-blocked", "");
    setAttribute(control, "data-tip", tip);
    setAttribute(control, "aria-description", tip);
    setAttribute(control, "aria-disabled", "true");
  } else if (control.hasAttribute("data-blocked")) {
    control.classList.remove("reason");
    for (const name of ["data-blocked", "data-tip", "aria-description"]) control.removeAttribute(name);
  }
}

/** The controls that the controlled device will refuse, so the window says so before the click. */
function renderBlocks(): void {
  if (!remote) return;
  for (const power of powerButtons) {
    const tool = power.dataset.toolPower as ToolId;
    setBlock(power, refusal("setToolActive", { tool, active: statuses[tool].mode === "off" }, session?.permissions));
  }
  for (const button of awakeForButtons) setBlock(button, refusal("startCaffeinateFor", undefined, session?.permissions));
  for (const button of [...settings.accessibilityButtons(), noticeAccessibility, ...document.querySelectorAll<HTMLButtonElement>('[data-permission-allow="activity"]')]) {
    if (button) setBlock(button, refusal("requestActivityAccessibility", undefined, session?.permissions));
  }
}

function dismissNotice(): void {
  if (!visibleNotice) return;
  const { target, key } = visibleNotice;
  dismissedFeedback[target] = key;
  renderFeedback();
}

function renderStatus(): void {
  for (const tab of sectionTabs) {
    tab.toggleAttribute("data-running", ready && statuses[tab.dataset.sectionTab as ToolId].mode !== "off");
  }
  for (const button of toolNavButtons) {
    // A section entry shows its dot while any of its modules runs.
    const members = (button.dataset.sectionTools ?? button.dataset.view!).split(" ") as ToolId[];
    const running = ready && members.some(id => statuses[id].mode !== "off");
    button.toggleAttribute("data-running", running);
    if (running) setAttribute(button, "aria-describedby", "tool-running-description");
    else button.removeAttribute("aria-describedby");
  }
  for (const label of statusLabels) {
    const { mode } = statuses[label.dataset.toolStatus as ToolId];
    updateToolStatus(label, mode, translate(mode));
  }
  for (const timer of sessionTimers) {
    const status = statuses[timer.dataset.toolTimer as ToolId];
    setSessionTimer(timer, { elapsed: status.elapsedSeconds, left: status.secondsLeft }, translate);
  }
  renderControls();
  renderFeedback();
  // Inicio's counts and filter of the tools follow their statuses and bolts.
  home.refreshTools();
}

function canChangeTool(id: ToolId, active: boolean): boolean {
  const current = statuses[id];
  return current.supported && (current.mode === "off") === active;
}

function renderControls(): void {
  const unavailable = !loaded || !ready;
  const pending = String(workerAction !== undefined);
  for (const power of powerButtons) {
    const current = statuses[power.dataset.toolPower as ToolId];
    setDisabled(power, unavailable || !current.supported);
    setAttribute(power, "aria-disabled", pending);
    setAttribute(power, "aria-checked", String(current.mode !== "off"));
  }
  for (const button of awakeForButtons) {
    setDisabled(button, unavailable || !statuses.caffeinate.supported);
    setAttribute(button, "aria-disabled", pending);
  }
  for (const toggle of includeSwitches) {
    const tool = toggle.dataset.toolInclude as ToolId;
    setDisabled(toggle, unavailable || !statuses[tool].supported);
    mark(toggle, preferences.quickStart[tool]);
  }
  // Every Quick start switch, the cards built later included, takes its hint here, so a change of the startup setting
  // only changes this attribute and never rebuilds a card.
  quickTips.refreshAll();
  proxy.render(preferences.proxy, statuses.proxy.mode !== "off", loaded);
  devices.render();
  meetings.render(preferences.meetings, !unavailable, statusesKnown ? statuses.meetings.supported : undefined);
  guide?.unsupported("meetings", statusesKnown && !statuses.meetings.supported ? "meetingsUnsupported" : undefined);
  home.render(translate);
  // With no tool marked for Quick start, Inicio says how to mark one instead of showing a button that cannot start anything.
  const selectedNames = quickTools
    .filter(({ id }) => preferences.quickStart[id] || (id === "proxy" && proxy.hasQuickStart()))
    .map(tool => translate(tool.row?.title ?? tool.title));
  const noneMarked = selectedNames.length === 0;
  setText(element("home-quick-selection"), [translate("quickStart"), ...selectedNames].join(" · "));
  homeQuick.toggleAttribute("data-empty", noneMarked);
  element("quick-start-actions").inert = noneMarked;
  if (!workerAction?.keepQuickStartLayout) {
    const canStartSelected = !unavailable &&
      (quickTools.some(({ id }) => preferences.quickStart[id] && canChangeTool(id, true)) || proxy.hasQuickStart());
    const canStopSelected = !unavailable && quickTools.some(({ id }) => preferences.quickStart[id] && canChangeTool(id, false));
    if (canStartSelected) setDisabled(startSelected, false);
    if (canStopSelected) setDisabled(stopSelected, false);
    updateQuickStartMode(canStopSelected ? (canStartSelected ? "mixed" : "stop") : "start");
    setDisabled(startSelected, !canStartSelected);
    setDisabled(stopSelected, !canStopSelected);
  }
  setAttribute(startSelected, "aria-disabled", pending);
  setAttribute(stopSelected, "aria-disabled", pending);

  awake.renderControls(unavailable);
  settings.renderControls();
  renderBlocks();
}

function renderPreferences(previous?: Preferences): void {
  settings.renderPreferences(previous);
  awake.renderPreferences(previous);
  const language = preferredLanguage();
  if (renderedLanguage !== language) {
    // The first words of the page come at once; a later change of language dissolves into the new words.
    const first = renderedLanguage === undefined;
    renderedLanguage = language;
    (first ? (apply: () => void) => apply() : swapPage)(() => applyLanguage(language));
  } else {
    renderControls();
    renderFeedback();
  }
}

/** Sets every word of the page in `language`. */
function applyLanguage(language: Language): void {
  {
    document.documentElement.lang = language;
    // A module may take over a node's words after this list was read (Apps de IA sets its description per tab).
    document.querySelectorAll<HTMLElement>("[data-text]").forEach(node => { if (node.dataset.text) setText(node, translate(node.dataset.text as Message)); });
    const bulk = element("quick-start-actions");
    fitBulkActions(bulk);
    void document.fonts.ready.then(() => fitBulkActions(bulk));
    settings.retranslate();
    document.querySelectorAll<HTMLElement>("[data-label]").forEach(node => setAttribute(node, "aria-label", translate(node.dataset.label as Message)));
    translatedTips().forEach(node => {
      const tip = translate(node.dataset.tipText as Message);
      setAttribute(node, "data-tip", tip);
      // An info icon has no text of its own. A tile keeps its name and gets the tip as its description.
      if (node.classList.contains("option-info")) setAttribute(node, "aria-label", tip);
      else node.querySelector("input")?.setAttribute("aria-description", tip);
    });
    setAttribute(element("tool-navigation"), "aria-label", translate("tools"));
    translateSidebar(translate);
    awake.retranslate();
    progress.renderLabel();
    updates.render();
    if (remote) banner.render();
    onboarding.render();
    changelog.render();
    report.render();
    bell?.render();
    guide?.retranslate();
    help.retranslate();
    whiteboard?.retranslate();
    meetings.retranslate();
    navigation.retranslate();
    renderStatus();
  }
}

/**
 * A piece built after the page was translated (a row of a list, a window's body, a confirm that opens in place) names its
 * words by key (`data-text`, `data-label`, `data-tip-text`, which every builder of src/ui.ts does) and takes them here, in
 * the language that shows now, so a piece never waits for the next change of language.
 */
function translateAdded(root: HTMLElement): void {
  const within = (selector: string): HTMLElement[] => [...(root.matches(selector) ? [root] : []), ...root.querySelectorAll<HTMLElement>(selector)];
  for (const node of within("[data-text]")) if (node.dataset.text) setText(node, translate(node.dataset.text as Message));
  for (const node of within("[data-label]")) if (node.dataset.label) setAttribute(node, "aria-label", translate(node.dataset.label as Message));
  for (const node of within("[data-tip-text]")) {
    const tip = translate(node.dataset.tipText as Message);
    setAttribute(node, "data-tip", tip);
    if (node.classList.contains("option-info")) setAttribute(node, "aria-label", tip);
  }
}
new MutationObserver(records => {
  for (const record of records) for (const node of record.addedNodes) if (node instanceof HTMLElement) translateAdded(node);
}).observe(document.body, { childList: true, subtree: true });

function renderPendingPreferences(): void {
  const previous = preferences;
  preferences = pendingPreferences.reduce((current, change) => change.apply(current), savedPreferences);
  renderPreferences(previous);
}

function setStatuses(current: Statuses, activityAttempted = false): void {
  if (activityAttempted) ++activityResultRevision;
  if (activityAttempted || current.activity.error !== "permissionRequired") {
    activityPermissionErrorRetired = false;
  }
  statusesKnown = true;
  // A device on an older version sends no status for a tool that it does not have, which then shows as unsupported.
  statuses = Object.fromEntries(tools.map(({ id }) => [id, current[id] ?? offStatus])) as Statuses;
}

function refreshAccessibility(): Promise<void> {
  if (accessibilityRefresh) return accessibilityRefresh;
  const revision = activityResultRevision;
  accessibilityRefresh = desktop.getActivityAccessibility()
    .catch(() => "unavailable" as const)
    .then(current => {
      accessibility = current;
      if (current === "granted" && revision === activityResultRevision) {
        activityPermissionErrorRetired = statuses.activity.error === "permissionRequired";
        if (feedback.activity === "permissionRequired") delete feedback.activity;
        toolFailures = toolFailures.filter(({ tool, message }) =>
          tool !== "activity" || message !== "permissionRequired");
        accessibilityRequestIssue = undefined;
      }
      renderFeedback();
    })
    .finally(() => { accessibilityRefresh = undefined; });
  return accessibilityRefresh;
}

const permissionChecks = [
  {
    refresh: refreshAccessibility,
    pending: () => accessibility === "required" || (desktop.showsAccessibility && activeView().dataset.moduleView === "settings") ||
      (statuses.activity.error === "permissionRequired" && !activityPermissionErrorRetired),
  },
];

function refreshPermissions(pendingOnly = false): void {
  for (const permission of permissionChecks) {
    if (!pendingOnly || permission.pending()) void permission.refresh();
  }
}

async function openAccessibility(target: FeedbackTarget, explained = false): Promise<void> {
  // Only the person at the device can answer its system prompt.
  if (remote || accessibilityOpening || accessibility === "unsupported") return;
  // macOS never asks out of the blue: a window says what for first, unless the place already did (the setup guide).
  if (!explained && !(await askKnown("accessibility", translate))) return;
  accessibilityOpening = true;
  renderFeedback();
  try {
    await desktop.requestActivityAccessibility();
    accessibilityRequestIssue = undefined;
    refreshPermissions();
  } catch {
    accessibilityRequestIssue = target;
    delete dismissedFeedback[target];
  } finally {
    accessibilityOpening = false;
    renderFeedback();
  }
}

/** True while a status request waits. The next tick skips, so a slow link never piles requests up. */
let statusPending = false;

async function refreshStatus(): Promise<void> {
  if (workerAction?.running || awake.saving() || statusPending) return;
  const revision = ++statusRevision;
  statusPending = true;
  try {
    const current = await desktop.getStatuses();
    if (revision !== statusRevision) return;
    setStatuses(current);
    if (!ready && (feedback.tools === "workerUnavailable" || feedback.tools === "notPermitted")) delete feedback.tools;
    ready = true;
  } catch (error) {
    if (revision !== statusRevision) return;
    ready = false;
    // A lost link shows in the banner. A device that refuses shows a calm note.
    if (!remote) feedback.tools = "workerUnavailable";
    else if (isLinkError(error)) delete feedback.tools;
    else feedback.tools = errorMessage(error, "workerUnavailable");
  } finally {
    statusPending = false;
  }
  renderStatus();
}

function clearFeedback(target: FeedbackTarget): void {
  delete feedback[target];
  if (target === "tools") toolFailures = [];
  if (target === accessibilityRequestIssue) accessibilityRequestIssue = undefined;
}

type SaveStep = { changed: boolean; send: () => Promise<void>; done: (saved: Preferences) => Preferences };

/** Sends each changed setting as its own request, in a fixed order, and keeps what was saved if a later one fails. */
async function save(next: Preferences): Promise<void> {
  const before = savedPreferences;
  const differs = (pick: (preferences: Preferences) => unknown) =>
    JSON.stringify(pick(next)) !== JSON.stringify(pick(before));
  const choice = <Key extends PreferenceChoice | "activityRun" | "schedule">(
    key: Key, send: (value: Preferences[Key]) => Promise<void>,
  ): SaveStep => ({
    changed: differs(preferences => preferences[key]),
    send: () => send(next[key]),
    done: saved => ({ ...saved, [key]: next[key] }),
  });
  const proxyPart = <Key extends keyof ProxySettings>(
    key: Key, send: (value: ProxySettings[Key]) => Promise<void>,
  ): SaveStep => ({
    changed: differs(preferences => preferences.proxy[key]),
    send: () => send(next.proxy[key]),
    done: saved => ({ ...saved, proxy: { ...saved.proxy, [key]: next.proxy[key] } }),
  });
  const steps: SaveStep[] = [
    choice("language", desktop.saveLanguage),
    choice("theme", desktop.saveTheme),
    choice("activityRun", desktop.saveActivityRun),
    choice("activityAwake", desktop.saveActivityAwake),
    choice("schedule", desktop.saveSchedule),
    ...tools.map(({ id }): SaveStep => ({
      changed: next.quickStart[id] !== before.quickStart[id],
      send: () => desktop.saveQuickStart(id, next.quickStart[id]),
      done: saved => ({ ...saved, quickStart: { ...saved.quickStart, [id]: next.quickStart[id] } }),
    })),
    choice("startToolsOnLaunch", desktop.saveStartToolsOnLaunch),
    choice("hideWhileSharing", desktop.saveHideWhileSharing),
    choice("launcherWhileSharing", enabled => desktop.saveSharingException("launcher", enabled)),
    choice("boardsWhileSharing", enabled => desktop.saveSharingException("boards", enabled)),
    {
      changed: differs(preferences => preferences.meetings),
      send: () => desktop.saveMeetingsSettings(next.meetings),
      done: saved => ({ ...saved, meetings: next.meetings }),
    },
    choice("seenVersion", desktop.saveSeenVersion),
    choice("updateChannel", desktop.saveUpdateChannel),
    choice("autoUpdate", desktop.saveAutoUpdate),
    choice("notifications", desktop.saveNotifications),
    choice("launcherShortcut", async value => { await desktop.saveLauncherShortcut(value); }),
    choice("whiteboardShortcut", async value => { await desktop.saveWhiteboardShortcut(value); }),
    proxyPart("role", desktop.saveProxyRole),
    proxyPart("port", desktop.saveProxyPort),
    proxyPart("remotePower", desktop.saveRemotePower),
    proxyPart("apps", desktop.saveProxyApps),
  ];
  for (const { changed, send, done } of steps) {
    if (!changed) continue;
    await send();
    savedPreferences = done(savedPreferences);
  }
}

function updatePreference(target: FeedbackTarget, change: PreferenceChange): void {
  clearFeedback(target);
  pendingPreferences.push(change);
  // The queue holds this change before the render, so a view that waits for `queue` waits for it too.
  queue = queue.then(async () => {
    try {
      await save(change.apply(savedPreferences));
      if (change.key === "launcherShortcut" || change.key === "whiteboardShortcut") settings.shortcutSaved(change.key);
    } catch (error) {
      const message = errorMessage(error, "saveFailed");
      if (change.key === "launcherShortcut" || change.key === "whiteboardShortcut") {
        settings.shortcutFailed(change.key, message);
      } else if (!pendingPreferences.some(pending => pending !== change && pending.key === change.key)) {
        feedback[target] = message;
        delete dismissedFeedback[target];
      }
    } finally {
      pendingPreferences.shift();
      renderPendingPreferences();
    }
  });
  renderPendingPreferences();
}

function updateChoice<Key extends PreferenceChoice>(
  target: FeedbackTarget, key: Key, value: Preferences[Key],
): void {
  if (preferences[key] !== value) {
    updatePreference(target, { key, apply: current => ({ ...current, [key]: value }) });
  }
}

function updateWorker(
  target: FeedbackTarget,
  action: (requested: Preferences) => Promise<void>,
  { fallback = "saveFailed", keepQuickStartLayout = false }: {
    fallback?: Message;
    keepQuickStartLayout?: boolean;
  } = {},
): void {
  if (!loaded || !ready || workerAction) return;
  const requested = preferences;
  const operation = { target, running: false, keepQuickStartLayout };
  workerAction = operation;
  clearFeedback(target);
  renderControls();
  renderFeedback();
  queue = queue.then(async () => {
    operation.running = true;
    ++statusRevision;
    try {
      await action(requested);
    } catch (error) {
      feedback[target] = errorMessage(error, fallback);
    } finally {
      workerAction = undefined;
      delete dismissedFeedback[target];
      renderPendingPreferences();
      renderStatus();
    }
  });
}

function toolActionLabel(id: ToolId, active: boolean): string {
  return translate(active ? "toolStarting" : "toolStopping").replace("{tool}", translate(id));
}

async function setToolActive(id: ToolId, active: boolean): Promise<void> {
  if (id === "caffeinate" && active) {
    await awake.prepareStart();
  }
  setStatuses(await desktop.setToolActive(id, active), id === "activity" && active);
  if (id === "activity" && active) refreshPermissions();
  // The app keeps Detect meetings as the person left it (`quickStart.meetings`), so the page follows what it saved.
  if (id === "meetings") {
    const on = statuses.meetings.mode !== "off";
    savedPreferences = { ...savedPreferences, quickStart: { ...savedPreferences.quickStart, meetings: on } };
    preferences = { ...preferences, quickStart: { ...preferences.quickStart, meetings: on } };
  }
}
/** The tools of Quick start. Detect meetings is not one: it stays as the person left it. */
const quickTools = tools.filter(({ id }) => id !== "meetings");

async function runToolChanges(ids: readonly ToolId[], active: boolean, failureTitle: Message): Promise<void> {
  toolFailureTitle = failureTitle;
  for (const id of ids) clearFeedback(id);
  await progress.run(ids.map(id => ({
    label: () => toolActionLabel(id, active),
    run: async () => {
      let message: Message | undefined;
      if (!canChangeTool(id, active)) return;
      try {
        await setToolActive(id, active);
        message = toolError(id);
      } catch (error) {
        message = errorMessage(error, active ? startFailures[id] : "workerUnavailable");
      }
      delete dismissedFeedback[id];
      if (message) toolFailures.push({ tool: id, message });
      renderStatus();
    },
  })));
}

let pointerPress: { element: HTMLButtonElement; id: number } | undefined;

function clearPointerPress(): void {
  pointerPress?.element.removeAttribute("data-press-held");
  pointerPress = undefined;
}

for (const type of ["pointerup", "pointercancel"] as const) {
  window.addEventListener(type, event => {
    if (pointerPress?.id === event.pointerId) clearPointerPress();
  }, true);
}
window.addEventListener("blur", clearPointerPress);

for (const button of [startSelected, stopSelected, ...powerButtons]) {
  let releaseFeedback: number | undefined;
  const allowed = () => !button.disabled && button.getAttribute("aria-disabled") !== "true";
  const activationKey = (event: KeyboardEvent) => event.key === " " || event.key === "Enter";
  button.addEventListener("pointerdown", event => {
    if (!allowed() || !event.isPrimary || event.button !== 0) return;
    clearPointerPress();
    pointerPress = { element: button, id: event.pointerId };
    button.setAttribute("data-press-held", "");
  });
  button.addEventListener("keydown", event => {
    if (!activationKey(event)) return;
    if (event.repeat) event.preventDefault();
    if (allowed()) button.setAttribute("data-press-held", "");
  });
  button.addEventListener("keyup", event => {
    if (activationKey(event)) button.removeAttribute("data-press-held");
  });
  button.addEventListener("blur", () => button.removeAttribute("data-press-held"));
  button.addEventListener("click", () => {
    if (!allowed()) return;
    window.clearTimeout(releaseFeedback);
    button.setAttribute("data-press-feedback", "");
    releaseFeedback = window.setTimeout(() => button.removeAttribute("data-press-feedback"), 250);
  });
}

powerButtons.forEach(button => button.addEventListener("click", () => {
  if (button.hasAttribute("data-blocked")) return;
  const id = button.dataset.toolPower as ToolId;
  const active = statuses[id].mode === "off";
  const target = button.closest('[data-module-view="tools"]') ? "tools" : id;
  // Appear active without Accessibility: the permission is explained and asked for, in place of a failed start.
  if (id === "activity" && active && needsAccessibility()) {
    void openAccessibility("activity");
    return;
  }
  updateWorker(target, async requested => {
    if (id === "activity" && active && JSON.stringify(requested.activityRun) !== JSON.stringify(savedPreferences.activityRun)) throw "saveFailed";
    if (target === "tools") {
      await runToolChanges([id], active, id);
      return;
    }
    await progress.run([{
      label: () => id === "caffeinate" && active ? translate("caffeinateStarting") : toolActionLabel(id, active),
      run: async () => {
        await setToolActive(id, active);
        toolFailures = toolFailures.filter(({ tool }) => tool !== id);
        renderStatus();
      },
    }]);
  }, { fallback: active ? startFailures[id] : "workerUnavailable" });
}));
awakeForButtons.forEach(button => button.addEventListener("click", () => {
  if (button.hasAttribute("data-blocked") || button.getAttribute("aria-disabled") === "true") return;
  const seconds = Number(button.dataset.awakeFor);
  // One press turns Keep awake on for that long. The saved settings of the Awake page stay as they are.
  updateWorker("tools", async () => {
    await progress.run([{
      label: () => translate("caffeinateStarting"),
      run: async () => {
        setStatuses(await desktop.startCaffeinateFor(seconds));
        toolFailures = toolFailures.filter(({ tool }) => tool !== "caffeinate");
        renderStatus();
      },
    }]);
  }, { fallback: startFailures.caffeinate });
}));
function setQuickStart(target: FeedbackTarget, id: ToolId, checked: boolean): void {
  updatePreference(target, {
    key: id,
    apply: current => ({ ...current, quickStart: { ...current.quickStart, [id]: checked } }),
  });
}
includeSwitches.forEach(toggle => toggle.addEventListener(toggle instanceof HTMLButtonElement ? "click" : "change", () => {
  const id = toggle.dataset.toolInclude as ToolId;
  const on = toggle instanceof HTMLButtonElement ? !isMarked(toggle) : toggle.checked;
  // A bolt shows its new state at once, as a switch does; a failed save puts it back at the next render.
  mark(toggle, on);
  setQuickStart(toggle.closest('[data-module-view="tools"]') ? "tools" : id, id, on);
}));
function changeSelected(active: boolean): void {
  updateWorker("tools", async requested => {
    if (quickTools.some(({ id }) => requested.quickStart[id] !== savedPreferences.quickStart[id])) throw "saveFailed";
    setStatuses(await desktop.getStatuses());
    const ids = quickTools.filter(({ id }) => requested.quickStart[id] && canChangeTool(id, active)).map(({ id }) => id);
    if (active && ids.includes("activity") && JSON.stringify(requested.activityRun) !== JSON.stringify(savedPreferences.activityRun)) throw "saveFailed";
    await runToolChanges(ids, active, active ? "selectedStartFailed" : "selectedStopFailed");
    if (active) await proxy.launchQuickStart();
    // The applications of other devices marked for Quick start open too. As at launch, one that cannot open stays
    // closed without a notice, and Use here in its row says why.
    if (active && !remote) {
      void desktop.getAppMirrorQuickStart()
        .then(marks => marks.forEach(mark => void desktop.useApplication(mark.id, mark.bundleId).catch(() => undefined)))
        .catch(() => undefined);
    }
  }, { fallback: "workerUnavailable", keepQuickStartLayout: true });
}

startSelected.addEventListener("click", () => changeSelected(true));
stopSelected.addEventListener("click", () => changeSelected(false));
noticeDismiss.addEventListener("click", dismissNotice);
noticeAccessibility.addEventListener("click", () => {
  if (visibleNotice) void openAccessibility(visibleNotice.target);
});
for (const button of document.querySelectorAll<HTMLButtonElement>("[data-view]")) {
  button.addEventListener("click", () => {
    renderFeedback();
    // Opening a place answers what the bell said about it: its problems and its news. A waiting update stays until it
    // installs.
    if (!remote && button.dataset.view) {
      for (const kind of ["error", "info"] as const) void desktop.dismissNotificationRoute(button.dataset.view, kind).catch(() => {});
    }
    if (button.dataset.view === "settings") {
      refreshPermissions();
      settings.refresh();
    }
    if (button.dataset.view === "devices") void devices.refresh();
    else devices.reset();
  });
}
async function refreshSystemLanguage(): Promise<void> {
  const language = await desktop.getSystemLanguage();
  if (language === systemLanguage) return;
  systemLanguage = language;
  renderPreferences(preferences);
}

// The panel is an app, not a page: a right click offers nothing, except the editing menu of a text
// field and Copy for text the person selected.
document.addEventListener("contextmenu", event => {
  const target = event.target instanceof Element ? event.target : null;
  const editable = target?.closest("input, textarea, [contenteditable=\"true\"]");
  const selected = (window.getSelection()?.toString() ?? "") !== "";
  if (!editable && !selected) event.preventDefault();
});
window.addEventListener("languagechange", () => { void refreshSystemLanguage(); });
desktop.onFocus(() => {
  proxy.refresh();
  void meetings.refresh().catch(() => {});
  if (!remote && activeView().dataset.moduleView === "devices") void devices.refresh();
  refreshPermissions();
  void awake.refreshLid();
  if (activeView().dataset.moduleView === "settings") {
    settings.refresh();
  }
  void refreshSystemLanguage();
  if (remote) void refreshViewer();
  else void updates.refresh();
});

/** What the device keeps and what the viewer sees. The language and theme are the viewer's, whatever the device has saved. */
async function readRemote(): Promise<void> {
  const [next, device, viewer] = await Promise.all([
    desktop.getSession(),
    desktop.getPreferences().catch((error: unknown) => {
      if (isLinkError(error)) throw error;
      // A device that does not share its settings still lets this window show its tools.
      return defaults;
    }),
    desktop.getViewer(),
  ]);
  session = next;
  remoteName = next.device.name;
  banner.setSession(next);
  savedPreferences = { ...device, language: viewer.language, theme: viewer.theme };
  settings.setVersion(next.version);
  if (next.system) dropUnsupported(document, next.system);
  if (document.title !== `${remoteName} — Lazy Worker`) document.title = `${remoteName} — Lazy Worker`;
}

/** Reads the session and the settings again after the link came back. A change in progress keeps the settings it has. */
async function reloadRemote(): Promise<void> {
  try {
    const keep = pendingPreferences.length > 0 || awake.editing();
    const before = savedPreferences;
    await readRemote();
    if (keep) savedPreferences = before;
    preferences = pendingPreferences.reduce((current, change) => change.apply(current), savedPreferences);
    renderPreferences(before);
  } catch {
    // The link failed again. The banner says so, and the next return tries again.
  }
}

/** Follows the language and theme of the person here, which can change in the panel while this window is open. */
async function refreshViewer(): Promise<void> {
  const viewer = await desktop.getViewer().catch(() => undefined);
  if (!viewer || (viewer.language === savedPreferences.language && viewer.theme === savedPreferences.theme)) return;
  savedPreferences = { ...savedPreferences, ...viewer };
  renderPendingPreferences();
}

let windowShown = false;

/**
 * Shows the workspace, then asks the app to show the window, which it made hidden so it never shows the page without
 * its styles. Reading the layout makes WebKit apply the styles now. A hidden window can hold back animation frames,
 * so a short timer stands in for the frame. The app shows the window anyway after a few seconds.
 */
function showWorkspace(): void {
  const workspace = element("onboarding").closest<HTMLElement>(".workspace")!;
  delete workspace.dataset.booting;
  if (windowShown) return;
  windowShown = true;
  void workspace.offsetHeight;
  new Promise<void>(resolve => {
    requestAnimationFrame(() => resolve());
    window.setTimeout(resolve, 100);
  }).then(() => windowButtons).then(() => desktop.windowReady()).catch(() => {});
}

/** Opens the window of a device: the first read waits for the link, which can take a few seconds or fail. */
async function loadRemote(): Promise<void> {
  remoteName = await desktop.remoteName();
  banner.render();
  // The window shows at once, with its banner, so a device that does not answer is seen and not a blank panel.
  showWorkspace();
  systemLanguage = await desktop.getSystemLanguage();
  for (;;) {
    try {
      await readRemote();
      preferences = savedPreferences;
      loaded = true;
      return;
    } catch {
      // The banner shows the lost link. The window keeps trying until the device answers.
      await new Promise(resolve => window.setTimeout(resolve, 5000));
    }
  }
}

async function initialize(): Promise<void> {
  settings.renderTheme(false);
  renderStatus();
  if (!remote) {
    void desktop.getVersion().then(version => {
      settings.setVersion(version);
    }).catch(() => {});
  }
  try {
    if (remote) {
      void desktop.getVersion().then(version => banner.setLocalVersion(version)).catch(() => {});
      await loadRemote();
    } else {
      [savedPreferences, systemLanguage] = await Promise.all([
        desktop.getPreferences(),
        desktop.getSystemLanguage(),
      ]);
      preferences = savedPreferences;
      loaded = true;
    }
    awake.load(preferences);
    desktop.startPreviewTools(preferences);
  } catch {
    feedback.tools = "saveFailed";
  }
  renderPreferences();
  // The state of this device is read before the panel shows, so a device that cannot follow meetings never flashes its tabs.
  await meetings.refresh().catch(() => {});
  void awake.refreshLid();
  // The setup guide, What’s new, and the update notice belong to this app, so a window of a device shows none of them.
  if (!remote) {
    void devices.refresh();
    runningVersion = await desktop.getVersion().catch(() => undefined);
    if (await desktop.getFirstRun().catch(() => false)) {
      // Offer detection only on a new, supported device. Even Skip waits until setup closes to start it.
      await refreshStatus();
      if (loaded && ready && statuses.meetings.supported) setQuickStart("meetings", "meetings", true);
      onboarding.open();
    } else if (loaded && runningVersion && preferences.seenVersion !== runningVersion) {
      const news = releasesSince(preferences.seenVersion, runningVersion);
      if (news.length) changelog.open(news);
      else markVersionSeen();
    }
  }
  // The panel stays hidden until here, so a new installation never shows the tools before the setup guide.
  showWorkspace();
  if (!remote) {
    void updates.start();
    void offerDisplayRepair({
      translate,
      held: () => onboarding.isOpen(),
      fail: error => {
        const target = activeView().dataset.moduleView as FeedbackTarget;
        feedback[target] = errorMessage(error, "oldDisplaysFailed");
        delete dismissedFeedback[target];
        renderFeedback();
      },
    });
  }
  if (!ready) await refreshStatus();
  refreshPermissions();
  window.setInterval(() => { void refreshStatus(); }, 1000);
  window.setInterval(() => refreshPermissions(true), 1800);
}

void initialize();
