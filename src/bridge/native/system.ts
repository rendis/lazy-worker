import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { Language } from "../../i18n/messages";
import type {
  ActivityAccessibility, ActivityAwake, AppNotification, CaffeinateSettings, LauncherPresetStatus, LauncherShortcut, LauncherShortcutStatus, LauncherSnapshot, LidMode,
  LidStatus, MirrorAutoClose, NotificationPermission, NotificationSettings, Preferences, RunFor, RunningProcess, SoundName, Statuses,
  ReportKind, Theme, UpdateChannel, UpdateProgress, UpdateStatus,
} from "../desktop-types";
import { defaultLauncherShortcut, defaultWhiteboardShortcut } from "../desktop-types";
import * as preview from "../preview";
import { native, previewQuery, previewVersion } from "../preview/base";
import type { Viewer } from "../remote";
import type { ToolId } from "../tools";
import { system } from "../system";
import { call } from "./call";

/** The listeners of the preview's update download. */
const updateProgressListeners = new Set<(progress: UpdateProgress) => void>();

/** The theme that the window of Linux was given last. It opens with the one of the desktop. */
let givenTheme: Theme = "system";

/**
 * Gives the window its theme. The window library of Linux takes "no theme" as the light one, so there the window gets the
 * one of the desktop by its name. Every later change of the desktop also reaches the window, whatever the person chose.
 */
async function showTheme(theme: Theme): Promise<void> {
  const page = getCurrentWindow();
  if (system.name !== "linux") return page.setTheme(theme === "system" ? null : theme);
  if (theme === givenTheme) return;
  if (givenTheme === "system") {
    const dark = matchMedia("(prefers-color-scheme: dark)");
    dark.onchange = () => {
      if (givenTheme !== "system" && dark.matches !== (givenTheme === "dark")) void page.setTheme(givenTheme).catch(() => {});
    };
  }
  givenTheme = theme;
  await page.setTheme(theme === "system" ? null : theme);
  if (theme === "system") await page.setTheme(await page.theme());
}

