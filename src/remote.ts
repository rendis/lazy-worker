// What a window that controls another device needs to know without asking it.
// The device decides every request itself. These rules only let the interface say why a control is off.

import type { DeviceKind, ShellState } from "./desktop";

/** The version of the request set that two devices speak. It must equal `PROTOCOL` in `dispatch.rs`. */
export const PROTOCOL = 1;

export type Session = {
  device: { id: string; name: string; kind: DeviceKind };
  /** What this device may do on the other one. */
  permissions: { control: boolean; applications: boolean; actions: boolean; screen: boolean };
  /** The full shell that the device granted this one, or `null` while it is off. Only that device can turn it on. */
  shell: ShellState;
  version: string;
  protocol: number;
};
/** The language and theme of the person at this window. They never come from the controlled device. */
export type Viewer = { language: "en" | "es" | "system"; theme: "system" | "light" | "dark" };
/** `localOnly` means only the person at that device may do it. `notPermitted` means it did not allow this device. */
export type Reason = "localOnly" | "notPermitted";

/** The errors that say the link to the device, not the request, failed. The window shows them as one banner. */
const linkErrors = new Set([
  "sshUnreachable", "sshDenied", "sshTimeout", "sshFailed", "sshHostKeyChanged", "sshHostKeyUnknown",
  "sshOutputTooLarge", "sshInputTooLarge", "appNotRunning", "remoteUnavailable", "notPaired", "busy",
  "responseTooLong", "remoteFailed", "lineTooLong", "sshAlgorithmsUnsupported",
]);
/** The link errors that do not end by themselves: the user must act on one of the devices. */
const refusedErrors = new Set(["sshDenied", "sshHostKeyChanged", "sshHostKeyUnknown", "notPaired", "sshAlgorithmsUnsupported"]);

export function isLinkError(error: unknown): error is string {
  return typeof error === "string" && linkErrors.has(error);
}

export function isRefusedLink(error: unknown): boolean {
  return typeof error === "string" && refusedErrors.has(error);
}

/** The requests that only the person at the device may send. Keep it equal to `Access::LocalOnly` in `dispatch.rs`. */
const localOnly = new Set([
  "setProxyRole", "setProxyPort", "setProxyServer", "saveProxyApps", "saveProxyAllowed", "getProxyPeers", "getProxyLog",
  "requestActivityAccessibility", "createAction", "updateAction", "deleteAction",
  "grantShell", "revokeShell", "dismissKeysWarning", "openShell", "shellCommand",
  "enableScreenSharing", "openScreenSharingSettings", "openFullDiskAccess", "openScreen",
  "grantFiles", "revokeFiles", "pickFiles", "pickFolder", "pickSaveFile", "queueUpload", "queueDownload", "openRemoteFile",
  "getTransfers", "stopTransfer", "clearTransfers", "listCaffeinateProcesses",
  "suggestProviderPort", "saveProviderServer", "deleteProviderServer", "setProviderKey", "hasProviderKey",
  "deleteProviderKey", "testProvider", "getProviderLog", "launchWithProvider",
]);
/** The requests that need the Control permission. Only the ones that a control of this window sends. */
const needsControl = new Set([
  "setToolActive", "setQuickStart", "setDuration", "setSchedule", "saveCaffeinateSettings", "setLidMode",
  "setStartToolsOnLaunch", "setHideWhileSharing", "setLoginLaunch", "setPinnedTools", "setProviderActive",
]);

/** The requests that need the Screen permission. Keep it equal to `Access::Screen` in `dispatch.rs`. */
const needsScreen = new Set(["getScreenSharing"]);

/** The requests that need the Applications permission. Keep it equal to `Access::Applications` in `dispatch.rs`. */
const needsApplications = new Set(["listApplications", "getAppIcon", "openApplication"]);

/** The requests that need the Actions permission. Keep it equal to `Access::Actions` in `dispatch.rs`. */
const needsActions = new Set(["listActions", "runAction", "getActionRun", "stopActionRun", "scheduleAction", "clearSchedule"]);

/** Why the device will refuse a request, when the window can know it before it asks. */
export function refusal(
  command: string, args: { tool?: string; active?: boolean; enabled?: boolean; mode?: string } | undefined, permissions: Session["permissions"] | undefined,
): Reason | undefined {
  if (localOnly.has(command)) return "localOnly";
  // Keeping the Mac awake with the lid closed, and opening the app at login, only the person there turns on.
  if (command === "setLoginLaunch" && args?.enabled) return "localOnly";
  if (command === "setLidMode" && args?.mode !== undefined && args.mode !== "sleep") return "localOnly";
  // Starting the proxy server opens a port on the device. Stopping it does not.
  if (command === "setToolActive" && args?.tool === "proxy" && args.active) return "localOnly";
  // Turning on the start at launch arms the next launch to open the proxy clients, which run commands.
  if (command === "setStartToolsOnLaunch" && args?.enabled) return "localOnly";
  if (permissions && !permissions.control && needsControl.has(command)) return "notPermitted";
  if (permissions && !permissions.applications && needsApplications.has(command)) return "notPermitted";
  if (permissions && !permissions.actions && needsActions.has(command)) return "notPermitted";
  if (permissions && !permissions.screen && needsScreen.has(command)) return "notPermitted";
}

/** The refusals that the interface shows as a calm note instead of a failure. */
export function isRefusal(error: unknown): error is Reason {
  return error === "localOnly" || error === "notPermitted";
}
