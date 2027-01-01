// What a window that controls another device needs to know without asking it.
// The device decides every request itself. These rules only let the interface say why a control is off.

import type { CapabilityId, DeviceKind, ShellState } from "./desktop";
import type { SystemFacts } from "./system";

/** The version of the request set that two devices speak. It must equal `PROTOCOL` in `dispatch.rs`. */
export const PROTOCOL = 1;

export type Session = {
  device: { id: string; name: string; kind: DeviceKind };
  /**
   * What this device may do on the other one. `capabilities` names what its level grants there. An older device answers
   * only the switches, where `control` covers what Tools, Awake, Pass-through, Providers, and Hub cover now.
   */
  permissions: { control: boolean; applications: boolean; actions: boolean; screen: boolean; capabilities?: CapabilityId[] };
  /**
   * What the system of that device can offer at all, whatever its person allows. An older device does not send it, and
   * offers everything.
   */
  offers?: { capabilities: CapabilityId[]; files: boolean };
  /** The system of that device, for the window that controls it. An older device does not send it, and runs macOS. */
  system?: SystemFacts;
  /** The full shell that the device granted this one, or `null` while it is off. Only that device can turn it on. */
  shell: ShellState;
  version: string;
  /**
   * The update that waits at the device: its version, and the seconds until the device restarts by itself to install it
   * while that notice runs. An older device does not send it.
   */
  update?: { version: string | null; restartIn: number | null } | null;
  protocol: number;
};
/** The language and theme of the person at this window. They never come from the controlled device. */
export type Viewer = { language: "en" | "es" | "system"; theme: "system" | "light" | "dark" };
/** `localOnly` means only the person at that device may do it. `notPermitted` means it did not allow this device. */
export type Reason = "localOnly" | "notPermitted";

/** The errors that say the link to the device, not the request, failed. The window shows them as one banner. */
const linkErrors = new Set([
  "sshUnreachable", "sshRefused", "sshDenied", "sshTimeout", "sshFailed", "sshHostKeyChanged", "sshHostKeyUnknown",
  "sshOutputTooLarge", "sshInputTooLarge", "appNotRunning", "remoteUnavailable", "notPaired", "busy",
  "responseTooLong", "remoteFailed", "lineTooLong", "sshAlgorithmsUnsupported",
]);
export function isLinkError(error: unknown): error is string {
  return typeof error === "string" && linkErrors.has(error);
}

/** The requests that only the person at the device may send. Keep it equal to `Access::LocalOnly` in `dispatch.rs`. */
const localOnly = new Set([
  "setProxyRole", "setProxyPort", "setRemotePower", "saveProxyApps", "getProxyPeers", "getProxyLog",
  "requestActivityAccessibility", "createAction", "updateAction", "deleteAction",
  "grantShell", "revokeShell", "dismissKeysWarning", "openShell", "shellCommand",
  "enableScreenSharing", "disableScreenSharing", "openScreenSharingSettings", "openFullDiskAccess", "openLocalNetworkSettings", "openScreen",
  "grantFiles", "revokeFiles", "pickFiles", "pickFolder", "pickSaveFile", "queueUpload", "queueDownload", "openRemoteFile",
  "getTransfers", "stopTransfer", "clearTransfers", "listCaffeinateProcesses",
  "suggestProviderPort", "saveProviderServer", "deleteProviderServer", "setProviderKey", "hasProviderKey",
  "deleteProviderKey", "testProvider", "getProviderLog", "launchWithProvider", "setAutoUpdate",
  // Recording, the vault, the settings, and every change to a meeting belong to the person at the device.
  "getMeetingsState", "getMeetingSources", "createMeetingNotes", "retryMeetingTranscription", "startMeetingRecording", "stopMeetingRecording", "pauseMeetingRecording", "resumeMeetingRecording",
  "getMeetingLive", "setMeetingWindow", "showMeetingWindow", "hideMeetingWindow", "openMeetingInApp", "openMeetingAudioSettings",
  "answerMeetingPrompt", "saveMeetingsSettings", "setMeetingEngine", "setMeetingLiveFormat", "setMeetingAutoOrganize", "getMeetingOrganization", "organizeMeetings", "reorganizeMeetings", "testMeetingEngine", "startMeetingPlanSignIn", "cancelMeetingPlanSignIn", "pollMeetingPlanSignIn", "refreshMeetingPlanUsage", "connectMeetingClaude", "checkMeetingClaude", "signOutMeetingPlan", "updateMeetingSummary", "regenerateMeetingSummary", "tryMeetingSummary", "getMeetingTrial", "keepMeetingTrial", "dropMeetingTrial", "processMeetingAgain", "listMeetingModels", "getMeetingBalance", "downloadMeetingModel", "pauseMeetingModel", "cancelMeetingModel", "deleteMeetingModel",
  "unlockMeetings", "lockMeetings", "createMeetingRecoveryPhrase", "recoverMeetings", "updateMeeting", "deleteMeeting", "keepOnlyMeetingSummary", "splitMeeting", "joinMeetings", "saveMeetingFolders", "copyMeeting", "exportMeeting",
  "listMeetingVoices", "renameMeetingVoice", "deleteMeetingVoice", "nameMeetingSpeaker", "assignMeetingSpeaker", "rejectMeetingName",
  // Using an application of another device in a window here, and every choice about it, belong to the person at this device.
  "requestAppMirrorAccess", "getOldDisplays", "forgetOldDisplays", "useApplication", "getAppMirrors", "endAppMirror", "getAppMirrorQuickStart", "setAppMirrorQuickStart", "setSmoothMirror", "setMirrorAutoClose",
  "getMyMeetingVoice", "listMyMeetingVoiceInputs", "openMyMeetingVoice", "askMeetingMicrophone", "finishMyMeetingVoice", "closeMyMeetingVoice", "watchMyMeetingVoice", "cancelMyMeetingVoice", "deleteMyMeetingVoice", "getMeetingGlossary", "saveMeetingGlossary",
]);
/**
 * The capability that a request needs. Only the requests that a control of this window sends. Keep it equal to
 * `Access::Capability` in `dispatch.rs`. `setToolActive` depends on its tool, in `needed`.
 */
