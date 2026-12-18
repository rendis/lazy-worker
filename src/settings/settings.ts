import "./settings.css";
import {
  desktop, type ActivityAccessibility, type LauncherShortcut, type LauncherShortcutStatus, type NotificationMode, type NotificationPermission, type Preferences, type SoundName, type Theme,
  type UpdateChannel,
} from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { h, setAttribute, setCollapse, setDisabled, setText } from "../ui/dom";
import { fadeText, setHidden, swapPage } from "../ui/motion";
import { formatShortcut, heldModifierParts, isModifierKey, shortcutFromEvent, shortcutParts } from "../ui/shortcut";
import { askKnown } from "../ui/permission";
import { tabset } from "../ui/tabs";
import { permissionMissing } from "../ui/ui";
import { mountPermissions } from "./permissions";

/** The settings of the page that this view saves. */
type SettingsKey = "language" | "theme" | "hideWhileSharing" | "startToolsOnLaunch" | "notifications" | "updateChannel" | "autoUpdate" | "launcherShortcut";
type SettingsSection = "notifications" | "permissions" | "about";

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
  const settingsPermissionState = h("span", { class: "visually-hidden", id: "settings-permission-state" }, host.translate("accessibilityPending"));
  settingsPreferences.append(settingsPermissionState);
  const loginLaunch = element<HTMLInputElement>("login-launch");
  const startToolsOnLaunch = element<HTMLInputElement>("start-tools-on-launch");
  const autoUpdate = element<HTMLInputElement>("auto-update");
  const hideWhileSharing = element<HTMLInputElement>("hide-while-sharing");
  const launcherEnabled = element<HTMLInputElement>("launcher-enabled");
  // Settings and the setup guide share the same shortcut controls, like language and appearance.
  const launcherShortcutFields = [...document.querySelectorAll<HTMLElement>("[data-launcher-field]")];
  const launcherShortcutButtons = [...document.querySelectorAll<HTMLButtonElement>("[data-launcher-shortcut]")];
  const launcherClearButtons = [...document.querySelectorAll<HTMLButtonElement>("[data-launcher-clear]")];
  const launcherPresetLists = [...document.querySelectorAll<HTMLElement>("[data-launcher-presets]")];
  const launcherStatusNotes = [...document.querySelectorAll<HTMLElement>("[data-launcher-status]")];
  let recordingShortcutButton: HTMLButtonElement | undefined;
  let heldModifiers: string[] = [];
  let launcherStatus: LauncherShortcutStatus | undefined;
  let shortcutError: Message | undefined;
  let shortcutVerified = false;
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

  setHidden(element("settings-presentation"), !desktop.showPresentationPrivacy);
  setHidden(element("login-launch-setting"), !desktop.macApp);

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

  // Permissions and privacy: the rows of what macOS lets the person decide, with the switch that hides Lazy Worker while sharing.
  const permissions = mountPermissions({
    translate: host.translate, remote, accessibility: host.accessibility, accessibilityOpening: host.accessibilityOpening,
    openAccessibility: host.openAccessibility, openRoute: host.openRoute, notificationMode: () => host.preferences().notifications.mode,
    fail: host.fail, errorMessage: host.errorMessage,
  }, element("permission-column"), element("settings-presentation"));
  // Where the switch cannot be turned on, it says why and leads to the fix.
  const sharingMissing = permissionMissing({ feature: "hideWhileSharing" });
  element("sharing-missing").append(sharingMissing.root);
  sharingMissing.allow.addEventListener("click", () => host.openAccessibility());
  // The person allows something in System Settings and comes back: the rows read again, which never asks anything.
  window.addEventListener("focus", () => {
    if (!settingsPreferences.closest("[data-module-view]")?.hasAttribute("hidden")) void permissions.refresh();
  });

  /** A section of Settings whose content waits for the person carries the pending dot on its tab, with its word for assistive technology. */
  function pending(id: SettingsSection, text: string): void {
    tabs.summary(id, text, text ? "pending" : false);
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
  }

  async function refreshNotificationPermission(): Promise<void> {
    if (remote) return;
    notificationPermissionState = await desktop.getNotificationPermission().catch(() => "unknown" as const);
    renderNotificationPermission();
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
      host.fail(host.errorMessage(error, enabled === undefined ? "loginLaunchCheckFailed" : "loginLaunchSaveFailed"));
    } finally {
      loginLaunchPending = false;
    }
  }

  function renderTheme(animate: boolean): void {
    const preferences = host.preferences();
    const theme = preferences.theme === "system"
      ? (systemAppearance.matches ? "dark" : "light")
      : preferences.theme;
    // The boot script reads this before the first paint of the next launch.
    if (host.loaded()) {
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
  function sameShortcut(a: LauncherShortcut, b: LauncherShortcut): boolean {
    return a.alt === b.alt && a.cmd === b.cmd && a.ctrl === b.ctrl && a.shift === b.shift && a.key.toLowerCase() === b.key.toLowerCase();
  }

  function renderLauncherShortcut(): void {
    const shortcut = host.preferences().launcherShortcut;
    const loaded = host.loaded();
    const spaceWord = host.translate("launcherSpaceKey");
    const parts = shortcutParts(shortcut, spaceWord);
    const formatted = formatShortcut(shortcut, spaceWord);
    const hasKey = parts.length > 0;
    const controlsDisabled = !loaded || !shortcut.enabled;
    // Show keycaps when a key is saved and either the switch is off (dimmed in place) or cleanly registered.
    const showAssignedKey = hasKey && (
      !shortcut.enabled
      || launcherStatus === undefined
      || (launcherStatus.registered && launcherStatus.conflict === undefined)
    );

    for (const field of launcherShortcutFields) {
      const button = field.querySelector<HTMLButtonElement>("[data-launcher-shortcut]");
      const clearBtn = field.querySelector<HTMLButtonElement>("[data-launcher-clear]");
      const active = button !== null && recordingShortcutButton === button;
      field.dataset.recording = String(active);
      if (controlsDisabled) field.dataset.disabled = "true";
      else delete field.dataset.disabled;

      if (button) {
        if (active) {
          if (heldModifiers.length > 0) {
            button.replaceChildren(
              ...heldModifiers.map(glyph => h("kbd", { class: "shortcut-kbd" }, glyph)),
              h("span", { class: "shortcut-ellipsis" }, "…"),
            );
          } else {
            button.replaceChildren(h("span", { class: "shortcut-listening" }, host.translate("launcherShortcutPress")));
          }
        } else if (showAssignedKey) {
          button.replaceChildren(...parts.map(glyph => h("kbd", { class: "shortcut-kbd" }, glyph)));
        } else {
          button.replaceChildren(h("span", { class: "shortcut-placeholder" }, host.translate("launcherShortcutSet")));
        }
        button.title = host.translate("launcherShortcutClickHint");
        setAttribute(button, "aria-label", showAssignedKey ? formatted : host.translate("launcherShortcutSet"));
      }

      if (clearBtn) {
        const canClear = showAssignedKey && !active;
        setHidden(clearBtn, !canClear);
        setDisabled(clearBtn, controlsDisabled);
        const clearLabel = host.translate("launcherShortcutClear");
        clearBtn.title = clearLabel;
        setAttribute(clearBtn, "aria-label", clearLabel);
      }
    }

    // Suggested base presets stay in place even when toggled off so toggling never jumps the layout.
    const presets = launcherStatus?.presets ?? [];
    for (const container of launcherPresetLists) {
      if (controlsDisabled) container.dataset.disabled = "true";
      else delete container.dataset.disabled;
      if (presets.length === 0) {
        container.replaceChildren();
        continue;
      }
      const presetLabel = h("span", { class: "shortcut-presets-label" }, host.translate("launcherSuggestedLabel"));
      const presetButtons = presets.map(entry => {
        const label = formatShortcut(entry.shortcut, spaceWord);
        const selected = showAssignedKey && sameShortcut(entry.shortcut, shortcut);
        const conflicted = entry.conflict !== undefined;
        const tag = entry.conflict === "system"
          ? host.translate("launcherConflictTag")
          : entry.conflict === "inUse"
            ? host.translate("launcherConflictInUseTag")
            : undefined;
        const btn = h(
          "button",
          {
            type: "button",
            class: "shortcut-preset",
            "aria-pressed": String(selected),
            ...(conflicted ? { "data-conflict": "true" } : {}),
            disabled: controlsDisabled,
          },
          h("span", {}, label),
          tag ? h("span", { class: "shortcut-preset-tag" }, tag) : undefined,
        ) as HTMLButtonElement;
        btn.addEventListener("click", () => {
          stopShortcutRecording();
          shortcutError = undefined;
          shortcutVerified = false;
          applyLauncherShortcut({ ...entry.shortcut, enabled: true });
        });
        return btn;
      });
      container.replaceChildren(presetLabel, ...presetButtons);
    }

    // Inline status / conflict / verification message with reserved height so toggling never jumps.
    let statusText = "";
    let statusTone: "warning" | "ok" | "" = "";
    if (!shortcut.enabled) {
      statusText = host.translate("launcherShortcutOffHint");
    } else if (recordingShortcutButton) {
      statusText = host.translate("launcherShortcutRecordingHint");
    } else if (shortcutError) {
      statusText = host.translate(shortcutError);
      statusTone = "warning";
    } else if (launcherStatus?.conflict === "system") {
      statusText = host.translate("launcherConflictSystem").replace("{shortcut}", formatted);
      statusTone = "warning";
    } else if (launcherStatus?.conflict === "inUse") {
      statusText = host.translate("launcherConflictApp").replace("{shortcut}", formatted);
      statusTone = "warning";
    } else if (launcherStatus?.conflict === "unavailable") {
      statusText = host.translate("shortcutUnavailable");
      statusTone = "warning";
    } else if (shortcutVerified && showAssignedKey) {
      statusText = host.translate("launcherShortcutVerified").replace("{shortcut}", formatted);
      statusTone = "ok";
    } else if (loaded && showAssignedKey) {
      statusText = host.translate("launcherShortcutTestHint").replace("{shortcut}", formatted);
    } else if (loaded && launcherStatus !== undefined) {
      statusText = host.translate("launcherShortcutEmptyHint");
    }

    for (const note of launcherStatusNotes) {
      note.textContent = statusText;
      if (statusTone && shortcut.enabled) note.dataset.tone = statusTone;
      else note.removeAttribute("data-tone");
      if (controlsDisabled) note.dataset.disabled = "true";
      else delete note.dataset.disabled;
    }
  }

  async function refreshLauncherStatus(): Promise<void> {
    if (remote) return;
    try {
      launcherStatus = await desktop.getLauncherStatus();
      renderLauncherShortcut();
    } catch {
      // Keep last known status.
    }
  }

  if (!remote) {
    void desktop.onLauncherHotkeyFired(() => {
      shortcutError = undefined;
      shortcutVerified = true;
      renderLauncherShortcut();
    }).catch(() => {});
  }

  function clearLauncherShortcut(): void {
    stopShortcutRecording();
    applyLauncherShortcut({
      enabled: host.preferences().launcherShortcut.enabled,
      alt: false,
      cmd: false,
      ctrl: false,
      shift: false,
      key: "",
    });
  }

  function onRecorderKeyDown(event: KeyboardEvent): void {
    if (!recordingShortcutButton) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.key === "Escape") {
      stopShortcutRecording();
      return;
    }
    if ((event.key === "Backspace" || event.key === "Delete") && !event.altKey && !event.metaKey && !event.ctrlKey) {
      clearLauncherShortcut();
      return;
    }
    if (isModifierKey(event.code)) {
      heldModifiers = heldModifierParts(event);
      renderLauncherShortcut();
      return;
    }
    const captured = shortcutFromEvent(event);
    if (!captured) {
      shortcutError = "shortcutInvalid";
      heldModifiers = [];
      stopShortcutRecording();
      return;
    }
    stopShortcutRecording();
    applyLauncherShortcut({ ...captured, enabled: true });
    renderLauncherShortcut();
  }

  function onRecorderKeyUp(event: KeyboardEvent): void {
    if (!recordingShortcutButton) return;
    heldModifiers = heldModifierParts(event);
    renderLauncherShortcut();
  }

  function onRecorderPointerDown(event: PointerEvent): void {
    if (!recordingShortcutButton) return;
    const target = event.target as HTMLElement | null;
    if (target?.closest("[data-launcher-field]")) return;
    stopShortcutRecording();
  }

  function startShortcutRecording(button: HTMLButtonElement): void {
    if (button.disabled) return;
    if (recordingShortcutButton === button) {
      stopShortcutRecording();
      return;
    }
    recordingShortcutButton = button;
    heldModifiers = [];
    shortcutError = undefined;
    window.addEventListener("keydown", onRecorderKeyDown, true);
    window.addEventListener("keyup", onRecorderKeyUp, true);
    window.addEventListener("pointerdown", onRecorderPointerDown, true);
    renderLauncherShortcut();
    button.focus();
  }

  function stopShortcutRecording(): void {
    if (!recordingShortcutButton) return;
    recordingShortcutButton = undefined;
    heldModifiers = [];
    window.removeEventListener("keydown", onRecorderKeyDown, true);
    window.removeEventListener("keyup", onRecorderKeyUp, true);
    window.removeEventListener("pointerdown", onRecorderPointerDown, true);
    renderLauncherShortcut();
  }

  function applyLauncherShortcut(next: LauncherShortcut): void {
    shortcutError = undefined;
    shortcutVerified = false;
    choose("launcherShortcut", next);
  }

  launcherEnabled.addEventListener("change", () => {
    stopShortcutRecording();
    applyLauncherShortcut({ ...host.preferences().launcherShortcut, enabled: launcherEnabled.checked });
  });

  for (const button of launcherShortcutButtons) {
    button.addEventListener("click", event => {
      event.stopPropagation();
      startShortcutRecording(button);
    });
  }

  for (const clearBtn of launcherClearButtons) {
    clearBtn.addEventListener("click", event => {
      event.stopPropagation();
      clearLauncherShortcut();
    });
  }

  autoUpdate.addEventListener("change", () => {
    choose("autoUpdate", autoUpdate.checked);
  });
  hideWhileSharing.addEventListener("change", () => choose("hideWhileSharing", hideWhileSharing.checked));

  return {
    /** Opens a section by its id. */
    select: (id: "general" | SettingsSection) => tabs.select(id),
    pending,
    /** The version that the About section shows. */
    setVersion(version: string): void {
      runningVersion = version;
      setText(element("app-version"), version);
      setHidden(element("settings-version"), false);
      renderChannelNote();
    },
    /** Reads what only the system knows, when the view opens or the window comes back. */
    refresh(): void {
      void updateLoginLaunch();
      void refreshNotificationPermission();
      void refreshLauncherStatus();
      void permissions.refresh();
    },
    shortcutSaved(): void {
      shortcutError = undefined;
      void refreshLauncherStatus();
    },
    shortcutFailed(message: Message): void {
      shortcutError = message;
      shortcutVerified = false;
      renderLauncherShortcut();
      void refreshLauncherStatus();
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
      if (JSON.stringify(previous?.launcherShortcut) !== JSON.stringify(preferences.launcherShortcut) || previous?.language !== preferences.language) {
        if (previous === undefined) void refreshLauncherStatus();
        renderLauncherShortcut();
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
      launcherEnabled.checked = preferences.launcherShortcut.enabled;
      setDisabled(launcherEnabled, !loaded);
      for (const button of launcherShortcutButtons) {
        setDisabled(button, !loaded || !preferences.launcherShortcut.enabled);
      }
      renderLauncherShortcut();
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
      const permissionPending = desktop.showsAccessibility && accessibility === "required";
      settingsPreferences.toggleAttribute("data-permission-pending", permissionPending);
      settingsPreferences.toggleAttribute("data-permission-granted", accessibility === "granted");
      setHidden(settingsPermissionDot, !permissionPending);
      pending("permissions", permissionPending ? host.translate("accessibilityPending") : "");
      if (permissionPending) setAttribute(settingsButton, "aria-describedby", settingsPermissionState.id);
      else settingsButton.removeAttribute("aria-describedby");
      // Hiding while sharing needs Accessibility: without it the switch is off, says why beside its name, and the fix is one click away.
      const needs = desktop.macApp || desktop.showsAccessibility;
      hideWhileSharing.checked = host.preferences().hideWhileSharing && (!needs || accessibility === "granted");
      setDisabled(hideWhileSharing, !host.loaded() || (needs && accessibility !== "granted"));
      setHidden(sharingMissing.root, !(desktop.showsAccessibility && (accessibility === "required" || accessibility === "unavailable")));
      sharingMissing.allow.disabled = host.accessibilityOpening() || unsupported;
      permissions.render();
    },
    /** The button that asks for Accessibility in Settings, for the controls that block it in a window of a device. */
    accessibilityButtons: () => [sharingMissing.allow, permissions.button("accessibility", "allow")],
    /** Sets the words that the view keeps outside the page's `data-text` keys. */
    retranslate(): void {
      tabs.retranslate();
      permissions.retranslate();
      setAttribute(tabs.bar, "aria-label", host.translate("settings"));
      renderNotificationPermission();
      renderLauncherShortcut();
    },
  };
}

export type Settings = ReturnType<typeof mountSettings>;
