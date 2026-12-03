import "../ui/style.css";
import "../ui/tips";
import {
  Activity, AlignLeft, AppWindow, AudioLines, ArrowLeft, ArrowRight, ArrowUpRight, ArrowUpDown, ChevronLeft, Ellipsis, FolderInput, Funnel, MessageSquareText, NotebookPen, Scissors, Type, Bell, BellOff, Bookmark, Bot, Box, Brain, Building2, Calendar, CalendarClock, CalendarDays, Check, ChevronDown, ChevronRight, Circle, CircleAlert, CircleCheck, CircleDot, CircleHelp, CircleMinus,
  CirclePlay, CirclePlus, CircleStop, CircleX, Clock, Cloud, Code, Coffee, Columns2, Contrast, Copy, Cpu, Database, Download, ExternalLink, Eye, EyeOff, Fingerprint, File as FileIcon, FileArchive, FileImage, FileText, Folder,
  FolderKey, FolderOpen, FolderPlus, FolderUp, Globe, Hand, HardDrive, Hash, History, Hourglass, House, IdCard, Image as ImageIcon, Inbox, Infinity as InfinityIcon, Info, KeyRound, KeySquare, Languages, Laptop, LaptopMinimal,
  Layers, LayoutGrid, Link, List, ListChecks, ListPlus, LoaderCircle, Lock, LockKeyhole, LockKeyholeOpen, LogIn, LogOut, Mail, Maximize2, Megaphone, MessageSquare, Mic, Minimize2, Monitor, MonitorSmartphone, MonitorUp, Moon, MousePointer2, Network,
  PanelLeftClose, PanelLeftOpen, Paperclip, Pause, Pencil, PictureInPicture2, Pin, PinOff, Play, PlugZap, Plus, Power, Radio, Receipt, RefreshCw, Repeat, Rocket, RotateCcw, Route, ScrollText, Search, Send, Server, Settings, Share2, Shield, ShieldCheck, ShieldOff,
  SlidersHorizontal, Sparkles, Square, SquareArrowOutUpRight, SquareTerminal, Sun, Sunrise, Sunset, Tag, Terminal, Timer, Trash2, TriangleAlert, Upload, UserMinus, UserRound, Users, Volume2, X, Zap,
  createIcons,
} from "lucide";
import { BELL_AGE_WIDTH, mountBell } from "./bell";
import { mountCaffeinateForm } from "../awake/caffeinate-form";
import { incompleteRunFor, mountRunFor, type RunForControl } from "../ui/run-for";
import { mountDevices } from "../devices/devices";
import { mountMailbox } from "../devices/mailbox";
import {
  defaults, desktop, offStatus, type ActivityAccessibility, type LidMode, type LidStatus, type CaffeinateSettings, type Preferences, type RunFor,
  type NotificationMode, type NotificationPermission, type ProxySettings, type SoundName, type Statuses, type Theme,
} from "../bridge/desktop";
import { messages, type Language, type Message } from "../i18n/messages";
import { setAttribute, setCollapse, setIconRenderer, setText } from "../ui/dom";
import { mountSegments } from "../ui/segments";
import { copyButton, mountUi } from "../ui/ui";
import { tabset } from "../ui/tabs";
import { mountSidebar } from "./sidebar";
import { mountTools, tools, updateQuickStartMode, updateToolStatus, type ToolId } from "./modules";
import { mountHome } from "../home/home";
import { mountOperationProgress } from "./operation-progress";
import { mountChangelog, releasesSince } from "./changelog";
import { mountOnboarding } from "./onboarding";
import { mountMeetings } from "../meetings/meetings";
import { mountPassThroughCard, mountProxy } from "../ai/proxy";
import { mountRemoteBanner } from "./remote-banner";
import { setHidden, swapPage } from "../ui/motion";
import { isLinkError, refusal, type Reason, type Session } from "../bridge/remote";
import { SESSION_WIDTH, formatSession } from "../ui/time";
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
mountTools();
const home = mountHome(() => renderIcons());
const homeQuick = document.getElementById("home-quick")!;
mountPassThroughCard();
function renderIcons(): void {
  createIcons({
    icons: {
      Activity, AlignLeft, AppWindow, AudioLines, ArrowLeft, ArrowRight, ArrowUpRight, ArrowUpDown, ChevronLeft, Ellipsis, FolderInput, Funnel, MessageSquareText, NotebookPen, Scissors, Type, Bell, BellOff, Bookmark, Bot, Box, Brain, Building2, Calendar, CalendarClock, CalendarDays, Check, ChevronDown, ChevronRight, Circle, CircleAlert, CircleCheck, CircleDot, CircleHelp,
      CircleMinus, CirclePlay, CirclePlus, CircleStop, CircleX, Clock, Cloud, Code, Coffee, Columns2, Contrast, Copy, Cpu, Database, Download, ExternalLink, Eye, EyeOff, Fingerprint, File: FileIcon, FileArchive, FileImage, FileText,
      Folder, FolderKey, FolderOpen, FolderPlus, FolderUp, Globe, Hand, HardDrive, Hash, History, Hourglass, House, IdCard, Image: ImageIcon, Inbox, Infinity: InfinityIcon, Info, KeyRound, KeySquare, Languages, Laptop,
      LaptopMinimal, Layers, LayoutGrid, Link, List, ListChecks, ListPlus, LoaderCircle, Lock, LockKeyhole, LockKeyholeOpen, LogIn, LogOut, Mail, Maximize2, Megaphone, MessageSquare, Mic, Minimize2, Monitor, MonitorSmartphone, MonitorUp, Moon,
      MousePointer2, Network, PanelLeftClose, PanelLeftOpen, Paperclip, Pause, Pencil, PictureInPicture2, Pin, PinOff, Play, PlugZap, Plus, Power, Radio, Receipt, RefreshCw, Repeat, Rocket, RotateCcw, Route, ScrollText, Search, Send, Server, Settings, Share2,
      Shield, ShieldCheck, ShieldOff, SlidersHorizontal, Sparkles, Square, SquareArrowOutUpRight, SquareTerminal, Sun, Sunrise, Sunset, Tag, Terminal, Timer, Trash2, TriangleAlert, Upload, UserMinus,
      UserRound, Users, Volume2, X, Zap,
    },
    attrs: { "aria-hidden": "true", "stroke-width": 1.75 },
  });
}
const caffeinate = mountCaffeinateForm();
const scheduleForm = element<HTMLFormElement>("schedule-form");
const activityRun = mountRunFor({
  host: element("activity-run-for"), id: "activity", offers: ["untilStopped", "timer", "process", "schedule"], schedule: scheduleForm,
  onChange: () => queueActivityRun(activityRun),
});
// The setup guide asks only the simple choices. It saves through the same setting.
const onboardingRun = mountRunFor({
  host: element("onboarding-run-for"), id: "onboarding", offers: ["untilStopped", "timer"], label: "onboardingDuration",
  onChange: () => queueActivityRun(onboardingRun),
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
const activityAwake = element("activity-awake");
const activityAwakeChoices = activityAwake.querySelectorAll<HTMLInputElement>("input");
const activityPower = element<HTMLButtonElement>("power");
const scheduleState = element("schedule-state");
const start = element<HTMLInputElement>("start");
const end = element<HTMLInputElement>("end");
const startSelected = element<HTMLButtonElement>("start-selected");
const stopSelected = element<HTMLButtonElement>("stop-selected");
const sessionTimers = document.querySelectorAll<HTMLElement>("[data-tool-timer]");
const statusLabels = document.querySelectorAll<HTMLElement>("[data-tool-status]");
const toolNavButtons = document.querySelectorAll<HTMLButtonElement>(".tool-nav-button");
const sectionTabs = document.querySelectorAll<HTMLElement>("[data-section-tab]");
const powerButtons = document.querySelectorAll<HTMLButtonElement>("[data-tool-power]");
const awakeRings = document.querySelectorAll<HTMLElement>("[data-tool-ring]");
const includeSwitches = document.querySelectorAll<HTMLInputElement>("[data-tool-include]");
const quickStartHints = document.querySelectorAll<HTMLElement>("[data-quick-start-hint]");
const languageButtons = document.querySelectorAll<HTMLButtonElement>("[data-language]");
const themeButtons = document.querySelectorAll<HTMLButtonElement>("[data-theme-choice]");
/** How much of the desktop shows through the glass, in percent of tint: a choice of this viewer, kept where
    public/boot.js reads it before the first paint. The glass follows the slider as it moves. */
// The setup guide has the same slider, and the two move together.
const glassLevels = document.querySelectorAll<HTMLInputElement>("input.glass-level");
{
  const current = parseFloat(document.documentElement.style.getPropertyValue("--glass-alpha"));
  const draw = (value: number): void => {
    document.documentElement.style.setProperty("--glass-alpha", String(value / 100));
    for (const slider of glassLevels) {
      if (slider.value !== String(value)) slider.value = String(value);
      slider.style.setProperty("--fill", `${((value - Number(slider.min)) / (Number(slider.max) - Number(slider.min))) * 100}%`);
    }
  };
  for (const slider of glassLevels) {
    slider.addEventListener("input", () => draw(Number(slider.value)));
    slider.addEventListener("change", () => {
      try { localStorage.setItem("lazy-worker-glass", slider.value); } catch { /* The choice lasts until the window closes. */ }
    });
  }
  draw(Number.isFinite(current) ? Math.round(current * 100) : Number(glassLevels[0]?.value ?? 76));
}
const notificationModeButtons = document.querySelectorAll<HTMLButtonElement>("[data-notification-mode]");
const soundNameButtons = document.querySelectorAll<HTMLButtonElement>("[data-sound-name]");
const notificationSound = element<HTMLInputElement>("notification-sound");
const notificationSoundSection = element("notification-sound-section");
const notificationPermission = element("notification-permission");
const notificationPermissionBox = element("notification-permission-box");
const notificationPermissionText = element("notification-permission-text");
const notificationPermissionAction = element<HTMLButtonElement>("notification-permission-action");
/** Whether macOS lets the app show banners, as last read. */
let notificationPermissionState: NotificationPermission = "unknown";
const notificationSoundPlay = element<HTMLButtonElement>("notification-sound-play");
/** A section of Settings whose content waits for the person carries the pending dot on its tab, with its word for assistive technology. */
function sectionPending(id: "notifications" | "privacy" | "about", text: string): void {
  settingsTabs.summary(id, text, text ? "pending" : false);
}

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
const accessibilityStatus = element("accessibility-status");
const settingsAccessibility = element<HTMLButtonElement>("settings-accessibility");
const settingsButton = element<HTMLButtonElement>("settings-button");
const settingsPreferences = element("settings-preferences");
const settingsPermissionDot = element("settings-permission-dot");
const settingsPermissionState = element("settings-permission-state");
const permissionFeatures = element("permission-features");
const loginLaunch = element<HTMLInputElement>("login-launch");
const startToolsOnLaunch = element<HTMLInputElement>("start-tools-on-launch");
const hideWhileSharing = element<HTMLInputElement>("hide-while-sharing");
const permissionWarnings = document.querySelectorAll<HTMLButtonElement>("[data-permission-warning]");
const activityWarning = document.querySelector<HTMLButtonElement>('[data-permission-warning="activity"]')!;
const sharingWarning = document.querySelector<HTMLButtonElement>('[data-permission-warning="hideWhileSharing"]')!;
setHidden(element("settings-presentation"), !desktop.showPresentationPrivacy);
setHidden(element("login-launch-setting"), !desktop.macApp);
type FeedbackTarget = ToolId | "tools" | "settings" | "devices";
type FeedbackLine = { message: Message; tool?: ToolId };
type PreferenceChoice = "activityAwake" | "language" | "theme" | "hideWhileSharing" | "startToolsOnLaunch" | "seenVersion" | "notifications";
type PreferenceChange = {
  key: PreferenceChoice | ToolId | "proxySettings" | "meetingsSettings" | "activityRun" | "schedule";
  apply: (current: Preferences) => Preferences;
};
/** The notices that report no failure: a saved change, and a request that another device keeps for itself. */
const calmMessages = new Set<Message>([
  "saved", "forgetRemoveThere", "localOnly", "notPermitted", "lidNeedsLocalPermission", "remoteLost", "meetingsNotYet",
]);
const accessibilityLabels: Record<ActivityAccessibility, Message> = {
  granted: "accessibilityGranted",
  required: "accessibilityRequired",
  unsupported: "accessibilityUnsupported",
  unavailable: "accessibilityUnavailable",
};

let savedPreferences = defaults;
let preferences = savedPreferences;
const systemAppearance = window.matchMedia("(prefers-color-scheme: dark)");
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
let loginLaunchPending = false;
let accessibilityRequestIssue: FeedbackTarget | undefined;
let permissionNotice: { trigger: HTMLButtonElement; pinned: boolean } | undefined;
let permissionNoticeDismissal: number | undefined;
let activityResultRevision = 0;
let activityPermissionErrorRetired = false;

let caffeinateSaveDelay: number | undefined;
let caffeinateEditRevision = 0;
let caffeinateSaving = false;

function preferredLanguage(): Language {
  return preferences.language === "system" ? systemLanguage : preferences.language;
}

function translate(key: Message): string {
  const text = messages[preferredLanguage()][key];
  // In a window that controls a device, `{name}` is that device. No other text has one there.
  return remote ? text.split("{name}").join(remoteName) : text;
}

/** Settings is a tab bar over one pane of rows per section. A local-only section, hidden in a window that controls another device, gets no tab. */
const settingsTabs = tabset({
  id: "settings", label: translate("settings"), labelKey: "settings", translate, natural: true, summaries: true, className: "settings-tabs",
  tabs: [
    { id: "general", title: "settingsGeneral", panel: element("settings-panel-general") },
    { id: "notifications", title: "notifications", panel: element("settings-panel-notifications") },
    { id: "privacy", title: "settingsPrivacy", panel: element("settings-panel-privacy") },
    { id: "about", title: "settingsAbout", panel: element("settings-panel-about") },
  ],
});
// Each tab is as wide as its words, and the pill follows the chosen one.
settingsTabs.bar.toggleAttribute("data-fit", true);
settingsPreferences.prepend(settingsTabs.bar, settingsTabs.panels);

function errorMessage(error: unknown, fallback: Message): Message {
  if (remote && isLinkError(error)) return "remoteLost";
  return typeof error === "string" && Object.prototype.hasOwnProperty.call(messages.en, error)
    ? error as Message : fallback;
}



function setDisabled(control: HTMLButtonElement | HTMLInputElement | HTMLSelectElement, disabled: boolean): void {
  if (control.disabled !== disabled) control.disabled = disabled;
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
  accessibility: () => accessibility,
  openAccessibility: () => { void openAccessibility("settings"); },
  onClose: () => {
    markVersionSeen();
    // The update notice waits for the setup guide to close.
    updates.render();
  },
});
const caffeinateCopy = copyButton({
  label: messages.en.copyCommand, attributes: { "data-label": "copyCommand", id: "caffeinate-copy" },
  copy: () => desktop.copyText(element("caffeinate-preview").textContent ?? ""),
});
caffeinateCopy.root.dataset.tipText = "copyCommand";
element("caffeinate-copy").replaceWith(caffeinateCopy.root);
const lidModes = element("caffeinate-lid");
const lidChoices = [...lidModes.querySelectorAll<HTMLInputElement>("input")];
const lidCollapse = element("caffeinate-lid-collapse");
const lidNote = element("lid-note");
const lidNotes: Record<Exclude<LidMode, "sleep">, Message> = { charger: "caffeinateLidChargerNote", always: "caffeinateLidAlwaysNote" };
let lidStatus: LidStatus | undefined;
let lidPending: LidMode | undefined;
function renderLid(): void {
  // A Mac that already stays awake shows that choice, whatever is saved.
  // While macOS asks for the password, the row shows the requested choice.
  const shown = lidPending ?? (lidStatus?.external ? "always" : preferences.lidAwake);
  for (const choice of lidChoices) {
    choice.checked = choice.value === shown;
    setDisabled(choice, !loaded || lidPending !== undefined || !lidStatus?.supported);
  }
  lidModes.dataset.selection = shown;
  // The note keeps its last text while it closes.
  if (shown !== "sleep") setText(lidNote, translate(lidStatus?.external && !lidPending ? "caffeinateLidExternalNote" : lidNotes[shown]));
  element("lid-note-box").toggleAttribute("data-warning", shown === "always");
  lidCollapse.toggleAttribute("data-open", shown !== "sleep");
  lidCollapse.inert = shown === "sleep";
}
async function refreshLid(): Promise<void> {
  if (lidPending) return;
  lidStatus = await desktop.getLidStatus().catch(() => lidStatus);
  renderLid();
}
async function chooseLid(mode: LidMode): Promise<void> {
  lidPending = mode;
  clearFeedback("caffeinate");
  renderLid();
  try {
    lidStatus = await desktop.setLidMode(mode);
    preferences = { ...preferences, lidAwake: mode };
    savedPreferences = { ...savedPreferences, lidAwake: mode };
  } catch (error) {
    // A canceled password prompt leaves the choice as it was, with no error.
    if (error !== "lidAuthorizationCanceled") feedback.caffeinate = errorMessage(error, "lidAuthorizationFailed");
  } finally {
    lidPending = undefined;
    renderLid();
    renderFeedback();
  }
}
lidModes.addEventListener("input", event => {
  event.stopPropagation();
  void chooseLid((event.target as HTMLInputElement).value as LidMode);
});
const changelog = mountChangelog({ translate, language: preferredLanguage, onClose: markVersionSeen });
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
  if (!/^[a-z]+$/.test(route)) return;
  // Only an update sends people to Settings, and its section is under About.
  if (route === "settings") settingsTabs.select("about");
  document.querySelector<HTMLButtonElement>(`.sidebar [data-view="${route}"]`)?.click();
}
if (!remote) {
  // "Abrir" in the floating window brings the panel to the Reuniones view, where the meeting runs.
  void desktop.onMeetingOpen(id => {
    openRoute("meetings");
    meetings.open(id);
  }).catch(() => {});
}
const bell = remote ? undefined : mountBell({ translate, language: preferredLanguage, refreshIcons: renderIcons, navigate: openRoute });
if (bell) {
  void desktop.onNotificationOpen(route => {
    if (route === "bell") bell.open();
    else openRoute(route);
  });
}
/** The problem of each view that the bell already has, so a notice that stays open is listed once. */
const recordedFeedback: Partial<Record<FeedbackTarget, string>> = {};
element("changelog-open").addEventListener("click", event => changelog.open(undefined, event.currentTarget as HTMLElement));
let runningVersion: string | undefined;
/** Records that the user saw the setup or the changes of the running version. */
function markVersionSeen(): void {
  if (runningVersion && !remote) updateChoice("settings", "seenVersion", runningVersion);
}
const updates = mountUpdateNotice({
  translate,
  setNoticeOpen,
  beforeRestart: () => {
    flushCaffeinateAutosave();
    return queue;
  },
  moveFocus: () => activeView().querySelector("h1")?.focus({ preventScroll: true }),
  held: () => onboarding.isOpen(),
  showWaiting: waiting => sectionPending("about", waiting ? translate("updates") : ""),
});