const needs: Record<string, CapabilityId> = {
  setQuickStart: "tools", setStartToolsOnLaunch: "tools", setHideWhileSharing: "tools", setSharingException: "tools", setLoginLaunch: "tools", setPinnedTools: "tools",
  setActivityRun: "awake", setActivityAwake: "awake", setSchedule: "awake", saveCaffeinateSettings: "awake", startCaffeinateFor: "awake", setLidMode: "awake",
  setProviderActive: "providers",
  listApplications: "applications", getAppIcon: "applications", openApplication: "applications",
  getAppMirrorStatus: "useApplications", getSmoothMirror: "useApplications",
  listMeetings: "meetings", getMeeting: "meetings", searchMeetings: "meetings",
  listActions: "actions", runAction: "actions", getActionRun: "actions", stopActionRun: "actions", scheduleAction: "actions", clearSchedule: "actions",
};

/** The requests that need the Screen permission. Keep it equal to `Access::Screen` in `dispatch.rs`. */
const needsScreen = new Set(["getScreenSharing"]);

function needed(command: string, args: { tool?: string } | undefined): CapabilityId | undefined {
  if (command === "setToolActive") return args?.tool === "proxy" ? "passThrough" : "awake";
  return needs[command];
}

/** Whether the device grants a capability, from its list, or from the switches of an older device. */
function grants(permissions: Session["permissions"], capability: CapabilityId): boolean {
  if (permissions.capabilities) return permissions.capabilities.includes(capability);
  if (capability === "applications") return permissions.applications;
  if (capability === "actions") return permissions.actions;
  return capability !== "mailbox" && permissions.control;
}

/** Why the device will refuse a request, when the window can know it before it asks. */
export function refusal(
  command: string, args: { tool?: string; active?: boolean; enabled?: boolean; mode?: string; include?: boolean } | undefined, permissions: Session["permissions"] | undefined,
): Reason | undefined {
  if (localOnly.has(command)) return "localOnly";
  // Detection can start a recording by itself, so only the person at the device turns it on or arms it for Quick start.
  if (args?.tool === "meetings" && (command === "setToolActive" || (command === "setQuickStart" && args.include))) return "localOnly";
  // Keeping the Mac awake with the lid closed, and opening the app at login, only the person there turns on.
  if (command === "setLoginLaunch" && args?.enabled) return "localOnly";
  if (command === "setLidMode" && args?.mode !== undefined && args.mode !== "sleep") return "localOnly";
  // Turning on the start at launch arms the next launch to open the proxy clients, which run commands.
  if (command === "setStartToolsOnLaunch" && args?.enabled) return "localOnly";
  const capability = needed(command, args);
  if (permissions && capability && !grants(permissions, capability)) return "notPermitted";
  if (permissions && !permissions.screen && needsScreen.has(command)) return "notPermitted";

}

/** The refusals that the interface shows as a calm note instead of a failure. */
export function isRefusal(error: unknown): error is Reason {
  return error === "localOnly" || error === "notPermitted";
}
