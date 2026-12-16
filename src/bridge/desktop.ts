import type { MeetingSource } from "./meeting-types";
import { getVersion } from "@tauri-apps/api/app";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { type Language } from "../i18n/messages";
import {
  type ActionDraft, type ActionRun, type AppMirror, type AppMirrorPermission, type AppMirrorStatus, type SmoothMirror, type ActionSchedule, type ActivityAccessibility, type ActivityAwake, type AppNotification,
  type CaffeinateSettings, type CommandLine, type CopiedLine, type DevicesOverview, type DiscoveredDevice, type HubShare,
  type HubShareList, type LidMode, type LidStatus, type LinkStreams, type LostLaunch, type MailboxConversation, type MailboxParty, type MailboxPasted, type UpdateChannel,
  type MailboxSummary, type MeetingChange, type MeetingDocument, type MeetingEngine, type MeetingFilter, type MeetingFolder,
  type MeetingLibrary, type MeetingModel, type MeetingModelKind, type MeetingPlan, type MeetingPlanFlow, type MeetingRole, type MeetingsPlans,
  type MeetingVoice, type MeetingVoices, type MeetingsSettings, type MeetingsState, type NotificationPermission, type NotificationSettings,
  type OpenedPairing, type PairingPermissions, type PassThroughCheck, type Preferences, type ProviderLogEntry, type ProviderModelList,
  type ProviderServer, type ProviderServerState, type ProviderStatus, type ProviderTemplate, type ProviderTest, type ProxyApp,
  type ProxyCopy, type ProxyInstalls, type ProxyLogEntry, type ProxyNetwork, type ProxyPeer, type ProxySettings, type RemoteAccess,
  type RemoteApp, type RemoteDevice, type RemoteLogEntry, type RunFor, type RunningProcess, type SavedAction, type ScreenSharing,
  type SearchAnswer, type SharedProviders, type ShellState, type SoundName, type Statuses, type Theme, type UpdateProgress, type UpdateStatus, type VoiceInput,
  type VoiceReading,
} from "./desktop-types";
import { type FileListing, type FileShare, type FilesGranted, type FilesMode, type FilesScope, type Transfer } from "./files";
import { previewPicture } from "./meeting-library-sample";
import * as preview from "./preview";
import { native, previewQuery, previewVersion } from "./preview/base";
import { linkListeners, remoteId, reportLink } from "./preview/gate";
import { type Session, type Viewer, isLinkError } from "./remote";
import { type ToolId } from "./tools";
export * from "./desktop-types";

export type MeetingSpeakerTarget = { kind: "self" } | { kind: "known"; id: string };

const macApp = native && navigator.userAgent.includes("Macintosh");
/** Every native call goes through the one `dispatch` command, which decides the access in Rust. */
/** The arguments of `call` for a request about the actions of this device (`target` is `null`) or of another one. */
function actionRequest(target: string | null, command: string, args: object): [string, object] {
  return target === null ? [command, args] : ["remoteCall", { id: target, request: { command, args } }];
}

function call<T>(command: string, args?: object): Promise<T> {
  return invoke<T>("dispatch", { request: { command, args } }).then(
    value => {
      if (remoteId !== null) reportLink(undefined);
      return value;
    },
    (error: unknown) => {
      // In a window that controls a device, a failed link is a state of the window and not of the request.
      if (remoteId !== null && isLinkError(error)) reportLink(error);
      throw error;
    },
  );
}

/** The listeners of the preview's update download. */
const updateProgressListeners = new Set<(progress: UpdateProgress) => void>();