function quickStartHint(): string {
  return translate(preferences.startToolsOnLaunch ? "quickStartOnLaunch" : "quickStartOnDemand");
}

const proxy = mountProxy({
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

const devices = mountDevices({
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
  const permissionPending = desktop.showsAccessibility && accessibility === "required";
  settingsPreferences.toggleAttribute("data-permission-pending", permissionPending);
  settingsPreferences.toggleAttribute("data-permission-granted", accessibility === "granted");
  setHidden(settingsPermissionDot, !permissionPending);
  sectionPending("privacy", permissionPending ? translate("accessibilityPending") : "");
  setHidden(settingsPermissionState, !permissionPending);
  setHidden(permissionFeatures, !permissionPending);
  if (permissionPending) setAttribute(settingsButton, "aria-describedby", settingsPermissionState.id);
  else settingsButton.removeAttribute("aria-describedby");
  hideWhileSharing.checked = preferences.hideWhileSharing && (!desktop.macApp || accessibility === "granted");
  setDisabled(hideWhileSharing, !loaded || (desktop.macApp &&
    (accessibility === undefined || unsupported || accessibilityOpening)));
  setText(accessibilityStatus, translate(accessibility ? accessibilityLabels[accessibility] : "accessibilityChecking"));
  setDisabled(settingsAccessibility, accessibility === undefined || unsupported);
  // Teal while the permission waits, the action to take; outlined once it is granted.
  settingsAccessibility.classList.toggle("outline", accessibility === "granted");
  setAttribute(settingsAccessibility, "aria-disabled", String(accessibilityOpening || settingsAccessibility.disabled));
  setAttribute(noticeAccessibility, "aria-disabled", String(accessibilityOpening));

  const view = activeView();
  renderPermissionNotice(view);
  // A view that holds several modules (Despierto) shows the notice of the first of them that has one.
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
    setAttribute(noticeRegion, "data-tone", informational ? "info" : "error");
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
  for (const button of [settingsAccessibility, noticeAccessibility, permissionAccessibility]) {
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
  for (const ring of awakeRings) renderRing(ring, statuses[ring.dataset.toolRing as ToolId]);
  renderControls();
  renderFeedback();
}

/** The ring of a tool: the share of a timer that is left, or a full ring while it runs with no end. */
function renderRing(ring: HTMLElement, status: Statuses[ToolId]): void {
  const on = ready && status.mode !== "off";
  const left = on ? status.secondsLeft ?? 0 : 0;
  const elapsed = on ? status.elapsedSeconds ?? 0 : 0;
  ring.dataset.mode = on ? status.mode : "off";
  const share = on ? (left ? Math.round((left / Math.max(left + elapsed, 1)) * 100) : 100) : 0;
  ring.querySelector<SVGElement>(".awake-ring-arc")!.style.strokeDasharray = `${share} 100`;
  setText(ring.querySelector<HTMLElement>(".awake-ring-time")!, on ? formatSession(left || elapsed) : "—");
  setText(ring.querySelector<HTMLElement>(".awake-ring-word")!, translate(!on ? "awakeRingOff" : left ? "awakeRingLeft" : "awakeRingOn"));
}

function canChangeTool(id: ToolId, active: boolean): boolean {
  const current = statuses[id];
  return current.supported && (current.mode === "off") === active;
}

function renderActivityControls(unavailable: boolean): void {
  const disabled = unavailable || !statuses.activity.supported;
  activityRun.setDisabled(disabled);
  onboardingRun.setDisabled(disabled);
  for (const field of [start, end]) setDisabled(field, disabled);
  const schedule = preferences.activityRun.mode === "schedule";
  if (schedule) setAttribute(activityPower, "aria-describedby", "schedule-description");
  else activityPower.removeAttribute("aria-describedby");
  setText(scheduleState, translate(statuses.activity.mode === "off" ? "scheduleWaiting" : "scheduleOn"));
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
  for (const hint of quickStartHints) setAttribute(hint, "data-quick-start-hint", quickStartHint());
  proxy.render(preferences.proxy, statuses.proxy.mode !== "off", loaded);
  devices.render();
  meetings.render(preferences.meetings, !unavailable, statusesKnown ? statuses.meetings.supported : undefined);
  home.render(translate);
  // With no tool marked for Quick start, Inicio says how to mark one instead of showing a button that cannot start anything.
  const noneMarked = !tools.some(({ id }) => preferences.quickStart[id]) && !proxy.hasQuickStart();
  homeQuick.toggleAttribute("data-empty", noneMarked);
  element("quick-start-actions").inert = noneMarked;
  if (!workerAction?.keepQuickStartLayout) {
    const canStartSelected = !unavailable &&
      (tools.some(({ id }) => preferences.quickStart[id] && canChangeTool(id, true)) || proxy.hasQuickStart());
    const canStopSelected = !unavailable && tools.some(({ id }) => preferences.quickStart[id] && canChangeTool(id, false));
    if (canStartSelected) setDisabled(startSelected, false);
    if (canStopSelected) setDisabled(stopSelected, false);
    updateQuickStartMode(canStopSelected ? (canStartSelected ? "mixed" : "stop") : "start");
    setDisabled(startSelected, !canStartSelected);
    setDisabled(stopSelected, !canStopSelected);
  }
  setAttribute(startSelected, "aria-disabled", pending);
  setAttribute(stopSelected, "aria-disabled", pending);

  renderActivityControls(unavailable);
  startToolsOnLaunch.checked = preferences.startToolsOnLaunch;
  setDisabled(startToolsOnLaunch, !loaded);
  for (const button of [...languageButtons, ...themeButtons, ...notificationModeButtons]) setDisabled(button, !loaded);
  // With the sound off, its choices keep their place and turn off.
  const soundOff = !loaded || !preferences.notifications.sound;
  for (const button of soundNameButtons) setDisabled(button, soundOff);
  setDisabled(notificationSoundPlay, soundOff);
  setDisabled(notificationSound, !loaded);
  caffeinate.setDisabled(unavailable || !statuses.caffeinate.supported);
  renderBlocks();
}

function renderTheme(animate: boolean): void {
  const theme = preferences.theme === "system"
    ? (systemAppearance.matches ? "dark" : "light")
    : preferences.theme;
  // The boot script reads this before the first paint of the next launch.
  if (loaded) {
    try {
      localStorage.setItem("lazy-worker-theme", preferences.theme);
    } catch {
      // Without storage, the next launch starts with the system theme.
    }
  }
  if (document.documentElement.dataset.theme === theme) return;
  if (animate) document.documentElement.setAttribute("data-theme-transition", "");
  document.documentElement.dataset.theme = theme;
}

function renderPreferences(previous?: Preferences): void {
  if (previous?.theme !== preferences.theme) {
    desktop.setTheme(preferences.theme);
    for (const button of themeButtons) {
      setAttribute(button, "aria-pressed", String(button.dataset.themeChoice === preferences.theme));
    }
  }
  renderTheme(previous !== undefined);
  if (previous?.activityAwake !== preferences.activityAwake) {
    activityAwake.dataset.selection = preferences.activityAwake;
    for (const option of activityAwakeChoices) option.checked = option.value === preferences.activityAwake;
  }
  // A control shows the saved choice unless the person is editing it. A device on an older version sends none.
  for (const control of preferences.activityRun ? [activityRun, onboardingRun] : []) {
    const shown = control.read();
    const editing = control.root.contains(document.activeElement);
    if (!editing && JSON.stringify({ ...shown, ...preferences.activityRun }) !== JSON.stringify(shown)) control.set(preferences.activityRun);
  }
  if (document.activeElement !== start) start.value = preferences.schedule.start;
  if (document.activeElement !== end) end.value = preferences.schedule.end;
  if (JSON.stringify(previous?.notifications) !== JSON.stringify(preferences.notifications)) {
    const { mode, sound, soundName } = preferences.notifications;
    for (const button of notificationModeButtons) {
      setAttribute(button, "aria-pressed", String(button.dataset.notificationMode === mode));
    }
    for (const button of soundNameButtons) {
      setAttribute(button, "aria-pressed", String(button.dataset.soundName === soundName));
    }
    notificationSound.checked = sound;
    setCollapse(notificationSoundSection, mode !== "off");
    renderNotificationPermission();
  }
  if (previous?.language !== preferences.language) {
    for (const button of languageButtons) {
      setAttribute(button, "aria-pressed", String(button.dataset.language === preferences.language));
    }
  }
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
    settingsTabs.retranslate();
    setAttribute(settingsTabs.bar, "aria-label", translate("settings"));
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
    activityPower.removeAttribute("aria-labelledby");
    setAttribute(activityPower, "aria-label", translate("activitySession"));
    progress.renderLabel();
    updates.render();
    if (remote) banner.render();
    onboarding.render();
    changelog.render();
    bell?.render();
    renderNotificationPermission();
    renderLid();
    meetings.retranslate();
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
  if (workerAction?.running || caffeinateSaving || statusPending) return;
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

async function updateLoginLaunch(enabled?: boolean): Promise<void> {
  if (!desktop.macApp || loginLaunchPending) return;
  loginLaunchPending = true;
  const previous = enabled === undefined ? loginLaunch.checked : !enabled;
  const wasDisabled = loginLaunch.disabled;
  loginLaunch.disabled = true;
  try {
    if (enabled === undefined) loginLaunch.checked = await desktop.getLoginLaunch();
    else await desktop.setLoginLaunch(enabled);
    loginLaunch.disabled = false;
  } catch (error) {
    loginLaunch.checked = previous;
    loginLaunch.disabled = wasDisabled;
    feedback.settings = errorMessage(error, enabled === undefined ? "loginLaunchCheckFailed" : "loginLaunchSaveFailed");
    delete dismissedFeedback.settings;
    renderFeedback();
  } finally {
    loginLaunchPending = false;
  }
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

/** Saves the start and end of the schedule as they change. Two equal times say so under Activity and wait. */
function saveSchedule(): void {
  if (!start.value || !end.value) return;
  clearFeedback("activity");
  if (start.value === end.value) {
    feedback.activity = "invalidSchedule";
    delete dismissedFeedback.activity;
    renderFeedback();
    return;
  }
  const times = { start: start.value, end: end.value };
  updatePreference("activity", { key: "schedule", apply: current => ({ ...current, schedule: { ...current.schedule, ...times } }) });
}

let activityRunDelay: number | undefined;

/** Saves Run for of Activity shortly after an edit, so typing a duration sends one change. A field still empty waits. */
function queueActivityRun(control: RunForControl): void {
  window.clearTimeout(activityRunDelay);
  activityRunDelay = window.setTimeout(() => {
    let run: RunFor;
    try {
      run = control.forSave(savedPreferences.activityRun);
    } catch (error) {
      if (!incompleteRunFor(error)) {
        feedback.activity = errorMessage(error, "saveFailed");
        renderFeedback();
      }
      return;
    }
    if (JSON.stringify(run) === JSON.stringify(preferences.activityRun)) return;
    updatePreference("activity", { key: "activityRun", apply: current => ({ ...current, activityRun: run }) });
  }, control.read().mode === preferences.activityRun.mode ? 600 : 0);
}

function cancelCaffeinateAutosave(): void {
  ++caffeinateEditRevision;
  window.clearTimeout(caffeinateSaveDelay);
  caffeinateSaveDelay = undefined;
}

async function applyCaffeinateSettings(settings: CaffeinateSettings): Promise<void> {
  if (JSON.stringify(settings) === JSON.stringify(savedPreferences.caffeinate) &&
    statuses.caffeinate.error !== "runForSwitchFailed") return;
  caffeinateSaving = true;
  ++statusRevision;
  try {
    setStatuses(await desktop.saveCaffeinateSettings(settings));
    savedPreferences = { ...savedPreferences, caffeinate: settings };
    toolFailures = toolFailures.filter(({ tool }) => tool !== "caffeinate");
  } finally {
    caffeinateSaving = false;
  }
}

function queueCaffeinateAutosave(): void {
  if (!ready || !loaded) return;
  cancelCaffeinateAutosave();
  caffeinateSaveDelay = window.setTimeout(flushCaffeinateAutosave, 700);
}

function flushCaffeinateAutosave(): void {
  if (caffeinateSaveDelay === undefined) return;
  window.clearTimeout(caffeinateSaveDelay);
  caffeinateSaveDelay = undefined;
  const edit = caffeinateEditRevision;
  queue = queue.then(async () => {
    if (edit !== caffeinateEditRevision) return;
    clearFeedback("caffeinate");
    delete dismissedFeedback.caffeinate;
    try {
      const settings = caffeinate.settingsForSave(savedPreferences.caffeinate);
      // A saved setting is silent. The notice shows only while a running session takes the change.
      if (statuses.caffeinate.mode === "off") await applyCaffeinateSettings(settings);
      else {
        await progress.run([{
          label: () => translate("applyingChanges"),
          run: () => applyCaffeinateSettings(settings),
        }]);
      }
    } catch (error) {
      if (edit === caffeinateEditRevision && !incompleteRunFor(error)) {
        feedback.caffeinate = errorMessage(error, "saveFailed");
      }
    } finally {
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
    cancelCaffeinateAutosave();
    await applyCaffeinateSettings(caffeinate.settingsForSave(savedPreferences.caffeinate));
  }
  setStatuses(await desktop.setToolActive(id, active), id === "activity" && active);
  if (id === "activity" && active) refreshPermissions();
}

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
  if (target === "activity" && active && needsAccessibility()) {
    showPermissionNotice(activityWarning, true);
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
includeSwitches.forEach(toggle => toggle.addEventListener("change", () => {
  const id = toggle.dataset.toolInclude as ToolId;
  const checked = toggle.checked;
  const target = toggle.closest('[data-module-view="tools"]') ? "tools" : id;
  updatePreference(target, {
    key: id,
    apply: current => ({ ...current, quickStart: { ...current.quickStart, [id]: checked } }),
  });
}));
function changeSelected(active: boolean): void {
  updateWorker("tools", async requested => {
    if (tools.some(({ id }) => requested.quickStart[id] !== savedPreferences.quickStart[id])) throw "saveFailed";
    setStatuses(await desktop.getStatuses());
    const ids = tools.filter(({ id }) => requested.quickStart[id] && canChangeTool(id, active)).map(({ id }) => id);
    if (active && ids.includes("activity") && JSON.stringify(requested.activityRun) !== JSON.stringify(savedPreferences.activityRun)) throw "saveFailed";
    await runToolChanges(ids, active, active ? "selectedStartFailed" : "selectedStopFailed");
    if (active) await proxy.launchQuickStart();
  }, { fallback: "workerUnavailable", keepQuickStartLayout: true });
}

startSelected.addEventListener("click", () => changeSelected(true));
stopSelected.addEventListener("click", () => changeSelected(false));
languageButtons.forEach(button => button.addEventListener("click", () => {
  updateChoice("settings", "language", button.dataset.language as Preferences["language"]);
}));
themeButtons.forEach(button => button.addEventListener("click", () => {
  updateChoice("settings", "theme", button.dataset.themeChoice as Theme);
}));
function renderNotificationPermission(): void {
  const state = notificationPermissionState;
  const shown = !remote && preferences.notifications.mode === "system" && (state === "notDetermined" || state === "denied");
  // The note keeps its last text while it closes.
  if (shown) {
    notificationPermissionBox.dataset.state = state;
    setText(notificationPermissionText, translate(state === "denied" ? "notificationsBlocked" : "notificationsAsk"));
    setText(notificationPermissionAction, translate(state === "denied" ? "notificationsOpenSettings" : "notificationsAllow"));
  }
  notificationPermissionAction.toggleAttribute("data-attention", shown && state === "denied");
  setCollapse(notificationPermission, shown);
  sectionPending("notifications", shown ? translate(state === "denied" ? "notificationsBlocked" : "notificationsAsk") : "");
}
async function refreshNotificationPermission(): Promise<void> {
  if (remote) return;
  notificationPermissionState = await desktop.getNotificationPermission().catch(() => "unknown" as const);
  renderNotificationPermission();
}
notificationPermissionAction.addEventListener("click", () => {
  const blocked = notificationPermissionState === "denied";
  const action = blocked ? desktop.openNotificationSettings() : desktop.requestNotificationPermission();
  void action.then(() => refreshNotificationPermission()).catch(error => {
    feedback.settings = errorMessage(error, "notificationSettingsFailed");
    delete dismissedFeedback.settings;
    renderFeedback();
  });
});
if (!remote) {
  void desktop.onNotificationPermission(() => void refreshNotificationPermission());
  void refreshNotificationPermission();
}
function updateNotifications(change: Partial<Preferences["notifications"]>): void {
  updatePreference("settings", {
    key: "notifications",
    apply: current => ({ ...current, notifications: { ...current.notifications, ...change } }),
  });
}
notificationModeButtons.forEach(button => button.addEventListener("click", () => {
  const mode = button.dataset.notificationMode as NotificationMode;
  if (preferences.notifications.mode !== mode) updateNotifications({ mode });
}));
soundNameButtons.forEach(button => button.addEventListener("click", () => {
  const soundName = button.dataset.soundName as SoundName;
  void desktop.playNotificationSound(soundName).catch(() => {});
  if (preferences.notifications.soundName !== soundName) updateNotifications({ soundName });
}));
notificationSound.addEventListener("change", () => updateNotifications({ sound: notificationSound.checked }));
notificationSoundPlay.addEventListener("click", () => {
  void desktop.playNotificationSound(preferences.notifications.soundName).catch(() => {});
});
loginLaunch.addEventListener("change", () => {
  clearFeedback("settings");
  renderFeedback();
  void updateLoginLaunch(loginLaunch.checked);
});
startToolsOnLaunch.addEventListener("change", () => {
  updateChoice("settings", "startToolsOnLaunch", startToolsOnLaunch.checked);
});
hideWhileSharing.addEventListener("change", () => {
  if (hideWhileSharing.checked && desktop.macApp && accessibility !== "granted") {
    hideWhileSharing.checked = false;
    showPermissionNotice(sharingWarning, true);
    return;
  }
  updateChoice("settings", "hideWhileSharing", hideWhileSharing.checked);
});
for (const field of [start, end]) field.addEventListener("change", saveSchedule);
scheduleForm.addEventListener("submit", event => event.preventDefault());
caffeinate.onChange(queueCaffeinateAutosave);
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
settingsAccessibility.addEventListener("click", () => { void openAccessibility("settings"); });
for (const button of document.querySelectorAll<HTMLButtonElement>("[data-view]")) {
  button.addEventListener("click", () => {
    renderFeedback();
    // Opening a place answers what the bell said about it. A waiting update stays until it installs.
    if (!remote && button.dataset.view) void desktop.dismissNotificationRoute(button.dataset.view, "error").catch(() => {});
    if (button.dataset.view === "settings") {
      refreshPermissions();
      void updateLoginLaunch();
      void refreshNotificationPermission();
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

systemAppearance.addEventListener("change", () => renderTheme(true));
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
  void refreshLid();
  if (activeView().dataset.moduleView === "settings") {
    void updateLoginLaunch();
    void refreshNotificationPermission();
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
  setText(element("app-version"), next.version);
  setHidden(element("settings-version"), false);
  if (document.title !== `${remoteName} — Lazy Worker`) document.title = `${remoteName} — Lazy Worker`;
}

/** Reads the session and the settings again after the link came back. A change in progress keeps the settings it has. */
async function reloadRemote(): Promise<void> {
  try {
    const keep = pendingPreferences.length > 0 || caffeinateSaveDelay !== undefined;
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
  renderTheme(false);
  renderStatus();
  if (!remote) {
    void desktop.getVersion().then(version => {
      setText(element("app-version"), version);
      setHidden(element("settings-version"), false);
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
    if (preferences.activityRun) {
      activityRun.set(preferences.activityRun);
      onboardingRun.set(preferences.activityRun);
    }
    caffeinate.set(preferences.caffeinate);
    desktop.startPreviewTools(preferences);
  } catch {
    feedback.tools = "saveFailed";
  }
  renderPreferences();
  // The state of this device is read before the panel shows, so a device that cannot follow meetings never flashes its tabs.
  await meetings.refresh().catch(() => {});
  void refreshLid();
  // The setup guide, What’s new, and the update notice belong to this app, so a window of a device shows none of them.
  if (!remote) {
    void devices.refresh();
    runningVersion = await desktop.getVersion().catch(() => undefined);
    if (await desktop.getFirstRun().catch(() => false)) onboarding.open();
    else if (loaded && runningVersion && preferences.seenVersion !== runningVersion) {
      const news = releasesSince(preferences.seenVersion, runningVersion);
      if (news.length) changelog.open(news);
      else markVersionSeen();
    }
  }
  // The panel stays hidden until here, so a new installation never shows the tools before the setup guide.
  showWorkspace();
  if (!remote) void updates.start();
  await refreshStatus();
  refreshPermissions();
  window.setInterval(() => { void refreshStatus(); }, 1000);
  window.setInterval(() => refreshPermissions(true), 1800);
}

void initialize();

activityAwake.addEventListener("input", event => {
  const value = (event.target as HTMLInputElement).value as Preferences["activityAwake"];
  activityAwake.dataset.selection = value;
  updateChoice("activity", "activityAwake", value);
});
