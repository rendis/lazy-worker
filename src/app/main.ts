import "../ui/style.css";
import "../ui/tips";
import { renderIcons } from "./icons";
import { BELL_AGE_WIDTH, mountBell } from "./bell";
import { guidePlaces, mountGuide, type GuideStep } from "./guide";
import { mountAwake } from "../awake/awake";
import { mountSettings } from "../settings/settings";
import { mountDevices } from "../devices/devices";
import { mountMailbox } from "../devices/mailbox";
import {
  defaults, desktop, offStatus, type ActivityAccessibility, type Preferences, type ProxySettings, type Statuses,
} from "../bridge/desktop";
import { messages, type Language, type Message } from "../i18n/messages";
import { fill, setAttribute, setCollapse, setDisabled, setIconRenderer, setText } from "../ui/dom";
import { mountSegments } from "../ui/segments";
import { fitBulkActions, mountUi } from "../ui/ui";
import { mountSidebar } from "./sidebar";
import { mountNavigation } from "./navigation";
import { mountTools, tools, updateQuickStartMode, updateToolStatus, type ToolId } from "./modules";
import { mountHome } from "../home/home";
import { mountOperationProgress } from "./operation-progress";
import { mountChangelog, releasesSince } from "./changelog";
import { mountOnboarding } from "./onboarding";
import { mountMeetings } from "../meetings/meetings";
import { mountPassThroughCard, mountProxy } from "../ai/proxy";
import { mountRemoteBanner } from "./remote-banner";
import { setHidden, spotlight, swapPage } from "../ui/motion";
import { isLinkError, refusal, type Reason, type Session } from "../bridge/remote";
import { SESSION_WIDTH } from "../ui/time";
import { setSessionTimer } from "../ui/session-timer";
import { mountUpdateNotice } from "./update-notice";

function element<T extends HTMLElement = HTMLElement>(id: string): T {
  return document.getElementById(id) as T;
}

