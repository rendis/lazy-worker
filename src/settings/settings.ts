import "./settings.css";
import {
  desktop, type ActivityAccessibility, type NotificationMode, type NotificationPermission, type Preferences, type SoundName, type Theme,
  type UpdateChannel,
} from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { disclosureTrigger, h, mountDisclosure, setAttribute, setCollapse, setDisabled, setText, type Disclosure } from "../ui/dom";
import { fadeText, setHidden, swapPage } from "../ui/motion";
import { mountShortcutRecorder, type ShortcutKey } from "./shortcut-recorder";
import { system } from "../bridge/system";
import { askKnown } from "../ui/permission";
import { tabset } from "../ui/tabs";
import { permissionMissing } from "../ui/ui";
import { mountPermissions } from "./permissions";

/** The settings of the page that this view saves. */
type SettingsKey = "language" | "theme" | "hideWhileSharing" | "launcherWhileSharing" | "boardsWhileSharing" | "startToolsOnLaunch" | "notifications" | "updateChannel" | "autoUpdate" | ShortcutKey;
type SettingsSection = "notifications" | "permissions" | "about";

const modeWords: Record<NotificationMode, Message> = { off: "notificationsOff", app: "notificationsApp", system: "notificationsSystem" };
const soundWords: Record<SoundName, Message> = { tink: "soundTink", pop: "soundPop", glass: "soundGlass" };

/** What the frame gives Settings: the words, the settings, the permission, and the notice of the view. */
export type SettingsHost = {
  translate(key: Message): string;
  /** True in a window that controls another device, where Settings keeps only what the viewer decides. */
  remote: boolean;
  /** The settings as shown, with the changes that wait to be saved. */
  preferences(): Preferences;
  loaded(): boolean;
  accessibility(): ActivityAccessibility | undefined;
  accessibilityOpening(): boolean;
  /** Saves a setting through the frame, as a change of the Settings view. */
  change(key: SettingsKey, apply: (current: Preferences) => Preferences): void;
  errorMessage(error: unknown, fallback: Message): Message;
  /** Shows a failure in the notice of Settings. */
  fail(message: Message): void;
  clearFeedback(): void;
  renderFeedback(): void;
  /** Explains Accessibility and asks the system for it. */
  openAccessibility(): void;
  /** Leads to a place of the app, such as `devices:access`, where something is set up. */
  openRoute(route: string): void;
};

function element<T extends HTMLElement = HTMLElement>(id: string): T {
  return document.getElementById(id) as T;
}

/**
 * Settings: a tab bar over one pane of rows per section (General, Notifications, Permissions and privacy, About), and the choices of the
 * viewer (language, appearance, transparency, notifications). The frame owns the settings and their saves.
 */