export const systemBridge = {
  /** The system of this device and what it lets the app do. */
  system,
  /** Whether moving the pointer needs a permission. In a browser preview, with `?accessibility=<state>`. */
  /** Only macOS tells who captures the screen to an app with this permission alone. */
  hidingNeedsAccessibility: native ? system.name === "macos" : previewQuery.has("accessibility"),
  showsAccessibility: native ? system.name === "macos" || system.name === "linux" : previewQuery.has("accessibility"),
  /** True when the Devices view shows sample data, because no native app answers. */
  sampleDevices: !native,
  /** Opening at login needs an installed app, so a browser preview does not offer it. */
  showsLoginItem: native && system.can.loginItem,
  /** The permissions that Settings lists, with their states: only macOS asks the person for each. */
  showsPermissions: system.name === "macos",
  /** The language and theme of the person at this window. They are always read on this device. */
  async getViewer(): Promise<Viewer> {
    if (native) return call("getViewer");
    return preview.preferences.getViewer();
  },
  async getVersion(): Promise<string> {
    return native ? getVersion() : previewVersion;
  },
  async getPreferences(): Promise<Preferences> {
    if (native) return call("getPreferences");
    return preview.preferences.getPreferences();
  },
  async getSystemLanguage(): Promise<Language> {
    // WebKit can expose only the primary preferred language to the webview.
    const local = native ? await call<Language | null>("getSystemLanguage").catch(() => null) : null;
    if (local) return local;
    for (const tag of navigator.languages) {
      const code = tag.toLowerCase().split(/[-_]/, 1)[0];
      if (code === "es" || code === "en") return code;
    }
    return "en";
  },
  async saveLanguage(language: Preferences["language"]): Promise<void> {
    if (native) return call("setLanguage", { language });
    return preview.preferences.saveLanguage(language);
  },
  async saveTheme(theme: Theme): Promise<void> {
    if (native) return call("setTheme", { theme });
    return preview.preferences.saveTheme(theme);
  },
  async saveActivityRun(run: RunFor): Promise<void> {
    if (native) return call("setActivityRun", { run });
    return preview.awake.saveActivityRun(run);
  },
  async saveActivityAwake(awake: ActivityAwake): Promise<void> {
    if (native) return call("setActivityAwake", { awake });
    return preview.awake.saveActivityAwake(awake);
  },
  async saveSchedule(schedule: Preferences["schedule"]): Promise<void> {
    if (native) return call("setSchedule", { schedule });
    return preview.awake.saveSchedule(schedule);
  },
  async saveQuickStart(tool: ToolId, include: boolean): Promise<void> {
    if (native) return call("setQuickStart", { tool, include });
    return preview.preferences.saveQuickStart(tool, include);
  },
  async saveStartToolsOnLaunch(enabled: boolean): Promise<void> {
    if (native) return call("setStartToolsOnLaunch", { enabled });
    return preview.preferences.saveStartToolsOnLaunch(enabled);
  },
  async saveHideWhileSharing(enabled: boolean): Promise<void> {
    if (native) return call("setHideWhileSharing", { enabled });
    return preview.preferences.saveHideWhileSharing(enabled);
  },
  async saveSharingException(what: "launcher" | "boards", enabled: boolean): Promise<void> {
    if (native) return call("setSharingException", { what, enabled });
    return preview.preferences.saveSharingException(what, enabled);
  },
  /** The Quick launcher turned the hiding off to open the panel, so the panel shows its switch as it is. */
  async onStoppedHiding(stopped: () => void): Promise<void> {
    if (native) await listen("stopped-hiding", stopped);
  },
  /** Meetings turned "Ask for Touch ID" off by itself, once, after an unlock (an older version had turned it on). */
  async onMeetingsLockOff(off: () => void): Promise<void> {
    if (native) await listen("meetings-lock-off", off);
    else preview.meetings.onMeetingsLockOff(off);
  },
  async saveNotifications(settings: NotificationSettings): Promise<void> {
    if (native) return call("setNotificationPreferences", settings);
    return preview.preferences.saveNotifications(settings);
  },
  async saveSeenVersion(version: string | null): Promise<void> {
    if (native) return call("setSeenVersion", { version });
    return preview.preferences.saveSeenVersion(version);
  },
  async saveUpdateChannel(channel: UpdateChannel): Promise<void> {
    if (native) return call("setUpdateChannel", { channel });
    return preview.preferences.saveUpdateChannel(channel);
  },
  async saveAutoUpdate(enabled: boolean): Promise<void> {
    if (native) return call("setAutoUpdate", { enabled });
    return preview.preferences.saveAutoUpdate(enabled);
  },
  async saveMirrorAutoClose(mode: MirrorAutoClose): Promise<void> {
    if (native) return call("setMirrorAutoClose", { mode });
    return preview.preferences.saveMirrorAutoClose(mode);
  },
  async saveLauncherShortcut(shortcut: LauncherShortcut): Promise<LauncherShortcut> {
    if (native) return call("setLauncherShortcut", { shortcut });
    return preview.preferences.saveShortcut("launcherShortcut", shortcut);
  },
  async saveWhiteboardShortcut(shortcut: LauncherShortcut): Promise<LauncherShortcut> {
    if (native) return call("setWhiteboardShortcut", { shortcut });
    return preview.preferences.saveShortcut("whiteboardShortcut", shortcut);
  },
  async getWhiteboardStatus(): Promise<LauncherShortcutStatus> {
    if (native) return call("getWhiteboardStatus");
    const { whiteboardShortcut: shortcut, launcherShortcut } = await preview.preferences.getPreferences();
    const presets = [
      defaultWhiteboardShortcut,
      { ...defaultWhiteboardShortcut, key: "w" },
      { ...defaultWhiteboardShortcut, ctrl: true, alt: false },
      { ...defaultWhiteboardShortcut, key: "b" },
    ];
    return {
      shortcut,
      registered: shortcut.enabled && !!shortcut.key,
      presets: presets.map(item => ({
        shortcut: item,
        conflict: preview.preferences.shortcutsMatch(item, launcherShortcut) ? "inUse" : undefined,
      })),
    };
  },
  async onWhiteboardHotkeyFired(onFire: () => void): Promise<void> {
    if (native) await listen("whiteboard-hotkey-fired", onFire);
    else window.addEventListener("whiteboard-hotkey-fired", onFire);
  },
  async getLauncherStatus(): Promise<LauncherShortcutStatus> {
    if (native) return call("getLauncherStatus");
    const prefs = await preview.preferences.getPreferences();
    const s = prefs.launcherShortcut;
    const first = defaultLauncherShortcut;
    const conflict = previewQuery.has("shortcut-conflict") && s.alt && !s.cmd && !s.ctrl && s.shift === first.shift && s.key === first.key
      ? "system"
      : undefined;
    const { name } = system;
    const keys = (alt: boolean, ctrl: boolean, shift: boolean, cmd: boolean, key: string): LauncherShortcut => ({ enabled: true, alt, ctrl, shift, cmd, key });
    const others: LauncherPresetStatus[] = name === "linux"
      ? [{ shortcut: keys(true, false, false, true, "space") }, { shortcut: keys(true, false, true, false, "k") }, { shortcut: keys(true, false, false, true, "k") }]
      : name === "windows"
        ? [{ shortcut: keys(false, true, true, false, "space") }, { shortcut: keys(true, false, true, false, "k") }, { shortcut: keys(false, true, true, false, "k") }]
        : [{ shortcut: keys(false, false, true, true, "space") }, { shortcut: keys(false, true, false, false, "space"), conflict: "system" }, { shortcut: keys(true, false, false, false, "k") }];
    return {
      shortcut: s,
      registered: s.enabled && s.key.trim().length > 0 && !conflict,
      conflict,
      presets: [{ shortcut: first, conflict }, ...others],
    };
  },
  async onLauncherHotkeyFired(onFire: () => void): Promise<void> {
    // The browser preview has no global shortcut: `window.dispatchEvent(new Event("launcher-hotkey-fired"))` stands in for a press.
    if (native) await listen("launcher-hotkey-fired", onFire);
    else window.addEventListener("launcher-hotkey-fired", onFire);
  },
  async openLauncher(): Promise<void> {
    if (native) return call("openLauncher");
  },
  async hideLauncher(restoreFocus = true): Promise<void> {
    if (native) return call("hideLauncher", { restoreFocus });
  },
  async resizeLauncher(height: number): Promise<void> {
    if (native) return call("resizeLauncher", { height });
  },
  async openInApp(route: string): Promise<void> {
    if (native) return call("openInApp", { route });
  },
  async getLauncherSnapshot(): Promise<LauncherSnapshot> {
    if (native) return call("getLauncherSnapshot");
    throw "unsupported";
  },
  async refreshLauncher(): Promise<void> {
    if (native) return call("refreshLauncher");
  },
  async startSelectedTools(): Promise<Statuses> {
    if (native) return call("startSelectedTools");
    return preview.awake.getStatuses();
  },
  async stopSelectedTools(): Promise<Statuses> {
    if (native) return call("stopSelectedTools");
    return preview.awake.getStatuses();
  },
  async onLauncherOpenRoute(open: (route: string) => void): Promise<void> {
    if (native) await listen<{ route: string }>("launcher-open-route", event => open(event.payload.route));
  },
  /** Plays a notification sound. A browser preview has none. */
  async playNotificationSound(soundName: SoundName): Promise<void> {
    if (native) await call("playNotificationSound", { soundName });
  },
  /** Whether macOS lets the app show banners. A preview shows a blocked app with `?notify-denied` and an unasked one with `?notify-ask`. */
  async getNotificationPermission(): Promise<NotificationPermission> {
    if (native) return call("getNotificationPermission");
    return preview.system.getNotificationPermission();
  },
  /** Asks macOS again. It shows its prompt only while the person has not answered. */
  async requestNotificationPermission(): Promise<void> {
    if (native) await call("requestNotificationPermission");
  },
  /** Opens the Notifications pane of System Settings at this app. */
  async openNotificationSettings(): Promise<void> {
    if (native) await call("openNotificationSettings");
  },
  /** Calls `refresh` when the person answers the macOS prompt. */
  async onNotificationPermission(refresh: () => void): Promise<void> {
    if (native) await listen("notification-permission-changed", refresh);
  },
  /** The notifications of the bell, newest first. */
  async listNotifications(): Promise<AppNotification[]> {
    if (native) return call("listNotifications");
    return preview.system.listNotifications();
  },
  /** Removes the named notifications from the bell. */
  async dismissNotifications(ids: string[]): Promise<void> {
    if (native) return call("dismissNotifications", { ids });
    return preview.system.dismissNotifications(ids);
  },
  /** Removes the notifications that point to a place the person opened, of one kind or of all. */
  async dismissNotificationRoute(route: string, kind: AppNotification["kind"] | null = null): Promise<void> {
    if (native) return call("dismissNotificationRoute", { route, kind });
    return preview.system.dismissNotificationRoute(route, kind);
  },
  async clearNotifications(): Promise<void> {
    if (native) return call("clearNotifications");
    return preview.system.clearNotifications();
  },
  /** Adds a problem that the panel showed to the bell. */
  async recordNotification(kind: "error" | "info", key: string, params: Record<string, string>, route: string | null): Promise<void> {
    if (native) return call("recordNotification", { kind, key, params, route });
    return preview.system.recordNotification(kind, key, params, route);
  },
  /** Calls `refresh` when the list of the bell changes. */
  async onNotificationsChanged(refresh: () => void): Promise<void> {
    if (native) await listen("notifications-changed", refresh);
    else preview.system.onNotificationsChanged(refresh);
  },
  /** Calls `open` with the place that a click on a macOS banner or the menu bar asks for. */
  async onNotificationOpen(open: (route: string) => void): Promise<void> {
    if (native) await listen<string>("notification-open", event => open(event.payload));
  },
  /** Lets the Keychain reads of a first launch go on, after the setup guide said why. macOS may ask then. */
  async allowKeychain(): Promise<void> {
    if (native) return call("allowKeychain");
  },
  /** Opens the notes of every version on GitHub in the browser. */
  async openReleasesPage(): Promise<void> {
    if (native) return call("openReleasesPage");
    window.open("https://github.com/rendis/lazy-worker/releases", "_blank", "noopener");
  },
  /** What a report of a problem would carry about the app, as the person reads it before they send it. */
  async getReportRecord(): Promise<string> {
    if (native) return call("getReportRecord");
    return preview.system.getReportRecord();
  },
  /** Opens a new issue on GitHub, filled in. Says whether the person has to paste the rest there, from the clipboard. */
  async openReport(kind: ReportKind, text: string, record: boolean): Promise<boolean> {
    if (native) return call("openReport", { kind, text, record });
    return preview.system.openReport(record);
  },
  async copyReport(kind: ReportKind, text: string, record: boolean): Promise<void> {
    if (native) return call("copyReport", { kind, text, record });
    return preview.system.copyText(text);
  },
  async getLoginLaunch(): Promise<boolean> {
    return call("getLoginLaunch");
  },
  async setLoginLaunch(enabled: boolean): Promise<void> {
    return call("setLoginLaunch", { enabled });
  },
  startPreviewTools(preferences: Preferences): void {
    if (native) return;
    preview.awake.startPreviewTools(preferences);
  },
  async saveCaffeinateSettings(settings: CaffeinateSettings): Promise<Statuses> {
    if (native) return call("saveCaffeinateSettings", { settings });
    return preview.awake.saveCaffeinateSettings(settings);
  },
  async listProcesses(): Promise<RunningProcess[]> {
    return native ? call("listCaffeinateProcesses") : [
      { pid: 410, name: "Finder", bundleId: "com.apple.finder" },
      { pid: 625, name: "Safari", bundleId: "com.apple.Safari" },
      { pid: 867, name: "Terminal", bundleId: "com.apple.Terminal" },
      { pid: 1203, name: "launchd" },
      { pid: 1544, name: "node" },
    ];
  },
  async getStatuses(): Promise<Statuses> {
    if (native) return call("getStatuses");
    return preview.awake.getStatuses();
  },
  /**
   * Calls `place` with where macOS drew the window buttons of this window, in points from its top left: when the page
   * says it is ready, and again when a resize, a zoom, or leaving full screen moves them. The browser preview has none,
   * so the title bar keeps its fallbacks there.
   */
  async onWindowButtons(place: (buttons: { center: number; end: number }) => void): Promise<void> {
    if (native && system.can.buttonsOverPage) await listen<{ center: number; end: number }>("window-buttons", event => place(event.payload));
  },
  /**
   * Says that this window has painted its first view, so the app shows it. It runs on this Mac and says nothing about
   * the link, so it skips `call`. The browser preview has no window to show.
   */
  async windowReady(): Promise<void> {
    if (native) await invoke("dispatch", { request: { command: "windowReady" } });
  },
  /**
   * Copies text on this device. The app writes the pasteboard: the webview loses the user gesture after an awaited call,
   * so `navigator.clipboard` fails there. A remote window copies on the device of the person who sits at it.
   */
  async copyText(text: string): Promise<void> {
    if (native) return call("copyText", { text });
    return preview.system.copyText(text);
  },
  /**
   * Opens a web link of a mailbox message in the default browser of the person at this window. The app checks the
   * address again. The browser preview opens nothing.
   */
  async openLink(url: string): Promise<void> {
    if (native) return call("openLink", { url });
  },
  async getActivityAccessibility(): Promise<ActivityAccessibility> {
    // A preview shows a missing permission with `?accessibility=required`.
    return native ? call("getActivityAccessibility") : (previewQuery.get("accessibility") as ActivityAccessibility | null) ?? "unsupported";
  },
  async requestActivityAccessibility(): Promise<void> {
    if (native) return call("requestActivityAccessibility");
    return preview.system.requestActivityAccessibility();
  },
  /** True on the first launch of a new installation. A preview shows the setup with `?onboarding`. */
  async getFirstRun(): Promise<boolean> {
    return native ? call("getFirstRun") : previewQuery.has("onboarding");
  },
  /** The native zoom can finish after the command returns. Wait for the new layout before revealing Home. */
  async maximizeAfterSetup(): Promise<void> {
    if (!native) return;
    await new Promise<void>(resolve => {
      const finish = () => {
        window.removeEventListener("resize", finish);
        window.clearTimeout(fallback);
        resolve();
      };
      // A hidden window may never report its new size.
      const fallback = window.setTimeout(finish, 500);
      window.addEventListener("resize", finish);
      void call<boolean>("maximizeAfterSetup").then(resizing => { if (!resizing) finish(); }, finish);
    });
  },
  async getLidStatus(): Promise<LidStatus> {
    // A preview shows a Mac that already stays awake with `?lid-external`.
    return native ? call("getLidStatus") : { supported: true, external: previewQuery.has("lid-external"), authorized: !previewQuery.has("lid-unauthorized") };
  },
  /** Saves the choice. macOS can ask for an administrator password before it answers. */
  async setLidMode(mode: LidMode): Promise<LidStatus> {
    if (native) return call("setLidMode", { mode });
    return preview.awake.setLidMode();
  },
  async getUpdateStatus(): Promise<UpdateStatus> {
    return native ? call("getUpdateStatus") : preview.system.getUpdateStatus();
  },
  async checkForUpdate(): Promise<UpdateStatus> {
    if (native) return call("checkForUpdate");
    return preview.system.checkForUpdate();
  },
  async onAvailableUpdate(refresh: () => void): Promise<void> {
    if (native) await listen("available-update-changed", refresh);
  },
  /** Installs the latest release, which can be newer than the one the notice named, and restarts. A preview plays a
   *  download that never ends in a restart, so the notice can be seen as it goes. */
  async restartToUpdate(): Promise<void> {
    if (native) return call("restartToUpdate");
    const total = 23_000_000;
    for (let downloaded = 0; downloaded <= total; downloaded += total / 20) {
      await new Promise(resolve => setTimeout(resolve, 150));
      for (const listener of updateProgressListeners) listener({ downloaded, total, installing: false });
    }
    for (const listener of updateProgressListeners) listener({ downloaded: 0, total: null, installing: true });
    await new Promise(() => {});
  },
  /** How far an update that installs is, as the app says it (`update-progress`). */
  async onUpdateProgress(listener: (progress: UpdateProgress) => void): Promise<void> {
    if (native) await listen<UpdateProgress>("update-progress", event => listener(event.payload));
    else updateProgressListeners.add(listener);
  },
  onFocus(refresh: () => void): void {
    if (native) {
      void getCurrentWindow().onFocusChanged(({ payload: focused }) => {
        if (focused) refresh();
      }).catch(() => window.addEventListener("focus", refresh));
    } else {
      window.addEventListener("focus", refresh);
    }
  },
  async setToolActive(tool: ToolId, active: boolean): Promise<Statuses> {
    if (native) return call("setToolActive", { tool, active });
    return preview.awake.setToolActive(tool, active);
  },
  /** Turns Keep awake on for this long, once. The saved settings stay as they are. */
  async startCaffeinateFor(seconds: number): Promise<Statuses> {
    if (native) return call("startCaffeinateFor", { seconds });
    return preview.awake.startCaffeinateFor(seconds);
  },
  setTheme(theme: Theme): void {
    if (native) void showTheme(theme).catch(() => {});
  },
};