/** Builds every piece the page leaves as a slot, before anything looks for an id. */
mountUi();
setHidden(element("window-titlebar"), !desktop.showWindowTitlebar);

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
const openView = mountTools();
// Inicio leads into the other views; those are made below, and its links run only on a click.
const home = mountHome({
  refreshIcons: () => renderIcons(),
  openMeeting: id => { openView("meetings"); meetings.open(id); },
  showDevice: id => devices.showDevice(id),
  start: () => remote ? undefined : {
    tour: guide?.seen() ?? true,
    quick: preferences.quickStart.activity || preferences.quickStart.caffeinate || preferences.quickStart.proxy,
    accessibility: accessibility === "granted" ? true : accessibility === "required" || accessibility === "unavailable" ? false : undefined,
    meetings: preferences.meetings,
  },
  followStart: step => {
    if (step === "tour") return guide?.tour();
    const places: Record<Exclude<typeof step, "tour">, Omit<GuideStep, "text">> = {
      summaries: { view: "meetings", route: "meetings:downloads" },
      record: { view: "meetings", spot: ".lib-record, [data-meetings-record]" },
      quick: { view: "activity", spot: '[data-module-view="activity"] [data-quick-tip]' },
      accessibility: { view: "settings", press: "#settings-tab-privacy", spot: ".settings-permissions" },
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
}
const startSelected = element<HTMLButtonElement>("start-selected");
const stopSelected = element<HTMLButtonElement>("stop-selected");
const sessionTimers = document.querySelectorAll<HTMLElement>("[data-tool-timer]");
const statusLabels = document.querySelectorAll<HTMLElement>("[data-tool-status]");
const toolNavButtons = document.querySelectorAll<HTMLButtonElement>(".tool-nav-button");
const sectionTabs = document.querySelectorAll<HTMLElement>("[data-section-tab]");
const powerButtons = document.querySelectorAll<HTMLButtonElement>("[data-tool-power]");
const includeSwitches = document.querySelectorAll<HTMLInputElement>("[data-tool-include]");

// The words are looked up at each change of language, so a piece that a module builds later (a builder of `src/ui.ts`) follows it too.
const translatedTips = () => document.querySelectorAll<HTMLElement>("[data-tip-text]");
// A tip inside a label must not switch the option of that label.
translatedTips().forEach(node => {
  if (node.classList.contains("option-info")) node.addEventListener("click", event => event.preventDefault());
});
const main = document.querySelector("main")!;
const noticeRegion = element("notice-region");
const noticeTitle = element("notice-title");
const noticeDescription = element("notice-description");
const noticeAnnouncement = element("notice-announcement");
const noticeAccessibility = element<HTMLButtonElement>("notice-accessibility");
const noticeDismiss = element<HTMLButtonElement>("notice-dismiss");
const permissionRegion = element("permission-notice");
const permissionTitle = element("permission-notice-title");
const permissionAccessibility = element<HTMLButtonElement>("permission-notice-accessibility");
const permissionDismiss = element<HTMLButtonElement>("permission-notice-dismiss");
const permissionWarnings = document.querySelectorAll<HTMLButtonElement>("[data-permission-warning]");
const sharingWarning = document.querySelector<HTMLButtonElement>('[data-permission-warning="hideWhileSharing"]')!;
type FeedbackTarget = ToolId | "tools" | "settings" | "devices";
type FeedbackLine = { message: Message; tool?: ToolId };
type PreferenceChoice = "activityAwake" | "language" | "theme" | "hideWhileSharing" | "startToolsOnLaunch" | "seenVersion" | "notifications" | "updateChannel";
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
  activity: "unsupported", caffeinate: "caffeinateUnsupported", proxy: "proxyUnsupported", meetings: "meetingsUnsupported",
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
let permissionNotice: { trigger: HTMLButtonElement; pinned: boolean } | undefined;
let permissionNoticeDismissal: number | undefined;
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
  showSharingNotice: () => showPermissionNotice(sharingWarning, true),
  openAccessibility: () => { void openAccessibility("settings"); },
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
  if (ready && !supported) return unsupportedTools[tool];
}

function needsAccessibility(): boolean {
  return desktop.showsAccessibility && (accessibility === "required" || accessibility === "unavailable");
}

function setNoticeOpen(region: HTMLElement, open: boolean): void {
  setCollapse(region, open);
  setAttribute(region, "aria-hidden", String(!open));
}

const onboarding = mountOnboarding({
  translate,
  meetings: { settings: () => preferences.meetings },
  accessibility: () => accessibility,
  openAccessibility: () => { void openAccessibility("settings"); },
  onClose: () => {
    markVersionSeen();
    if (preferences.quickStart.meetings && canChangeTool("meetings", true)) {
      updateWorker("tools", async () => {
        if (!savedPreferences.quickStart.meetings) throw "saveFailed";
        await setToolActive("meetings", true);
      }, { fallback: "workerUnavailable" });
    }
    activeView().querySelector("h1")?.focus({ preventScroll: true });
    // A new installation sees what the toolbox has once the setup is done. The tour can be skipped, and always ends by
    // saying where the guide is.
    guide?.tour();
    // The update notice waits for the setup guide to close.
    updates.render();
  },
});
const changelog = mountChangelog({ translate, language: preferredLanguage, version: () => runningVersion, onClose: markVersionSeen });
/** Opens a place of the panel that a notification names. Only the views of this panel are known. */
function openRoute(route: string): void {
  // `mailbox:device:<id>` or `mailbox:peer:<id>` opens that conversation in Devices.
  const box = /^mailbox:(device|peer):([0-9a-f]{32})$/.exec(route);
  if (box && !remote) {
    document.querySelector<HTMLButtonElement>('.sidebar [data-view="devices"]')?.click();
    void desktop.getDevices().then(overview => {
      const id = box[2];
      const named = box[1] === "device"
        ? overview.devices.find(device => device.id === id)
        : overview.thisDevice.controllers.find(controller => controller.id === id);
      if (!named) return;
      const online = box[1] === "device" ? (named as { online: boolean | null }).online === true : null;
      mailbox.open(box[1] === "device" ? { device: id } : { peer: id }, named.name, online);
    }).catch(() => {});
    return;
  }
  // `devices:access` opens this device on Access, where remote access is turned on or protected.
  if (route === "devices:access" && !remote) {
    document.querySelector<HTMLButtonElement>('.sidebar [data-view="devices"]')?.click();
    devices.showAccess();
    return;
  }
  // `meetings:downloads` opens Meetings on its table of jobs, where the downloads run and can be paused or canceled.
  if (route === "meetings:downloads" && !remote) {
    openView("meetings");
    window.setTimeout(() => meetings.showDownloads(), 320);
    return;
  }
  // `meetings:summaries` opens the settings of Meetings on the summaries: who writes them and what happens when a plan has little left.
  if (route === "meetings:summaries" && !remote) {
    openView("meetings");
    window.setTimeout(() => meetings.showSummaries(), 320);
    return;
  }
  if (!/^[a-z]+$/.test(route)) return;
  // Only an update sends people to Settings, and its section is under About.
  if (route === "settings") settings.select("about");
  // A notification of Meetings leads to its library, where Grabar is, also from its settings.
  document.querySelector<HTMLButtonElement>(`.sidebar [data-view="${route}"]`)?.click();
  // The update lights its row once the view and the tab are in, so the eye finds Restart to update.
  if (route === "settings") {
    window.setTimeout(() => spotlight(document.getElementById("settings-update-restart")?.closest<HTMLElement>(".settings-row") ?? document.body), 420);
  }
}
if (!remote) {
  // "Abrir" in the floating window brings the panel to the Reuniones view, where the meeting runs.
  void desktop.onMeetingOpen(id => {
    openView("meetings");
    meetings.open(id);
  }).catch(() => {});
}
/** Opens the place of a step of the guide, presses what leads further in, and lights what the step names. */
function followGuide(step: Omit<GuideStep, "text">): void {
  if (step.route) return openRoute(step.route);
  openPlace(step.view);
  window.setTimeout(() => {
    if (step.press) document.querySelector<HTMLElement>(step.press)?.click();
    const target = step.spot;
    if (target) window.setTimeout(() => spotlight(...document.querySelectorAll<HTMLElement>(target)), step.press ? 320 : 0);
  }, 420);
}
const guide = remote ? undefined : mountGuide({ translate, refreshIcons: renderIcons, follow: followGuide });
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

/** What Quick start turns on for each tool, in the words its tip uses. */
const quickNames: Partial<Record<ToolId, Message>> = { caffeinate: "caffeinate", activity: "activity", proxy: "proxyPassThrough" };
/**
 * What a Quick start control says: with a name, what happens to that thing, by whether it is marked (`on`), the
 * startup setting, and where the person is (in Inicio, "Turn on selected" is on the page).
 */
function quickStartHint(name?: string, on = true): string {
  const launch = preferences.startToolsOnLaunch;
  if (!name) return translate(launch ? "quickStartOnLaunch" : "quickStartOnDemand");
  const key: Message = launch ? (on ? "quickTipOnLaunch" : "quickTipOffLaunch") : (on ? "quickTipOnDemand" : "quickTipOffDemand");
  const home = document.querySelector('[data-module-view="tools"]:not([hidden])') ? "" : translate("quickTipInHome");
  return fill(translate(key), { name, home });
}
const QUICK_TIPS = "[data-quick-start-hint], [data-quick-tip]";
/** Writes the tip of one Quick start control from what it shows now. A pill that says why it is off keeps that. */
function writeQuickTip(node: HTMLElement): void {
  if (node.classList.contains("reason")) return;
  const input = node.querySelector<HTMLInputElement>("input");
  const tool = input?.dataset.toolInclude as ToolId | undefined;
  const toolName = tool && quickNames[tool];
  const labelled = input?.getAttribute("aria-labelledby")?.split(" ").pop();
  const name = node.dataset.quickName || (toolName ? translate(toolName) : labelled ? document.getElementById(labelled)?.textContent?.trim() : undefined);
  setAttribute(node, node.hasAttribute("data-quick-tip") ? "data-tip" : "data-quick-start-hint", quickStartHint(name, input?.checked ?? true));
}
// A control whose module drew it since the last render, or whose switch just moved, says the truth when looked at.
for (const type of ["pointerover", "focusin", "change"] as const) {
  document.addEventListener(type, event => {
    const node = event.target instanceof Element ? event.target.closest<HTMLElement>(QUICK_TIPS) : null;
    if (node) writeQuickTip(node);
  }, true);
}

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

/** Opens a view by the name of its section in the page: a tool's view, or a place of the sidebar. */
function openPlace(view: string): void {
  if (tools.some(tool => tool.id === view)) openView(view as ToolId);
  else document.querySelector<HTMLButtonElement>(`.sidebar [data-view="${view}"]`)?.click();
}
const navigation = mountNavigation({
  translate, openView, openPlace, meetings, remote: !!remote,
  guide: () => remote ? [] : guidePlaces(translate),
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
});
/** The mailbox window. Only the panel has one: a window that controls a device has no mailbox. */
const mailbox = mountMailbox({ translate, language: preferredLanguage, refreshIcons: renderIcons, onChange: () => void devices.readMailboxes() });

function renderFeedback(): void {
  const unsupported = accessibility === "unsupported";
  settings.renderPermission();
  setAttribute(noticeAccessibility, "aria-disabled", String(accessibilityOpening));

  const view = activeView();
  renderPermissionNotice(view);
  // A view that holds several modules (Awake) shows the notice of the first of them that has one.
  const holds = tools.filter(tool => tool.view === view.dataset.moduleView).map(({ id }) => id as FeedbackTarget);
  const target = (holds.find(id => feedback[id] || toolError(id as ToolId) || accessibilityRequestIssue === id
    || (workerAction?.running && workerAction.target === id)) ?? view.dataset.moduleView) as FeedbackTarget;
  const explicit = feedback[target];
  const applying = workerAction?.running && workerAction.target === target;
  const message = applying ? undefined
    : explicit ?? (target !== "tools" && target !== "settings" && target !== "devices" ? toolError(target) : undefined);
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
  for (const button of [settings.accessibilityButton, noticeAccessibility, permissionAccessibility]) {
    setBlock(button, refusal("requestActivityAccessibility", undefined, session?.permissions));
  }
}

function renderPermissionNotice(view = activeView()): void {
  const missingPermission = needsAccessibility();
  if (!missingPermission || permissionNotice?.trigger.closest("[data-module-view]") !== view) {
    permissionNotice = undefined;
  }
  const trigger = permissionNotice?.trigger;
  if (trigger) {
    setText(permissionTitle, translate(trigger.dataset.permissionWarning as Message));
  } else if (permissionRegion.contains(document.activeElement)) {
    view.querySelector("h1")?.focus({ preventScroll: true });
  }
  setNoticeOpen(permissionRegion, Boolean(trigger));
  setAttribute(permissionAccessibility, "aria-disabled", String(accessibilityOpening));
  for (const button of permissionWarnings) {
    setHidden(button, !missingPermission);
    setAttribute(button, "aria-expanded", String(trigger === button));
  }
  positionPermissionNotice();
}

function positionPermissionNotice(): void {
  const anchor = permissionNotice?.trigger;
  if (!anchor) return;
  const bounds = anchor.getBoundingClientRect();
  const viewport = document.documentElement;
  const gutter = 8;
  const gap = 6;
  const topEdge = Math.max(0, main.getBoundingClientRect().top);
  if (bounds.bottom <= topEdge || bounds.top >= viewport.clientHeight) {
    dismissPermissionNotice();
    return;
  }

  const below = viewport.clientHeight - bounds.bottom - gap - gutter;
  const above = bounds.top - gap - topEdge - gutter;
  const height = permissionRegion.scrollHeight + permissionRegion.offsetHeight - permissionRegion.clientHeight;
  const placeBelow = height <= below || below >= above;
  const available = Math.max(0, placeBelow ? below : above);
  const top = placeBelow ? bounds.bottom + gap : bounds.top - gap - Math.min(height, available);
  const left = Math.max(gutter, Math.min(bounds.left, viewport.clientWidth - permissionRegion.offsetWidth - gutter));
  permissionRegion.style.setProperty("--anchor-top", `${top}px`);
  permissionRegion.style.setProperty("--anchor-left", `${left}px`);
  permissionRegion.style.setProperty("--anchor-height", `${available}px`);
}

function showPermissionNotice(trigger: HTMLButtonElement, pinned = false): void {
  if (!needsAccessibility()) return;
  window.clearTimeout(permissionNoticeDismissal);
  if (permissionNotice?.trigger === trigger && !pinned) {
    positionPermissionNotice();
    return;
  }
  permissionNotice = { trigger, pinned };
  renderPermissionNotice();
  if (pinned && permissionNotice) permissionAccessibility.focus({ preventScroll: true });
}

function schedulePermissionNoticeDismissal(): void {
  window.clearTimeout(permissionNoticeDismissal);
  permissionNoticeDismissal = window.setTimeout(() => {
    const notice = permissionNotice;
    if (!notice || notice.pinned ||
        notice.trigger.matches(":hover, :focus") || permissionRegion.matches(":hover, :focus-within")) return;
    dismissPermissionNotice();
  }, 300);
}

function dismissPermissionNotice(restoreFocus = false): void {
  const trigger = permissionNotice?.trigger;
  if (!trigger) return;
  if (permissionRegion.contains(document.activeElement)) {
    if (restoreFocus) trigger.focus({ preventScroll: true });
    else (document.activeElement as HTMLElement).blur();
  }
  window.clearTimeout(permissionNoticeDismissal);
  permissionNotice = undefined;
  renderPermissionNotice();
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
  for (const toggle of includeSwitches) {
    const tool = toggle.dataset.toolInclude as ToolId;
    setDisabled(toggle, unavailable || !statuses[tool].supported);
    if (toggle.checked !== preferences.quickStart[tool]) toggle.checked = preferences.quickStart[tool];
  }
  // Every Quick start switch, the cards built later included, takes its hint here, so a change of the startup setting
  // only changes this attribute and never rebuilds a card.
  for (const node of document.querySelectorAll<HTMLElement>(QUICK_TIPS)) writeQuickTip(node);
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
    bell?.render();
    guide?.retranslate();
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
    pending: () => accessibility === "required" || (desktop.macApp && activeView().dataset.moduleView === "settings") ||
      (statuses.activity.error === "permissionRequired" && !activityPermissionErrorRetired),
  },
];

function refreshPermissions(pendingOnly = false): void {
  for (const permission of permissionChecks) {
    if (!pendingOnly || permission.pending()) void permission.refresh();
  }
}

async function openAccessibility(target: FeedbackTarget): Promise<void> {
  // Only the person at the device can answer its system prompt.
  if (remote || accessibilityOpening || accessibility === "unsupported") return;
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
    {
      changed: differs(preferences => preferences.meetings),
      send: () => desktop.saveMeetingsSettings(next.meetings),
      done: saved => ({ ...saved, meetings: next.meetings }),
    },
    choice("seenVersion", desktop.saveSeenVersion),
    choice("updateChannel", desktop.saveUpdateChannel),
    choice("notifications", desktop.saveNotifications),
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
    } catch (error) {
      if (!pendingPreferences.some(pending => pending !== change && pending.key === change.key)) {
        feedback[target] = errorMessage(error, "saveFailed");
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
  if (id === "activity" && active && needsAccessibility()) {
    const warning = button.closest("[data-module-view]")?.querySelector<HTMLButtonElement>('[data-permission-warning="activity"]');
    if (warning) {
      showPermissionNotice(warning, true);
      return;
    }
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
function setQuickStart(target: FeedbackTarget, id: ToolId, checked: boolean): void {
  updatePreference(target, {
    key: id,
    apply: current => ({ ...current, quickStart: { ...current.quickStart, [id]: checked } }),
  });
}
includeSwitches.forEach(toggle => toggle.addEventListener("change", () => {
  const id = toggle.dataset.toolInclude as ToolId;
  setQuickStart(toggle.closest('[data-module-view="tools"]') ? "tools" : id, id, toggle.checked);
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
for (const button of permissionWarnings) {
  button.addEventListener("pointerenter", event => {
    if (event.pointerType !== "touch") showPermissionNotice(button);
  });
  button.addEventListener("focus", () => showPermissionNotice(button));
  button.addEventListener("click", () => showPermissionNotice(button, true));
  button.addEventListener("pointerleave", schedulePermissionNoticeDismissal);
  button.addEventListener("blur", schedulePermissionNoticeDismissal);
  button.addEventListener("keydown", event => {
    if (event.key !== "Tab" || event.shiftKey || button.getAttribute("aria-expanded") !== "true") return;
    event.preventDefault();
    permissionAccessibility.focus({ preventScroll: true });
  });
}
permissionRegion.addEventListener("pointerenter", () => window.clearTimeout(permissionNoticeDismissal));
permissionRegion.addEventListener("pointerleave", schedulePermissionNoticeDismissal);
permissionRegion.addEventListener("focusout", schedulePermissionNoticeDismissal);
window.addEventListener("resize", positionPermissionNotice);
window.addEventListener("scroll", positionPermissionNotice, { capture: true, passive: true });
function dismissPermissionNoticeOutside(event: Event): void {
  const trigger = permissionNotice?.trigger;
  const target = event.target;
  if (trigger && target instanceof Node && !trigger.contains(target) && !permissionRegion.contains(target)) {
    dismissPermissionNotice();
  }
}
document.addEventListener("click", dismissPermissionNoticeOutside, true);
document.addEventListener("focusin", dismissPermissionNoticeOutside);
document.addEventListener("keydown", event => {
  if (event.key === "Escape") dismissPermissionNotice(true);
});
permissionDismiss.addEventListener("click", () => dismissPermissionNotice(true));
permissionAccessibility.addEventListener("click", () => {
  dismissPermissionNotice(true);
  void openAccessibility(activeView().dataset.moduleView as FeedbackTarget);
});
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
  if (!remote) void updates.start();
  if (!ready) await refreshStatus();
  refreshPermissions();
  window.setInterval(() => { void refreshStatus(); }, 1000);
  window.setInterval(() => refreshPermissions(true), 1800);
}

void initialize();