export const desktop = {
  /** The device that this window controls, or `null` in the panel. */
  remote: remoteId === null ? null : { id: remoteId },
  /** Calls `listener` with an error code when the link to the controlled device fails, and with nothing when it works again. */
  onLink(listener: (error: string | undefined) => void): void {
    linkListeners.add(listener);
  },
  /** The language and theme of the person at this window. They are always read on this device. */
  async getViewer(): Promise<Viewer> {
    if (native) return call("getViewer");
    return preview.preferences.getViewer();
  },
  /** Who answers, what this device may do there, and the version. */
  async getSession(): Promise<Session> {
    if (native) return call("getSession");
    return preview.devices.getSession();
  },
  /** The name of the device before its session answers: the address of the window in the app, and the sample name in a preview. */
  async remoteName(): Promise<string> {
    // The app puts the name in the address of the window, as text, and this window may not read its own title.
    if (native) return (previewQuery.get("name") ?? "").slice(0, 80);
    return preview.devices.remoteName();
  },
  /** Opens the window that controls a paired device, or brings it forward. */
  async openRemoteWindow(id: string): Promise<void> {
    if (native) return call("openRemoteWindow", { id });
    return preview.devices.openRemoteWindow(id);
  },
  /** The tools of another device, read for the Devices view. */
  async remoteStatuses(id: string): Promise<Statuses> {
    if (native) return call("remoteCall", { id, request: { command: "getStatuses" } });
    return preview.devices.remoteStatuses(id);
  },
  async remoteSession(id: string): Promise<Session> {
    if (native) return call("remoteCall", { id, request: { command: "getSession" } });
    return preview.devices.remoteSession(id);
  },
  /** Turns a tool of another device on or off. Control there covers its Pass-through too. */
  async remoteSetToolActive(id: string, tool: ToolId, active: boolean): Promise<Statuses> {
    if (native) return call("remoteCall", { id, request: { command: "setToolActive", args: { tool, active } } });
    return preview.devices.remoteSetToolActive(id, tool, active);
  },
  /** The installed applications of another device, and which are open. The device decides who may ask. */
  async remoteApplications(id: string): Promise<RemoteApp[]> {
    if (native) return call("remoteCall", { id, request: { command: "listApplications" } });
    return preview.devices.remoteApplications(id);
  },
  /** Opens an application of another device. The device checks that the identifier is one that it listed. */
  async remoteOpenApplication(id: string, bundleId: string): Promise<void> {
    if (native) return call("remoteCall", { id, request: { command: "openApplication", args: { bundleId } } });
    return preview.devices.remoteOpenApplication(bundleId);
  },
  /** Asks an open application of another device to quit, as its own Quit command does there. */
  async remoteQuitApplication(id: string, bundleId: string): Promise<void> {
    if (native) return call("remoteCall", { id, request: { command: "quitApplication", args: { bundleId } } });
    return preview.devices.remoteQuitApplication(bundleId);
  },
  /** What this device needs to share an application, and has. */
  async getAppMirrorStatus(): Promise<AppMirrorStatus> {
    if (native) return call("getAppMirrorStatus");
    return preview.devices.getAppMirrorStatus();
  },
  /** The same for another device. It needs the Use applications capability there. */
  async remoteAppMirrorStatus(id: string): Promise<AppMirrorStatus> {
    if (native) return call("remoteCall", { id, request: { command: "getAppMirrorStatus" } });
    return preview.devices.remoteAppMirrorStatus(id);
  },
  /** Asks macOS for one permission of this device. Only the person at this device does it. */
  async requestAppMirrorAccess(permission: AppMirrorPermission): Promise<AppMirrorStatus> {
    if (native) return call("requestAppMirrorAccess", { permission });
    return preview.devices.requestAppMirrorAccess(permission);
  },
  /** Shows an application of a controlled device in a window here, or brings its window to the front. */
  async useApplication(id: string, bundleId: string): Promise<void> {
    if (native) return call("useApplication", { id, bundleId });
    return preview.devices.useApplication(id, bundleId);
  },
  /** The applications shown in a window here now. */
  async getAppMirrors(): Promise<AppMirror[]> {
    if (native) return call("getAppMirrors");
    return preview.devices.getAppMirrors();
  },
  /** Calls `refresh` when the applications shown here change. */
  async onAppMirrorsChanged(refresh: () => void): Promise<void> {
    if (native) await listen("app-mirrors-changed", refresh);
    else preview.devices.onAppMirrorsChanged(refresh);
  },
  /** Closes the window of an application shown here. */
  async endAppMirror(id: string, bundleId: string): Promise<void> {
    if (native) return call("endAppMirror", { id, bundleId });
    return preview.devices.endAppMirror(id, bundleId);
  },
  /** The applications that Quick start shows here. */
  async getAppMirrorQuickStart(): Promise<AppMirror[]> {
    if (native) return call("getAppMirrorQuickStart");
    return preview.devices.getAppMirrorQuickStart();
  },
  async setAppMirrorQuickStart(id: string, bundleId: string, on: boolean): Promise<void> {
    if (native) return call("setAppMirrorQuickStart", { id, bundleId, on });
    return preview.devices.setAppMirrorQuickStart(id, bundleId, on);
  },
  /** Whether this device prioritizes smoothness, and whether its one-time administrator step is done. */
  async getSmoothMirror(): Promise<SmoothMirror> {
    if (native) return call("getSmoothMirror");
    return preview.devices.getSmoothMirror();
  },
  async remoteSmoothMirror(id: string): Promise<SmoothMirror> {
    if (native) return call("remoteCall", { id, request: { command: "getSmoothMirror" } });
    return preview.devices.remoteSmoothMirror(id);
  },
  /** Turns it on or off at this device. The first time on, macOS asks for an administrator password. */
  async setSmoothMirror(on: boolean): Promise<SmoothMirror> {
    if (native) return call("setSmoothMirror", { on });
    return preview.devices.setSmoothMirror(on);
  },
  /** The address of the cached icon of an application of another device, or `null` when it has none. */
  async remoteAppIcon(id: string, bundleId: string, version: string): Promise<string | null> {
    if (native) {
      const { path } = await call<{ path: string }>("getCachedIcon", { id, bundleId, version });
      return convertFileSrc(path);
    }
    return preview.devices.remoteAppIcon(bundleId);
  },
  /** Saves up to three applications that the Devices view shows first for a device. */
  async setPinnedApps(id: string, bundleIds: string[]): Promise<void> {
    if (native) return call("setPinnedApps", { id, bundleIds });
    return preview.devices.setPinnedApps(bundleIds);
  },
  /** The actions of this device, with their commands. */
  async listActions(): Promise<SavedAction[]> {
    if (native) return call("listActions");
    return preview.actions.listActions();
  },
  /** The actions of another device, without their commands. The device decides who may ask. */
  async remoteListActions(id: string): Promise<SavedAction[]> {
    if (native) return call("remoteCall", { id, request: { command: "listActions" } });
    return preview.actions.remoteListActions(id);
  },
  /** Writing an action is for the person at the device that holds it. */
  async createAction(draft: ActionDraft): Promise<void> {
    if (native) return call("createAction", { ...draft });
    return preview.actions.createAction(draft);
  },
  async updateAction(id: string, draft: ActionDraft): Promise<void> {
    if (native) return call("updateAction", { id, ...draft });
    return preview.actions.updateAction(id, draft);
  },
  async deleteAction(id: string): Promise<void> {
    if (native) return call("deleteAction", { id });
    return preview.actions.deleteAction(id);
  },
  /** Starts an action of this device (`target` is `null`) or of another one, and returns the id of the run. */
  async runAction(target: string | null, id: string): Promise<{ runId: string }> {
    if (native) return call<{ runId: string }>(...actionRequest(target, "runAction", { id }));
    return preview.actions.runAction(target, id);
  },
  async getActionRun(target: string | null, runId: string): Promise<ActionRun> {
    if (native) return call<ActionRun>(...actionRequest(target, "getActionRun", { runId }));
    return preview.actions.getActionRun(target, runId);
  },
  async stopActionRun(target: string | null, runId: string): Promise<void> {
    if (native) return call<void>(...actionRequest(target, "stopActionRun", { runId }));
    return preview.actions.stopActionRun(target, runId);
  },
  async scheduleAction(target: string | null, id: string, schedule: ActionSchedule, notifyOnFailure: boolean): Promise<void> {
    if (native) return call<void>(...actionRequest(target, "scheduleAction", { id, schedule, notifyOnFailure }));
    return preview.actions.scheduleAction(target, id, schedule, notifyOnFailure);
  },
  async clearSchedule(target: string | null, id: string): Promise<void> {
    if (native) return call<void>(...actionRequest(target, "clearSchedule", { id }));
    return preview.actions.clearSchedule(target, id);
  },
  macApp,
  /** The permission states of Accessibility show on macOS, and in a browser preview with `?accessibility=<state>`. */
  showsAccessibility: macApp || (!native && previewQuery.has("accessibility")),
  /** True when the Devices view shows sample data, because no native app answers. */
  sampleDevices: !native,
  showWindowTitlebar: !native || macApp,
  showUpdateCheck: !native || macApp,
  showPresentationPrivacy: !native || macApp,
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
  async saveNotifications(settings: NotificationSettings): Promise<void> {
    if (native) return call("setNotificationPreferences", settings);
    return preview.preferences.saveNotifications(settings);
  },
  /** Plays a notification sound. A browser preview has none. */
  async playNotificationSound(soundName: SoundName): Promise<void> {
    if (macApp) await call("playNotificationSound", { soundName });
  },
  /** Whether macOS lets the app show banners. A preview shows a blocked app with `?notify-denied` and an unasked one with `?notify-ask`. */
  async getNotificationPermission(): Promise<NotificationPermission> {
    if (macApp) return call("getNotificationPermission");
    return preview.system.getNotificationPermission();
  },
  /** Asks macOS again. It shows its prompt only while the person has not answered. */
  async requestNotificationPermission(): Promise<void> {
    if (macApp) await call("requestNotificationPermission");
  },
  /** Opens the Notifications pane of System Settings at this app. */
  async openNotificationSettings(): Promise<void> {
    if (macApp) await call("openNotificationSettings");
  },
  /** Calls `refresh` when the person answers the macOS prompt. */
  async onNotificationPermission(refresh: () => void): Promise<void> {
    if (macApp) await listen("notification-permission-changed", refresh);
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
  /** Calls `refresh` when a hub that controls this Mac tells it what it shares: when its link comes up, and on each change. */
  async onHubSharesChanged(refresh: () => void): Promise<void> {
    if (native) await listen("hub-shares-changed", refresh);
  },
  /** One conversation of the mailbox, newest last. */
  async mailboxList(party: MailboxParty): Promise<MailboxConversation> {
    if (native) return call("mailboxList", { party });
    return preview.mailbox.mailboxList(party);
  },
  /** The unread count of every conversation, and whether each device allows the mailbox. */
  async mailboxSummary(): Promise<MailboxSummary[]> {
    if (native) return call("mailboxSummary");
    return preview.mailbox.mailboxSummary();
  },
  /** Asks a device that this one controls for what waits for this one, now. */
  async mailboxCheck(party: MailboxParty): Promise<void> {
    if (native) return call("mailboxCheck", { party });
  },
  /** With `secret`, the text stays in memory only on both devices, and expires after 10 minutes. */
  async mailboxSendText(party: MailboxParty, text: string, secret = false): Promise<void> {
    if (native) return call("mailboxSendText", { party, text, secret });
    return preview.mailbox.mailboxSendText(party, text, secret);
  },
  /** Sends files and folders that the person chose. A folder is compressed first. */
  async mailboxSendPaths(party: MailboxParty, paths: string[]): Promise<void> {
    if (native) return call("mailboxSendPaths", { party, paths });
    return preview.mailbox.mailboxSendPaths(party, paths);
  },
  /**
   * Sends the files and folders, or else the picture, that the person pasted. The app reads its own pasteboard, never
   * what the webview saw. `none` means it held neither, so the text of the paste can go into the field.
   */
  async mailboxPaste(party: MailboxParty): Promise<MailboxPasted> {
    if (native) return call("mailboxPaste", { party });
    return preview.mailbox.mailboxPaste();
  },
  async mailboxCancel(party: MailboxParty, id: string): Promise<void> {
    if (native) return call("mailboxCancel", { party, id });
    return preview.mailbox.mailboxCancel(party, id);
  },
  async mailboxRetry(party: MailboxParty, id: string): Promise<void> {
    if (native) return call("mailboxRetry", { party, id });
    return preview.mailbox.mailboxRetry(party, id);
  },
  async mailboxRemove(party: MailboxParty, id: string): Promise<void> {
    if (native) return call("mailboxRemove", { party, id });
    return preview.mailbox.mailboxRemove(party, id);
  },
  async mailboxClear(party: MailboxParty): Promise<void> {
    if (native) return call("mailboxClear", { party });
    return preview.mailbox.mailboxClear(party);
  },
  async mailboxMarkRead(party: MailboxParty): Promise<void> {
    if (native) return call("mailboxMarkRead", { party });
    return preview.mailbox.mailboxMarkRead(party);
  },
  /** Puts a secret that arrived on the pasteboard. The app reads it from memory, so it never passes through here. */
  async mailboxCopySecret(party: MailboxParty, id: string): Promise<void> {
    if (native) return call("mailboxCopySecret", { party, id });
  },
  /** Shows a file that arrived in Finder. A preview has no Finder. */
  async mailboxReveal(party: MailboxParty, id: string): Promise<void> {
    if (native) return call("mailboxReveal", { party, id });
  },
  async mailboxOpen(party: MailboxParty, id: string): Promise<void> {
    if (native) return call("mailboxOpen", { party, id });
  },
  /** Where files that arrive are saved. `null` goes back to Downloads. */
  async mailboxSetFolder(folder: string | null): Promise<void> {
    if (native) return call("mailboxSetFolder", { folder });
  },
  /** Calls `changed` with the conversation that changed. */
  async onMailboxChanged(changed: (party: MailboxParty) => void): Promise<void> {
    if (native) await listen<MailboxParty>("mailbox-changed", event => changed(event.payload));
    else preview.mailbox.onMailboxChanged(changed);
  },
  /** Calls `changed` when a device that controlled this one ended its own access from there. */
  async onPeersChanged(changed: () => void): Promise<void> {
    if (native) await listen("peers-changed", () => changed());
  },
  /** Calls `open` with the place that a click on a macOS banner or the menu bar asks for. */
  async onNotificationOpen(open: (route: string) => void): Promise<void> {
    if (native) await listen<string>("notification-open", event => open(event.payload));
  },
  /** Calls `open` when the floating window of a recording asks the panel to open its meeting. */
  async onMeetingOpen(open: (meeting: string) => void): Promise<void> {
    if (native) await listen<{ id: string }>("meeting-open", event => open(event.payload.id));
  },
  async onFloatingNotes(apply: (edit: { id: string; base: string; notes: string; error: string | null }) => void): Promise<void> {
    if (native) await getCurrentWebviewWindow().listen<Parameters<typeof apply>[0]>("meeting-floating-notes", event => apply(event.payload));
  },
  async saveSeenVersion(version: string | null): Promise<void> {
    if (native) return call("setSeenVersion", { version });
    return preview.preferences.saveSeenVersion(version);
  },
  async saveUpdateChannel(channel: UpdateChannel): Promise<void> {
    if (native) return call("setUpdateChannel", { channel });
    return preview.preferences.saveUpdateChannel(channel);
  },
  async saveProxyRole(role: ProxySettings["role"]): Promise<void> {
    if (native) return call("setProxyRole", { role });
    return preview.ai.saveProxyRole(role);
  },
  async saveProxyPort(port: number): Promise<void> {
    if (native) return call("setProxyPort", { port });
    return preview.ai.saveProxyPort(port);
  },
  async saveRemotePower(remotePower: boolean): Promise<void> {
    if (native) return call("setRemotePower", { allowed: remotePower });
    return preview.ai.saveRemotePower(remotePower);
  },
  /** Saves the settings of Meetings. Only the person at this device does. */
  async saveMeetingsSettings(settings: MeetingsSettings): Promise<void> {
    if (native) return call("saveMeetingsSettings", { settings });
    return preview.meetings.saveMeetingsSettings(settings);
  },
  async previewMeetingWindow(language: Language, mode: MeetingsSettings["floatingMode"]): Promise<void> {
    if (native) return call("previewMeetingWindow");
    const params = new URLSearchParams({ demo: "1", lang: language, mode, theme: document.documentElement.dataset.theme ?? "light" });
    window.open(`floating.html?${params}`, "_blank", `noopener,popup,width=${mode === "both" ? 660 : 400},height=420`);
  },

  async getMeetingsState(): Promise<MeetingsState> {
    if (native) return call("getMeetingsState");
    return preview.meetings.getMeetingsState();
  },
  /** Asks the system for the microphone and answers what the person chose. Only the person at this device may. */
  async askMeetingMicrophone(): Promise<MeetingsState["microphone"]> {
    if (native) return call("askMeetingMicrophone");
    return preview.meetings.askMeetingMicrophone();
  },
  /** Opens the privacy pane of System Settings for one permission. */
  async openMeetingPrivacySettings(permission: "microphone" | "screenRecording"): Promise<void> {
    if (native) return call("openMeetingPrivacySettings", { permission });
  },
  async onMeetingRecordRequested(open: () => void): Promise<void> {
    if (native) await listen("meeting-record-requested", () => open());
  },
  async getMeetingSources(): Promise<MeetingSource[]> {
    if (native) return call("getMeetingSources");
    return preview.meetings.getMeetingSources();
  },
  async retryMeetingTranscription(id: string): Promise<void> {
    if (native) return call("retryMeetingTranscription", { id });
    return preview.meetings.retryMeetingTranscription(id);
  },
  async pauseMeetingRecording(paused: boolean): Promise<void> {
    if (native) return call("pauseMeetingRecording", { paused });
    return preview.meetings.pauseMeetingRecording(paused);
  },
  async createMeetingNotes(): Promise<string> {
    if (native) return call("createMeetingNotes");
    return preview.meetings.createMeetingNotes();
  },
  /** The caller chooses a program, "microphone" or "everything" explicitly. */
  async startMeetingRecording(source: string): Promise<void> {
    if (native) return call("startMeetingRecording", { source });
    return preview.meetings.startMeetingRecording(source);
  },
  /** Stops the recording and saves the meeting. */
  async stopMeetingRecording(): Promise<void> {
    if (native) return call("stopMeetingRecording");
    return preview.meetings.stopMeetingRecording();
  },
  /** Starts a model download, or goes on with a paused one from where its file ends. */
  async downloadMeetingModel(model: MeetingModelKind): Promise<void> {
    if (native) return call("downloadMeetingModel", { model });
    return preview.meetings.downloadMeetingModel(model);
  },
  /** Stops a download and keeps its unfinished file. */
  async pauseMeetingModel(model: MeetingModelKind): Promise<void> {
    if (native) return call("pauseMeetingModel", { model });
    return preview.meetings.pauseMeetingModel(model);
  },
  /** Stops a download, paused or running, and deletes its unfinished file. */
  async cancelMeetingModel(model: MeetingModelKind): Promise<void> {
    if (native) return call("cancelMeetingModel", { model });
    return preview.meetings.cancelMeetingModel(model);
  },
  /** Deletes a downloaded model to free its space. */
  async deleteMeetingModel(model: MeetingModelKind): Promise<void> {
    if (native) return call("deleteMeetingModel", { model });
    return preview.meetings.deleteMeetingModel(model);
  },
  /** Asks the engine of a job one short question. Answers how long it took, in milliseconds. */
  async testMeetingEngine(role: MeetingRole): Promise<{ millis: number }> {
    if (native) return call("testMeetingEngine", { role });
    return preview.meetings.testMeetingEngine();
  },
  /** The models that a plan or a provider server lists for the account, with the efforts each one takes. */
  async listMeetingModels(from: { plan: MeetingPlan } | { server: string }): Promise<MeetingModel[]> {
    if (native) return call("listMeetingModels", from);
    return preview.meetings.listMeetingModels(from);
  },
  /** Starts the sign-in of a plan and answers the code that the person types. The app waits for them and finishes by itself. */
  async startMeetingPlanSignIn(plan: MeetingPlan): Promise<MeetingPlanFlow> {
    if (native) return call("startMeetingPlanSignIn", { plan });
    return preview.meetings.startMeetingPlanSignIn(plan);
  },
  /** Opens the page where the code of a plan's sign-in is typed, in the default browser. The address is fixed in the app. */
  async openMeetingPlanPage(plan: MeetingPlan): Promise<void> {
    if (native) return call("openMeetingPlanPage", { plan });
    return preview.meetings.openMeetingPlanPage();
  },
  /** Opens the official install page of a built-in client in the default browser. The address is fixed in the app. */
  /** Lets the Keychain reads of a first launch go on, after the setup guide said why. macOS may ask then. */
  async allowKeychain(): Promise<void> {
    if (native) return call("allowKeychain");
  },
  /** Opens the notes of every version on GitHub in the browser. */
  async openReleasesPage(): Promise<void> {
    if (native) return call("openReleasesPage");
    window.open("https://github.com/rendis/lazy-worker/releases", "_blank", "noopener");
  },
  async openProxyInstallPage(client: string): Promise<void> {
    if (native) return call("openProxyInstallPage", { client });
    return preview.ai.openProxyInstallPage();
  },
  /** Copies text that was selected in a meeting view, concealed from clipboard managers. */
  async copyMeetingText(text: string): Promise<void> {
    if (native) return call("copyMeetingText", { text });
    return preview.system.copyMeetingText(text);
  },
  async cancelMeetingPlanSignIn(): Promise<void> {
    if (native) return call("cancelMeetingPlanSignIn");
    return preview.meetings.cancelMeetingPlanSignIn();
  },
  /** The window has focus again: asks the service now, because the person may have just finished. */
  async pollMeetingPlanSignIn(): Promise<void> {
    if (native) return call("pollMeetingPlanSignIn");
  },
  /** Asks each signed-in plan how much of it is left (at most once a minute) and answers the plans. */
  async refreshMeetingPlanUsage(): Promise<MeetingsPlans> {
    if (native) return call("refreshMeetingPlanUsage");
    return preview.meetings.refreshMeetingPlanUsage();
  },
  async signOutMeetingPlan(plan: MeetingPlan): Promise<void> {
    if (native) return call("signOutMeetingPlan", { plan });
    return preview.meetings.signOutMeetingPlan(plan);
  },
  /** "Actualizar resumen": updates the running summary of a meeting that runs, or writes the final one again. */
  async updateMeetingSummary(id: string): Promise<void> {
    if (native) return call("updateMeetingSummary", { id });
    return preview.meetings.updateMeetingSummary();
  },
  /** Writes the summary of a past meeting again with the engine, model and effort chosen for this one pass (Local-only). */
  async regenerateMeetingSummary(id: string, options: { engine?: MeetingEngine; model?: string; effort?: "low" | "medium" | "high" }): Promise<void> {
    if (native) return call("regenerateMeetingSummary", { id, ...options });
    return preview.meetings.regenerateMeetingSummary(id);
  },
  /** Makes the recovery phrase of the vault (24 words, shown once) and unlocks the vault first if the person has to. */
  async createMeetingRecoveryPhrase(): Promise<string> {
    if (native) return call("createMeetingRecoveryPhrase");
    return preview.meetings.createMeetingRecoveryPhrase();
  },
  /** Opens the vault: Touch ID or the account password when Settings ask for it. */
  async unlockMeetings(): Promise<void> {
    if (native) return call("unlockMeetings");
    return preview.meetings.unlockMeetings();
  },
  async lockMeetings(): Promise<void> {
    if (native) return call("lockMeetings");
    return preview.meetings.lockMeetings();
  },
  /** Opens a vault whose key is gone from the Keychain, with the 24 words of its recovery phrase. */
  async recoverMeetings(phrase: string): Promise<void> {
    if (native) return call("recoverMeetings", { phrase });
    return preview.meetings.recoverMeetings();
  },
  /** The meetings that the filter keeps, newest first, with the folders and the tags. A locked vault answers `meetingsLocked`. */
  async listMeetings(filter: MeetingFilter = {}): Promise<MeetingLibrary> {
    if (native) return call("listMeetings", { filter });
    return preview.meetings.listMeetings(filter);
  },
  async getMeeting(id: string): Promise<MeetingDocument> {
    if (native) return call("getMeeting", { id });
    return preview.meetings.getMeeting(id);
  },
  /** One search over words and meaning. An empty query finds nothing. */
  async searchMeetings(query: string, filter: MeetingFilter = {}): Promise<SearchAnswer> {
    if (native) return call("searchMeetings", { query, filter });
    return preview.meetings.searchMeetings(query, filter);
  },
  async updateMeeting(id: string, change: MeetingChange): Promise<void> {
    if (native) return call("updateMeeting", { id, change });
    return preview.meetings.updateMeeting(id, change);
  },
  async deleteMeeting(id: string): Promise<void> {
    if (native) return call("deleteMeeting", { id });
    return preview.meetings.deleteMeeting(id);
  },
  async keepOnlyMeetingSummary(id: string): Promise<void> {
    if (native) return call("keepOnlyMeetingSummary", { id });
    return preview.meetings.keepOnlyMeetingSummary(id);
  },
  /** Replaces the tree of folders. A meeting whose folder is gone goes back to Recientes. */
  async saveMeetingFolders(folders: MeetingFolder[]): Promise<void> {
    if (native) return call("saveMeetingFolders", { folders });
    return preview.meetings.saveMeetingFolders(folders);
  },
  /** Puts the summary of a meeting on the pasteboard as text that clipboard managers skip. The app builds the text. */
  async copyMeeting(id: string, language: Language): Promise<void> {
    if (native) return call("copyMeeting", { id, language });
    return preview.meetings.copyMeeting();
  },
  /** Asks where to save in the system's dialog, then writes the meeting there as Markdown. Answers whether a file was written. */
  async exportMeeting(id: string, language: Language): Promise<boolean> {
    if (native) return !!(await call("exportMeeting", { id, language }));
    return preview.meetings.exportMeeting();
  },
  async listMeetingVoices(): Promise<MeetingVoice[]> {
    if (native) return call("listMeetingVoices");
    return preview.meetings.listMeetingVoices();
  },
  /** Renames a known voice: later meetings call it by the new name. */
  async renameMeetingVoice(id: string, name: string): Promise<void> {
    if (native) return call("renameMeetingVoice", { id, name });
    return preview.meetings.renameMeetingVoice(id, name);
  },
  /** Forgets a known voice. The meetings that named it keep the name that the person gave. */
  async deleteMeetingVoice(id: string): Promise<void> {
    if (native) return call("deleteMeetingVoice", { id });
    return preview.meetings.deleteMeetingVoice(id);
  },
  /** Whether this device keeps the voice of the person ("Tu voz"). The voiceprint itself never reaches the page. */
  async getMyMeetingVoice(): Promise<boolean> {
    if (native) return !!(await call<{ enrolled: boolean }>("getMyMeetingVoice")).enrolled;
    return preview.meetings.getMyMeetingVoice();
  },
  /** The inputs that can record, listed without opening one: no audio is heard, and no microphone indicator lights. */
  async listMyMeetingVoiceInputs(): Promise<VoiceInput[]> {
    if (native) return call("listMyMeetingVoiceInputs");
    return preview.meetings.listMyMeetingVoiceInputs();
  },
  /**
   * Opens the microphone of the window on this input, or changes it, and listens for the words of the text in `language`
   * from the first sound. It stays open until `closeMyMeetingVoice`. The default is never assumed. Poll `watchMyMeetingVoice`.
   */
  async openMyMeetingVoice(device: string, language: "es" | "en"): Promise<void> {
    if (native) return call("openMyMeetingVoice", { device, language });
    return preview.meetings.openMyMeetingVoice(device, language);
  },
  /** Measures the reading: the window asks when it heard the end of the text, or the person does. */
  async finishMyMeetingVoice(): Promise<void> {
    if (native) return call("finishMyMeetingVoice");
    return preview.meetings.finishMyMeetingVoice();
  },
  /** Closes the microphone of the window. */
  async closeMyMeetingVoice(): Promise<void> {
    if (native) return call("closeMyMeetingVoice");
    return preview.meetings.closeMyMeetingVoice();
  },
  async watchMyMeetingVoice(): Promise<VoiceReading> {
    if (native) return call("watchMyMeetingVoice");
    return preview.meetings.watchMyMeetingVoice();
  },
  /** Starts the reading over: drops its audio and the words heard. The microphone stays open. */
  async cancelMyMeetingVoice(): Promise<void> {
    if (native) return call("cancelMyMeetingVoice");
    return preview.meetings.cancelMyMeetingVoice();
  },
  async deleteMyMeetingVoice(): Promise<void> {
    if (native) return call("deleteMyMeetingVoice");
    return preview.meetings.deleteMyMeetingVoice();
  },
  /** The words of the person's meetings, kept in the vault. */
  async getMeetingGlossary(): Promise<string[]> {
    if (native) return call("getMeetingGlossary");
    return preview.meetings.getMeetingGlossary();
  },
  /** Saves the list and answers it as the app keeps it (tidy, no repeats). */
  async saveMeetingGlossary(words: string[]): Promise<string[]> {
    if (native) return call("saveMeetingGlossary", { words });
    return preview.meetings.saveMeetingGlossary(words);
  },
  /** The person named a voice of a meeting: "Sí, es Laura" or a typed name. A name that another voice has makes the two one. */
  async nameMeetingSpeaker(meeting: string, voice: string, name: string): Promise<MeetingVoices> {
    if (native) return call("nameMeetingSpeaker", { meeting, voice, name });
    return preview.meetings.nameMeetingSpeaker(meeting, voice, name);
  },
  /** Corrects the speaker without treating the person's own voice as a saved name. */
  async assignMeetingSpeaker(meeting: string, voice: string, target: MeetingSpeakerTarget): Promise<MeetingVoices> {
    if (native) return call("assignMeetingSpeaker", { meeting, voice, target });
    return preview.meetings.assignMeetingSpeaker(meeting, voice, target);
  },
  /** "No": the name that the meeting window showed is not proposed again for this voice. */
  async rejectMeetingName(meeting: string, voice: string): Promise<MeetingVoices> {
    if (native) return call("rejectMeetingName", { meeting, voice });
    return preview.meetings.rejectMeetingName(meeting, voice);
  },
  /** Where a picture of a shared screen loads from: the scheme of the app, which reads it from the vault and keeps no copy. */
  meetingPictureUrl(meeting: string, picture: number): string {
    return native ? `meeting-picture://localhost/${meeting}/${picture}` : previewPicture(picture);
  },
  async saveProxyApps(apps: ProxyApp[]): Promise<void> {
    if (native) return call("saveProxyApps", { apps });
    return preview.ai.saveProxyApps(apps);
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
      { pid: 410, name: "Finder" },
      { pid: 625, name: "Safari" },
      { pid: 867, name: "Terminal" },
    ];
  },
  async getStatuses(): Promise<Statuses> {
    if (native) return call("getStatuses");
    return preview.awake.getStatuses();
  },
  async getProxyNetwork(): Promise<ProxyNetwork> {
    if (native) return call("getProxyNetwork");
    return preview.ai.getProxyNetwork();
  },
  async getProxyPeers(): Promise<ProxyPeer[]> {
    if (native) return call("getProxyPeers");
    return preview.ai.getProxyPeers();
  },
  async getProxyLog(): Promise<ProxyLogEntry[]> {
    if (native) return call("getProxyLog");
    return preview.ai.getProxyLog();
  },
  async getDevices(): Promise<DevicesOverview> {
    return native ? call("getDevices") : preview.devices.getDevices();
  },
  /** Sets the level of a device that controls this one, and whether it may open the screen. Only the person here sets them. */
  async setPeerPermissions(id: string, permissions: PairingPermissions): Promise<void> {
    if (native) return call("setPeerPermissions", { id, ...permissions });
    return preview.devices.setPeerPermissions(id, permissions);
  },

  /**
   * Allows a full shell for a device that controls this one: `minutes` from 1 to 1440, or `null` until the person turns it off.
   * Only the person at this device can do it, and only here, never from a window that controls it.
   */
  async grantShell(id: string, minutes: number | null): Promise<ShellState> {
    if (native) return call("grantShell", { id, minutes });
    return preview.devices.grantShell(id, minutes);
  },
  /** Ends the shell of a device now. */
  async revokeShell(id: string): Promise<void> {
    if (native) return call("revokeShell", { id });
    return preview.devices.revokeShell(id);
  },
  /**
   * Lets a device that controls this one reach files here: the `folders` that the person chose (or the whole disk), read only or
   * with writing, for `minutes` from 1 to 1440 or until the person turns it off. A leading `~/` is the home folder.
   * Only the person at this device can do it, and only here.
   */
  async grantFiles(id: string, scope: FilesScope, folders: string[], mode: FilesMode, minutes: number | null): Promise<FilesGranted> {
    if (native) return call("grantFiles", { id, scope, folders, mode, minutes });
    return preview.files.grantFiles(id, scope, folders, mode, minutes);
  },
  /** Opens Privacy & Security at Full Disk Access. It changes nothing: the person turns the switch there. */
  async openFullDiskAccess(): Promise<void> {
    if (native) return call("openFullDiskAccess");
  },
  /** Ends the files that a device may reach, and the uploads it has in progress, now. */
  async revokeFiles(id: string): Promise<void> {
    if (native) return call("revokeFiles", { id });
    return preview.files.revokeFiles(id);
  },
  /** Opens the folder picker of this device and answers the path, or `null` when the person closed it. */
  async pickFolder(): Promise<string | null> {
    if (native) return call("pickFolder");
    return preview.files.pickFolder();
  },
  /** Opens the file picker of this device and answers the paths, or none when the person closed it. */
  async pickFiles(): Promise<string[]> {
    if (native) return call("pickFiles");
    return preview.files.pickFiles();
  },
  /** Opens the save window of this device, in Downloads, and answers the path, or `null` when the person closed it. */
  async pickSaveFile(name: string): Promise<string | null> {
    if (native) return call("pickSaveFile", { name });
    return preview.files.pickSaveFile(name);
  },
  /** What a device that this one controls shares with it. The device decides who may ask. */
  async remoteFileShare(id: string): Promise<FileShare> {
    if (native) return call("remoteCall", { id, request: { command: "getFileShare" } });
    return preview.files.remoteFileShare(id);
  },
  async remoteListFiles(id: string, root: string, path: string): Promise<FileListing> {
    if (native) return call("remoteCall", { id, request: { command: "listFiles", args: { root, path } } });
    return preview.files.remoteListFiles(id, root, path);
  },
  async remoteMakeFolder(id: string, root: string, path: string, name: string): Promise<void> {
    if (native) return call("remoteCall", { id, request: { command: "makeFolder", args: { root, path, name } } });
    return preview.files.remoteMakeFolder(id, root, path, name);
  },
  async remoteDeleteEntry(id: string, root: string, path: string, recursive: boolean): Promise<void> {
    if (native) return call("remoteCall", { id, request: { command: "deleteEntry", args: { root, path, recursive } } });
    return preview.files.remoteDeleteEntry(id, root, path, recursive);
  },
  /** Gives an entry of a shared folder a new name in its folder. It never replaces an entry. */
  async remoteRenameEntry(id: string, root: string, path: string, name: string): Promise<void> {
    if (native) return call("remoteCall", { id, request: { command: "renameEntry", args: { root, path, name } } });
    return preview.files.remoteRenameEntry(id, root, path, name);
  },
  /** Saves a file of a shared folder in a private folder of this app and opens it with its default application. */
  async openRemoteFile(id: string, root: string, path: string): Promise<void> {
    if (native) return call("openRemoteFile", { id, root, path });
    return preview.files.openRemoteFile(id, root, path);
  },
  /** Queues files of this device to send into a folder of a shared folder of another device. */
  async queueUpload(id: string, root: string, path: string, files: string[]): Promise<void> {
    if (native) return call("queueUpload", { id, root, path, files });
    return preview.files.queueUpload(id, root, path, files);
  },
  /** Queues files of a shared folder to save here: one path to the file `destination`, several into the folder `destination`. */
  async queueDownload(id: string, root: string, paths: string[], destination: string): Promise<void> {
    if (native) return call("queueDownload", { id, root, paths, destination });
    return preview.files.queueDownload(id, root, paths);
  },
  async getTransfers(): Promise<Transfer[]> {
    if (native) return call("getTransfers");
    return preview.files.getTransfers();
  },
  async stopTransfer(id: number): Promise<void> {
    if (native) return call("stopTransfer", { id });
    return preview.files.stopTransfer(id);
  },
  async clearTransfers(): Promise<void> {
    if (native) return call("clearTransfers");
    return preview.files.clearTransfers();
  },
  /**
   * Calls `listener` when files are dragged over this window (`over`), leave it, or drop on it (`paths`). A preview has no
   * Finder, so it listens for a `lw-preview-drop` event on the window instead.
   */
  async onFileDrag(listener: (event: { kind: "over" } | { kind: "leave" } | { kind: "drop"; paths: string[] }) => void): Promise<void> {
    if (!native) {
      window.addEventListener("lw-preview-drop", event => listener({ kind: "drop", paths: (event as CustomEvent<string[]>).detail }));
      window.addEventListener("lw-preview-over", () => listener({ kind: "over" }));
      window.addEventListener("lw-preview-leave", () => listener({ kind: "leave" }));
      return;
    }
    await listen("tauri://drag-enter", () => listener({ kind: "over" }));
    await listen("tauri://drag-leave", () => listener({ kind: "leave" }));
    await listen<{ paths: string[] }>("tauri://drag-drop", event => listener({ kind: "drop", paths: event.payload.paths }));
  },
  /** Hides a note that the keys file changed during a shell. */
  async dismissKeysWarning(id: number): Promise<void> {
    if (native) return call("dismissKeysWarning", { id });
    return preview.devices.dismissKeysWarning(id);
  },
  /** Opens a shell on a device that this one controls, in Terminal. The device decides whether it is on. */
  async openShell(id: string): Promise<void> {
    if (native) return call("openShell", { id });
    return preview.devices.openShell(id);
  },
  /** Copies the single-line ssh command that opens the shell of a device. It holds paths and options only. */
  async copyShellCommand(id: string): Promise<void> {
    if (native) return call("shellCommand", { id, copy: true });
    return preview.devices.copyShellCommand(id);
  },
  /** The devices on this network that announce an SSH server, other than this one. */
  async discoverDevices(): Promise<DiscoveredDevice[]> {
    if (native) return call("discoverDevices");
    return preview.devices.discoverDevices();
  },
  /** Runs the text of an action form in Terminal, the way an action runs, before it is saved. Only this device does it. */
  async testActionCommand(command: string): Promise<void> {
    if (native) return call("testActionCommand", { command });
    return preview.actions.testActionCommand(command);
  },
  /** Copies the line that runs the text of an action form in any terminal. Rust writes it, so the quoting is tested once. */
  async copyActionCommandLine(command: string): Promise<void> {
    if (native) return call("actionCommandLine", { command, copy: true });
    return preview.actions.copyActionCommandLine(command);
  },
  /**
   * Calls `place` with where macOS drew the window buttons of this window, in points from its top left: when the page
   * says it is ready, and again when a resize, a zoom, or leaving full screen moves them. The browser preview has none,
   * so the title bar keeps its fallbacks there.
   */
  async onWindowButtons(place: (buttons: { center: number; end: number }) => void): Promise<void> {
    if (macApp) await listen<{ center: number; end: number }>("window-buttons", event => place(event.payload));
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
  /**
   * Whether the network of the controlled device `id` inspects encrypted traffic: a TLS handshake through its Pass-through,
   * checked against the trust store of this Mac. Kept for the session; `again` runs it anew. A preview: `studio` is
   * verified, and `?inspected` makes its network sign with an authority of its own.
   */
  async checkPassThrough(id: string, again: boolean): Promise<PassThroughCheck> {
    if (native) return call("checkPassThrough", { device: id, again });
    return preview.ai.checkPassThrough(id);
  },
  /**
   * Saves what this Mac keeps back from the controlled device `id`. It shares the rest of what is on. Keeping
   * something back ends its connections at once.
   */
  async setHubShare(id: string, share: HubShare): Promise<void> {
    if (native) return call("setHubShare", { id, share });
    return preview.ai.setHubShare(id, share);
  },
  /**
   * What the hubs that control this Mac share with it. A preview: with `?hub-samples` the first controller shares its
   * Pass-through and two provider servers, and `?hub-off` turns its Pass-through off there.
   */
  async getHubShares(): Promise<HubShareList[]> {
    if (native) return call("getHubShares");
    return preview.ai.getHubShares();
  },
  /** The TLS check of the Pass-through that a hub shares with this Mac. The answer has the shape of `checkPassThrough`. */
  async checkHubPassThrough(hub: string, again: boolean): Promise<PassThroughCheck> {
    if (native) return call("checkHubPassThrough", { hub, again });
    return preview.ai.checkHubPassThrough(hub);
  },
  /** Checks now whether a device that this one controls answers and lets this Mac in. */
  async checkDevice(id: string): Promise<boolean> {
    if (native) return call("checkDevice", { id });
    return preview.devices.checkDevice(id);
  },
  /** Opens a window of ten minutes and returns the code to show. The permissions are those this device grants. */
  async openPairing(permissions: PairingPermissions): Promise<OpenedPairing> {
    if (native) return call("openPairing", { ...permissions });
    return preview.devices.openPairing();
  },
  /** Changes what the device that pairs next may do, while the pairing window stays open. */
  async setPairingPermissions(permissions: PairingPermissions): Promise<void> {
    if (native) return call("setPairingPermissions", { ...permissions });
  },
  async closePairing(): Promise<void> {
    if (native) return call("closePairing");
    return preview.devices.closePairing();
  },
  /** Pairs with the device at the address, using the code it shows. It can take up to a minute. */
  async pairDevice(user: string, host: string, port: number | null, code: string): Promise<RemoteDevice> {
    if (native) return call("pairDevice", { user, host, port, code });
    return preview.devices.pairDevice(user, host, port, code);
  },
  /** `removeOnDevice` is true: this device cannot take its own key out of the other one. */
  async forgetDevice(id: string): Promise<{ removeOnDevice: boolean; pending: boolean }> {
    if (native) return call("forgetDevice", { id });
    return preview.devices.forgetDevice(id);
  },
  /** Brings back a device forgotten while it was out of reach. */
  async undoForgetDevice(id: string): Promise<void> {
    if (native) return call("undoForgetDevice", { id });
    return preview.devices.undoForgetDevice(id);
  },
  /** Stops asking a device forgotten out of reach to take this Mac's key out. */
  async dropForgetDevice(id: string): Promise<void> {
    if (native) return call("dropForgetDevice", { id });
    return preview.devices.dropForgetDevice(id);
  },
  async removePeer(id: string): Promise<void> {
    if (native) return call("removePeer", { id });
    return preview.devices.removePeer(id);
  },
  /** One administrator prompt turns on Remote Login, allows this user, and lets only keys in. */
  async enableRemoteAccess(): Promise<RemoteAccess> {
    if (native) return call("enableRemoteAccess");
    return preview.devices.enableRemoteAccess();
  },
  /** Turns Remote Login off. The protection file stays for the next time it is on. */
  async disableRemoteAccess(): Promise<RemoteAccess> {
    if (native) return call("disableRemoteAccess");
    return preview.devices.disableRemoteAccess();
  },
  async openSharingSettings(): Promise<void> {
    if (native) return call("openSharingSettings");
    return preview.devices.openSharingSettings();
  },
  /** Whether Screen Sharing is on at this device. */
  async getScreenSharing(): Promise<ScreenSharing> {
    if (native) return call("getScreenSharing");
    return preview.devices.getScreenSharing();
  },
  /** Whether Screen Sharing is on at another device. The device decides who may read it. */
  async remoteScreenSharing(id: string): Promise<ScreenSharing> {
    if (native) return call("remoteCall", { id, request: { command: "getScreenSharing" } });
    return preview.devices.remoteScreenSharing(id);
  },
  /** One administrator prompt turns on Screen Sharing. Only the person at this device does it. */
  async enableScreenSharing(): Promise<ScreenSharing> {
    if (native) return call("enableScreenSharing");
    return preview.devices.enableScreenSharing();
  },
  async openScreenSharingSettings(): Promise<void> {
    if (native) return call("openScreenSharingSettings");
    return preview.devices.openScreenSharingSettings();
  },
  /** Opens the screen of a device that this one controls, in Screen Sharing. macOS asks for the password of the account. */
  async openScreen(id: string): Promise<void> {
    if (native) return call("openScreen", { id });
    return preview.devices.openScreen();
  },
  async cutAllAccess(): Promise<void> {
    if (native) return call("cutAllAccess");
    return preview.devices.cutAllAccess();
  },
  /** The entries of the log, newest first. */
  async getRemoteLog(): Promise<RemoteLogEntry[]> {
    return native ? call("getRemoteLog") : preview.devices.getRemoteLog();
  },
  async detectProxyApps(): Promise<ProxyInstalls> {
    // A preview shows a running Claude App with `?app-running`, and Codex Code installed with `?codex-code`.
    return native ? call("detectProxyApps") : {
      claudeCode: true, claudeApp: true, codexCode: previewQuery.has("codex-code"), codexApp: true,
      claudeAppRunning: previewQuery.has("app-running"), codexAppRunning: false,
    };
  },
  /** Opens a proxy client. One that leaves through the Pass-through of a device needs Control there and that Pass-through on. */
  async launchProxyApp(id: string): Promise<void> {
    if (native) return call("launchProxyApp", { id });
    return preview.ai.launchProxyApp(id);
  },
  async getProviderTemplates(): Promise<ProviderTemplate[]> {
    return native ? call("getProviderTemplates") : preview.ai.previewTemplates;
  },
  /** On another device, the answer has the public fields only. */
  async getProviderServers(): Promise<ProviderServerState[]> {
    if (native) return call("getProviderServers");
    return preview.ai.getProviderServers();
  },
  async suggestProviderPort(): Promise<number | null> {
    if (native) return call("suggestProviderPort");
    return preview.ai.suggestProviderPort();
  },
  /** Answers the server as saved, with its id. It never carries a key. */
  async saveProviderServer(server: ProviderServer): Promise<ProviderServer> {
    if (native) return call("saveProviderServer", { server });
    return preview.ai.saveProviderServer(server);
  },
  /** Deletes the server with its key. */
  async deleteProviderServer(id: string): Promise<void> {
    if (native) return call("deleteProviderServer", { id });
    return preview.ai.deleteProviderServer(id);
  },
  /** Stores the key in the Keychain. No call ever answers a key. */
  async setProviderKey(id: string, key: string): Promise<void> {
    if (native) return call("setProviderKey", { id, key });
    return preview.ai.setProviderKey(id, key);
  },
  async hasProviderKey(id: string): Promise<boolean> {
    if (native) return call("hasProviderKey", { id });
    return preview.ai.hasProviderKey(id);
  },
  async deleteProviderKey(id: string): Promise<void> {
    if (native) return call("deleteProviderKey", { id });
    return preview.ai.deleteProviderKey(id);
  },
  /** With `key` when the user just typed one, else with the saved key. A preview fails with `?provider-test=<error>`. */
  async testProvider(server: ProviderServer, key: string | null): Promise<ProviderTest> {
    if (native) return call("testProvider", { server, key });
    return preview.ai.testProvider(server);
  },
  async setProviderActive(id: string, active: boolean): Promise<ProviderStatus[]> {
    if (native) return call("setProviderActive", { id, active });
    return preview.ai.setProviderActive(id, active);
  },
  async getProviderLog(): Promise<ProviderLogEntry[]> {
    if (native) return call("getProviderLog");
    return preview.ai.getProviderLog();
  },
  /**
   * Every provider server of the controlled device `id`, whether its Pass-through runs, and whether this Mac has Control there.
   * A preview: `studio` gave Control and has a Kimi server for both clients and a DeepSeek server for Claude Code only, and
   * `?providers-off` gives it none. Its Pass-through runs while its proxy tool runs. With `?route-samples`, `lab` has an
   * OpenRouter server and gave no Control, and `old` has a Kimi server.
   */
  async remoteSharedProviders(id: string): Promise<SharedProviders> {
    if (native) return call("remoteCall", { id, request: { command: "getSharedProviders" } });
    return preview.ai.remoteSharedProviders(id);
  },
  /**
   * Turns the gateway of a provider server of the controlled device `id` on or off. It needs Control there, and it may
   * wait for the person there, whose Keychain may ask first. A preview waits 5 s with `?remote-wait` and fails with
   * `?remote-power=<error>`.
   */
  async remoteSetProviderActive(id: string, server: string, active: boolean): Promise<void> {
    if (native) {
      await call("remoteCall", { id, request: { command: "setProviderActive", args: { id: server, active } } });
      return;
    }
    return preview.ai.remoteSetProviderActive(id, server, active);
  },
  /**
   * The full model list of a provider server of the controlled device `id`, as it lists them with its own key there. It
   * needs Control there and a server that is on. A preview fails with `?remote-models=<error>`.
   */
  async remoteListProviderModels(id: string, server: string): Promise<ProviderModelList> {
    if (native) return call("remoteCall", { id, request: { command: "listProviderModels", args: { id: server } } });
    return preview.ai.remoteListProviderModels(id, server);
  },
  /** The line that the route of a proxy client runs, with `•••` for a key and `<port>` for a port of each launch. */
  async previewProxyCommand(id: string): Promise<CommandLine> {
    if (native) return call("previewProxyCommand", { id });
    return preview.ai.previewProxyCommand(id);
  },
  /** Copies that line. The app writes the pasteboard itself: a line with a key goes there whole, marked concealed, and comes back masked. */
  async copyProxyCommand(id: string): Promise<CopiedLine> {
    if (native) return call("copyProxyCommand", { id });
    return preview.ai.copyProxyCommand(id);
  },
  /** A preview shows a desktop app whose port was taken with `?lost=port`, and a lost Terminal session with `?lost=key`. */
  async getLostLaunches(): Promise<LostLaunch[]> {
    if (native) return call("getLostLaunches");
    return preview.ai.getLostLaunches();
  },
  /** Quits a desktop app whose port was taken after a restart, and opens it again on a new one. */
  async reopenProxyApp(id: string): Promise<void> {
    if (native) return call("reopenProxyApp", { id });
    return preview.ai.reopenProxyApp(id);
  },
  /** A preview fills a link to near its limit with `?streams=near`, to its limit with `?streams=full`, and lists five devices with `?streams=many`. */
  async getLinkStreams(): Promise<LinkStreams> {
    if (native) return call("getLinkStreams");
    return preview.ai.getLinkStreams();
  },
  async getProxyCopies(): Promise<ProxyCopy[]> {
    if (native) return call("getProxyCopies");
    return preview.ai.getProxyCopies();
  },
  async revokeProxyCopy(id: string): Promise<void> {
    if (native) return call("revokeProxyCopy", { id });
    return preview.ai.revokeProxyCopy(id);
  },
  /** Opens a proxy client's Code form, or a command of the user's own, with the provider server of its route. */
  async launchWithProvider(id: string, model: string | null): Promise<void> {
    if (native) return call("launchWithProvider", { id, model });
    return preview.ai.launchWithProvider(id);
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
    return macApp ? call("getUpdateStatus") : preview.system.getUpdateStatus();
  },
  async checkForUpdate(): Promise<UpdateStatus> {
    if (macApp) return call("checkForUpdate");
    return preview.system.checkForUpdate();
  },
  async onAvailableUpdate(refresh: () => void): Promise<void> {
    if (macApp) await listen("available-update-changed", refresh);
  },
  /** Installs the latest release, which can be newer than the one the notice named, and restarts. A preview plays a
   *  download that never ends in a restart, so the notice can be seen as it goes. */
  async restartToUpdate(): Promise<void> {
    if (macApp) return call("restartToUpdate");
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
    if (macApp) await listen<UpdateProgress>("update-progress", event => listener(event.payload));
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
  setTheme(theme: Theme): void {
    if (native) void getCurrentWindow().setTheme(theme === "system" ? null : theme).catch(() => {});
  },
};