export function mountSettings(host: SettingsHost) {
  const { remote } = host;
  const settingsPreferences = element("settings-preferences");
  const settingsButton = element<HTMLButtonElement>("settings-button");
  const settingsPermissionDot = element("settings-permission-dot");
  // What the Settings button of the sidebar says while a permission waits, for assistive technology.
  // The words that describe the Settings button while a permission waits. A description reads a hidden element too.
  const settingsPermissionState = h("span", { id: "settings-permission-state", hidden: true }, host.translate("accessibilityPending"));
  settingsPreferences.append(settingsPermissionState);
  const loginLaunch = element<HTMLInputElement>("login-launch");
  const startToolsOnLaunch = element<HTMLInputElement>("start-tools-on-launch");
  const autoUpdate = element<HTMLInputElement>("auto-update");
  const hideWhileSharing = element<HTMLInputElement>("hide-while-sharing");
  const launcherWhileSharing = element<HTMLInputElement>("launcher-while-sharing");
  const boardsWhileSharing = element<HTMLInputElement>("boards-while-sharing");
  const languageButtons = document.querySelectorAll<HTMLButtonElement>("[data-language]");
  const themeButtons = document.querySelectorAll<HTMLButtonElement>("[data-theme-choice]");
  const channelButtons = document.querySelectorAll<HTMLButtonElement>("[data-update-channel]");
  const channelNote = element("update-channel-note");
  const notificationModeButtons = document.querySelectorAll<HTMLButtonElement>("[data-notification-mode]");
  const soundNameButtons = document.querySelectorAll<HTMLButtonElement>("[data-sound-name]");
  const notificationSound = element<HTMLInputElement>("notification-sound");
  const notificationSoundSection = element("notification-sound-section");
  const notificationPermission = element("notification-permission");
  const notificationPermissionBox = element("notification-permission-box");
  const notificationPermissionText = element("notification-permission-text");
  const notificationPermissionAction = element<HTMLButtonElement>("notification-permission-action");
  // Its words sit beside its icon, so setting them keeps the icon.
  const notificationPermissionWords = notificationPermissionAction.appendChild(document.createElement("span"));
  const notificationSoundPlay = element<HTMLButtonElement>("notification-sound-play");
  const systemAppearance = window.matchMedia("(prefers-color-scheme: dark)");
  /** Whether macOS lets the app show banners, as last read. */
  let notificationPermissionState: NotificationPermission = "unknown";
  let loginLaunchPending = false;

  setHidden(element("login-launch-setting"), !desktop.showsLoginItem);

  /** Settings is a tab bar over one pane of rows per section. A local-only section, hidden in a window that controls another device, gets no tab. */
  const tabs = tabset({
    id: "settings", label: host.translate("settings"), labelKey: "settings", translate: host.translate, natural: true, summaries: true, className: "settings-tabs",
    tabs: [
      { id: "general", title: "settingsGeneral", panel: element("settings-panel-general") },
      { id: "notifications", title: "notifications", panel: element("settings-panel-notifications") },
      { id: "permissions", title: "settingsPermissions", panel: element("settings-panel-permissions") },
      { id: "about", title: "settingsAbout", panel: element("settings-panel-about") },
    ],
  });
  // Keep the bar on one line even with the pending dots.
  tabs.bar.toggleAttribute("data-fit", true);
  settingsPreferences.prepend(tabs.bar, tabs.panels);

  // Permissions and privacy: the rows of what macOS lets the person decide, after the section about sharing the screen.
  const permissions = mountPermissions({
    translate: host.translate, remote, accessibility: host.accessibility, accessibilityOpening: host.accessibilityOpening,
    openAccessibility: host.openAccessibility, openRoute: host.openRoute, notificationMode: () => host.preferences().notifications.mode,
    fail: host.fail, errorMessage: host.errorMessage,
  }, element("permission-column"));
  for (const panel of settingsPreferences.querySelectorAll<HTMLElement>(".settings-panel")) foldSections(panel);
  // Where the switch cannot be turned on, it says why and leads to the fix.
  const sharingMissing = permissionMissing({ feature: "hideWhileSharing" });
  element("sharing-missing").append(sharingMissing.root);
  sharingMissing.allow.addEventListener("click", () => host.openAccessibility());
  // The person allows something in System Settings and comes back: the rows read again, which never asks anything.
  window.addEventListener("focus", () => {
    if (!settingsPreferences.closest("[data-module-view]")?.hasAttribute("hidden")) void permissions.refresh();
  });

  /** The sections of a tab fold, one open at a time. The whole line of a title opens it, and its words stay the name. */
  function foldSections(panel: HTMLElement): void {
    const folds: Disclosure[] = [];
    for (const section of panel.querySelectorAll<HTMLElement>(".settings-section")) {
      const title = section.querySelector("h2")!;
      const trigger = disclosureTrigger([...title.childNodes], { class: "settings-section-trigger", chevron: "end" });
      title.append(trigger);
      const fold = mountDisclosure(trigger, section.querySelector<HTMLElement>(".collapse")!, open => {
        if (open) for (const other of folds) if (other !== fold) other.set(false);
      });
      folds.push(fold);
    }
    // A window that controls another device leaves out the sections of the viewer: the first one it has is the open one.
    const own = remote ? folds.filter(fold => !fold.trigger.closest("[data-local-only]")) : folds;
    if (!own.some(fold => fold.open)) own[0]?.set(true);
  }

  /** What the line of a section says: what it holds, or, with the pending dot, what waits for the person in it. */
  function summarize(fold: string, key: Message, waiting = false): void {
    const line = element(fold).closest(".settings-section")!.querySelector<HTMLElement>(".settings-section-head > p")!;
    line.dataset.text = key;
    line.toggleAttribute("data-pending", waiting);
    setText(line, host.translate(key));
  }

  /** A section of Settings whose content waits for the person carries the pending dot on its tab, with its word for assistive technology. */
  function pending(id: SettingsSection, text: string): void {
    tabs.summary(id, text, text ? "pending" : false);
    if (id === "about") summarize("settings-updates", text ? "settingsUpdateWaits" : "settingsUpdatesSummary", text !== "");
  }

  // Layout belongs to this viewer. A remote window must never change the other device's preferences.
  function layoutSwitch(id: "home-cover" | "wide-page"): void {
    const input = element<HTMLInputElement>(id);
    const key = `lazy-worker-${id}`;
    const update = () => document.documentElement.toggleAttribute(`data-${id}`, input.checked);
    try {
      const saved = localStorage.getItem(key);
      if (saved !== null) input.checked = saved === "true";
    } catch {
      // Keep the default in a preview without storage.
    }
    update();
    input.addEventListener("change", () => {
      if (id === "wide-page") swapPage(update);
      else update();
      try {
        localStorage.setItem(key, String(input.checked));
      } catch {
        // The change still applies for this window.
      }
    });
  }
  layoutSwitch("home-cover");
  layoutSwitch("wide-page");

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

  let runningVersion = "";
  /** What the chosen channel means. Stable on a beta says that the beta stays until a newer stable comes. */
  function renderChannelNote(): void {
    const channel = host.preferences().updateChannel;
    const key: Message = channel === "beta" ? "updateChannelBetaNote"
      : runningVersion.includes("-") ? "updateChannelStableOnBeta" : "updateChannelStableNote";
    fadeText(channelNote, host.translate(key));
  }

  function choose<Key extends SettingsKey>(key: Key, value: Preferences[Key]): void {
    if (host.preferences()[key] !== value) host.change(key, current => ({ ...current, [key]: value }));
  }

  function updateNotifications(change: Partial<Preferences["notifications"]>): void {
    host.change("notifications", current => ({ ...current, notifications: { ...current.notifications, ...change } }));
  }

  function renderNotificationPermission(): void {
    const state = notificationPermissionState;
    const shown = !remote && host.preferences().notifications.mode === "system" && (state === "notDetermined" || state === "denied");
    // The note keeps its last text while it closes.
    if (shown) {
      notificationPermissionBox.dataset.state = state;
      setText(notificationPermissionText, host.translate(state === "denied" ? "notificationsBlocked" : "notificationsAsk"));
      setText(notificationPermissionWords, host.translate(state === "denied" ? "notificationsOpenSettings" : "notificationsAllow"));
    }
    notificationPermissionAction.toggleAttribute("data-attention", shown && state === "denied");
    setCollapse(notificationPermission, shown);
    pending("notifications", shown ? host.translate(state === "denied" ? "notificationsBlocked" : "notificationsAsk") : "");
    summarize("settings-alerts", shown ? "accessibilityPending" : modeWords[host.preferences().notifications.mode], shown);
  }

  async function refreshNotificationPermission(): Promise<void> {
    if (remote) return;
    notificationPermissionState = await desktop.getNotificationPermission().catch(() => "unknown" as const);
    renderNotificationPermission();
  }

  async function updateLoginLaunch(enabled?: boolean): Promise<void> {
    if (!desktop.showsLoginItem || loginLaunchPending) return;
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
      host.fail(host.errorMessage(error, enabled === undefined ? "loginLaunchCheckFailed" : "loginLaunchSaveFailed"));
    } finally {
      loginLaunchPending = false;
    }
  }

  function renderTheme(animate: boolean): void {
    // Until the preferences arrive, the theme of the boot script stays: the ones here are only the defaults.
    if (!host.loaded()) return;
    const preferences = host.preferences();
    const theme = preferences.theme === "system"
      ? (systemAppearance.matches ? "dark" : "light")
      : preferences.theme;
    // The boot script reads this before the first paint of the next launch.
    try {
      localStorage.setItem("lazy-worker-theme", preferences.theme);
    } catch {
      // Without storage, the next launch starts with the system theme.
    }
    if (document.documentElement.dataset.theme === theme) return;
    if (animate) document.documentElement.setAttribute("data-theme-transition", "");
    document.documentElement.dataset.theme = theme;
  }

  systemAppearance.addEventListener("change", () => renderTheme(true));
  languageButtons.forEach(button => button.addEventListener("click", () => {
    choose("language", button.dataset.language as Preferences["language"]);
  }));
  themeButtons.forEach(button => button.addEventListener("click", () => {
    choose("theme", button.dataset.themeChoice as Theme);
  }));
  channelButtons.forEach(button => button.addEventListener("click", () => {
    choose("updateChannel", button.dataset.updateChannel as UpdateChannel);
  }));
  notificationPermissionAction.addEventListener("click", () => {
    const blocked = notificationPermissionState === "denied";
    // macOS asks only after Lazy Worker said what for; a refusal already given leads to System Settings instead.
    const action = blocked ? desktop.openNotificationSettings()
      : askKnown("notifications", host.translate, notificationPermissionAction).then(go => go ? desktop.requestNotificationPermission() : undefined);
    void action.then(() => Promise.all([refreshNotificationPermission(), permissions.refresh()])).catch(error => {
      host.fail(host.errorMessage(error, "notificationSettingsFailed"));
    });
  });
  if (!remote) {
    void desktop.onNotificationPermission(() => void refreshNotificationPermission());
    void refreshNotificationPermission();
  }
  notificationModeButtons.forEach(button => button.addEventListener("click", () => {
    const mode = button.dataset.notificationMode as NotificationMode;
    if (host.preferences().notifications.mode !== mode) updateNotifications({ mode });
  }));
  soundNameButtons.forEach(button => button.addEventListener("click", () => {
    const soundName = button.dataset.soundName as SoundName;
    void desktop.playNotificationSound(soundName).catch(() => {});
    if (host.preferences().notifications.soundName !== soundName) updateNotifications({ soundName });
  }));
  notificationSound.addEventListener("change", () => updateNotifications({ sound: notificationSound.checked }));
  notificationSoundPlay.addEventListener("click", () => {
    void desktop.playNotificationSound(host.preferences().notifications.soundName).catch(() => {});
  });
  loginLaunch.addEventListener("change", () => {
    host.clearFeedback();
    host.renderFeedback();
    void updateLoginLaunch(loginLaunch.checked);
  });
  startToolsOnLaunch.addEventListener("change", () => {
    choose("startToolsOnLaunch", startToolsOnLaunch.checked);
  });
  const recorders = {
    launcherShortcut: mountShortcutRecorder(host, "launcherShortcut", choose),
    whiteboardShortcut: mountShortcutRecorder(host, "whiteboardShortcut", choose),
  };
  function refreshShortcuts(): void {
    for (const recorder of Object.values(recorders)) void recorder.refresh();
  }
  function renderShortcuts(): void {
    for (const recorder of Object.values(recorders)) recorder.render();
  }

  autoUpdate.addEventListener("change", () => {
    choose("autoUpdate", autoUpdate.checked);
  });
  hideWhileSharing.addEventListener("change", () => choose("hideWhileSharing", hideWhileSharing.checked));
  launcherWhileSharing.addEventListener("change", () => choose("launcherWhileSharing", launcherWhileSharing.checked));
  boardsWhileSharing.addEventListener("change", () => choose("boardsWhileSharing", boardsWhileSharing.checked));

  /** What hides while the screen is shared, and what the person keeps at hand. `ready` is false while Accessibility is missing: nothing can hide then. */
  function renderSharing(ready: boolean): void {
    const preferences = host.preferences();
    const hides = ready && preferences.hideWhileSharing;
    const { launcherWhileSharing: launcher, boardsWhileSharing: boards } = preferences;
    hideWhileSharing.checked = hides;
    setDisabled(hideWhileSharing, !host.loaded() || !ready);
    setText(element("sharing-description"), host.translate(hides || !ready ? "sharingHideOn" : "sharingHideOff"));
    // A device with an older version knows no exceptions.
    const exceptions = typeof launcher === "boolean" && typeof boards === "boolean";
    for (const [box, open] of [[element("sharing-hidden"), hides], [element("sharing-exceptions"), hides && exceptions]] as const) {
      box.toggleAttribute("data-open", open);
      box.inert = !open;
    }
    launcherWhileSharing.checked = launcher;
    boardsWhileSharing.checked = boards;
    for (const input of [launcherWhileSharing, boardsWhileSharing]) setDisabled(input, !host.loaded());
    // Without a signal of a capture there are no exceptions: the system leaves the launcher out of every picture.
    const { captureSignal } = system.can;
    setHidden(element("sharing-hides-launcher"), launcher && captureSignal);
    setHidden(element("sharing-hides-boards"), boards || !captureSignal);
    setText(element("launcher-sharing-description"), host.translate(launcher ? "sharingLauncherOn" : "sharingLauncherOff"));
    setText(element("boards-sharing-description"), host.translate(boards ? "sharingBoardsOn" : "sharingBoardsOff"));
  }

  return {
    /** Opens a section by its id. */
    select: (id: "general" | SettingsSection) => tabs.select(id),
    pending,
    /** The version that the About section shows. */
    setVersion(version: string): void {
      runningVersion = version;
      setText(element("app-version"), version);
      setHidden(element("settings-version"), false);
      setHidden(element("version-tested"), desktop.system.name === "macos");
      renderChannelNote();
    },
    /** Reads what only the system knows, when the view opens or the window comes back. */
    refresh(): void {
      void updateLoginLaunch();
      void refreshNotificationPermission();
      refreshShortcuts();
      void permissions.refresh();
    },
    shortcutSaved(key: ShortcutKey): void {
      recorders[key].result();
      refreshShortcuts();
    },
    shortcutFailed(key: ShortcutKey, message: Message): void {
      recorders[key].result(message);
      refreshShortcuts();
    },
    renderTheme,
    /** Shows the shown settings in the choices of the view. `previous` is what was shown before. */
    renderPreferences(previous?: Preferences): void {
      const preferences = host.preferences();
      if (previous?.theme !== preferences.theme) {
        desktop.setTheme(preferences.theme);
        for (const button of themeButtons) {
          setAttribute(button, "aria-pressed", String(button.dataset.themeChoice === preferences.theme));
        }
      }
      renderTheme(previous !== undefined);
      if (JSON.stringify(previous?.notifications) !== JSON.stringify(preferences.notifications)) {
        const { mode, sound, soundName } = preferences.notifications;
        for (const button of notificationModeButtons) {
          setAttribute(button, "aria-pressed", String(button.dataset.notificationMode === mode));
        }
        for (const button of soundNameButtons) {
          setAttribute(button, "aria-pressed", String(button.dataset.soundName === soundName));
        }
        notificationSound.checked = sound;
        summarize("settings-sound", sound ? soundWords[soundName] : "off");
        setCollapse(notificationSoundSection, mode !== "off");
        renderNotificationPermission();
      }
      if (previous?.updateChannel !== preferences.updateChannel || previous?.language !== preferences.language) {
        for (const button of channelButtons) {
          setAttribute(button, "aria-pressed", String(button.dataset.updateChannel === preferences.updateChannel));
        }
        renderChannelNote();
      }
      if (previous?.language !== preferences.language) {
        for (const button of languageButtons) {
          setAttribute(button, "aria-pressed", String(button.dataset.language === preferences.language));
        }
      }
      if (previous?.launcherShortcut !== preferences.launcherShortcut || previous?.whiteboardShortcut !== preferences.whiteboardShortcut || previous?.language !== preferences.language) {
        if (previous === undefined) refreshShortcuts();
        renderShortcuts();
      }
    },
    /** Turns the choices on or off with the state of the page. */
    renderControls(): void {
      const preferences = host.preferences();
      const loaded = host.loaded();
      startToolsOnLaunch.checked = preferences.startToolsOnLaunch;
      setDisabled(startToolsOnLaunch, !loaded);
      autoUpdate.checked = preferences.autoUpdate;
      setDisabled(autoUpdate, !loaded);
      renderShortcuts();
      for (const button of [...languageButtons, ...themeButtons, ...channelButtons, ...notificationModeButtons]) setDisabled(button, !loaded);
      // With the sound off, its choices keep their place and turn off.
      const soundOff = !loaded || !preferences.notifications.sound;
      for (const button of soundNameButtons) setDisabled(button, soundOff);
      setDisabled(notificationSoundPlay, soundOff);
      setDisabled(notificationSound, !loaded);
    },
    /** Shows the state of the Accessibility permission in Permissions and privacy, in the title bar and in the switch that needs it. */
    renderPermission(): void {
      const accessibility = host.accessibility();
      const unsupported = accessibility === "unsupported";
      // A system without the list asks from the tool, so Settings has nothing to point at.
      const permissionPending = desktop.showsPermissions && desktop.showsAccessibility && accessibility === "required";
      settingsPreferences.toggleAttribute("data-permission-pending", permissionPending);
      settingsPreferences.toggleAttribute("data-permission-granted", accessibility === "granted");
      setHidden(settingsPermissionDot, !permissionPending);
      pending("permissions", permissionPending ? host.translate("accessibilityPending") : "");
      if (permissionPending) setAttribute(settingsButton, "aria-describedby", settingsPermissionState.id);
      else settingsButton.removeAttribute("aria-describedby");
      // Hiding while sharing needs Accessibility: without it the switch is off, says why beside its name, and the fix is one click away.
      const needs = desktop.hidingNeedsAccessibility;
      renderSharing(!needs || accessibility === "granted");
      setHidden(sharingMissing.root, !(needs && (accessibility === "required" || accessibility === "unavailable")));
      sharingMissing.allow.disabled = host.accessibilityOpening() || unsupported;
      permissions.render();
    },
    /** The button that asks for Accessibility in Settings, for the controls that block it in a window of a device. */
    accessibilityButtons: () => [sharingMissing.allow, permissions.button("accessibility", "allow")],
    /** Sets the words that the view keeps outside the page's `data-text` keys. */
    retranslate(): void {
      setText(settingsPermissionState, host.translate("accessibilityPending"));
      tabs.retranslate();
      permissions.retranslate();
      setAttribute(tabs.bar, "aria-label", host.translate("settings"));
      renderNotificationPermission();
      renderShortcuts();
    },
  };
}

export type Settings = ReturnType<typeof mountSettings>;
