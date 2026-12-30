import { convertFileSrc } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AccessLevel, ActionDraft, ActionRun, ActionSchedule, AppMirror, AppMirrorPermission, AppMirrorStatus, DevicesOverview,
  DiscoveredDevice, OpenedPairing, PairingPermissions, RemoteAccess, RemoteApp, RemoteDevice, RemoteLogEntry,
  SavedAction, ScreenSharing, ShellState, SmoothMirror, Statuses, UpdateStatus,
} from "../desktop-types";
import * as preview from "../preview";
import { native, previewQuery } from "../preview/base";
import { linkListeners, remoteId } from "../preview/gate";
import type { Session } from "../remote";
import type { ToolId } from "../tools";
import { actionRequest, call } from "./call";

export const devicesBridge = {
  /** The device that this window controls, or `null` in the panel. */
  remote: remoteId === null ? null : { id: remoteId },
  /** Calls `listener` with an error code when the link to the controlled device fails, and with nothing when it works again. */
  onLink(listener: (error: string | undefined) => void): void {
    linkListeners.add(listener);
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
  /** Looks for an update at another device, as the banner of its window does. The device checks that this one has Tools. */
  async remoteCheckForUpdate(id: string): Promise<UpdateStatus> {
    if (native) return call("remoteCall", { id, request: { command: "checkForUpdate" } });
    return preview.devices.remoteCheckForUpdate(id);
  },
  /** Installs the update that another device found and restarts its app. The answer may never come: the app restarts. */
  async remoteRestartToUpdate(id: string): Promise<void> {
    if (native) return call("remoteCall", { id, request: { command: "restartToUpdate" } });
    return preview.devices.remoteRestartToUpdate(id);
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
  /** How many displays that earlier versions made for shared applications macOS still keeps. */
  async getOldDisplays(): Promise<number> {
    if (native) return call("getOldDisplays");
    return preview.devices.getOldDisplays();
  },
  /** Takes them out of macOS, which asks for an administrator password. It fails while macOS keeps one. */
  async forgetOldDisplays(): Promise<void> {
    if (native) return call("forgetOldDisplays");
    return preview.devices.forgetOldDisplays();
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
  /** Calls `changed` when another device ended its own access here, or let this one control it. */
  async onPeersChanged(changed: () => void): Promise<void> {
    if (native) await listen("peers-changed", () => changed());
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
  /** Checks now whether a device that this one controls answers and lets this Mac in. */
  async checkDevice(id: string): Promise<boolean> {
    if (native) return call("checkDevice", { id });
    return preview.devices.checkDevice(id);
  },
  /** Opens a window of ten minutes and returns the code to show. The permissions are those this device grants. */
  async openPairing(permissions: PairingPermissions): Promise<OpenedPairing> {
    if (native) return call("openPairing", { ...permissions });
    return preview.devices.openPairing(permissions);
  },
  /** Changes what the device that pairs next may do, while the pairing window stays open. */
  async setPairingPermissions(permissions: PairingPermissions): Promise<void> {
    if (native) return call("setPairingPermissions", { ...permissions });
    return preview.devices.setPairingPermissions(permissions);
  },
  async closePairing(): Promise<void> {
    if (native) return call("closePairing");
    return preview.devices.closePairing();
  },
  /**
   * Pairs with the device at the address, using the code it shows. It can take up to a minute. `dials` is the id of a
   * device that has no server: it opens the link to this one itself.
   */
  async pairDevice(user: string, host: string, port: number | null, code: string, dials?: string): Promise<RemoteDevice> {
    if (native) return call("pairDevice", { user, host, port, code, dials });
    return preview.devices.pairDevice(user, host, port, code, dials);
  },
  /**
   * Lets a device that this one just paired with control it too, with `level` and no second code. It waits until that
   * device connected here. It fails with `pairBackUnsupported` when that device has an older version, and with
   * `pairBackClosed` when the pairing is not recent.
   */
  async pairBack(id: string, level: AccessLevel): Promise<void> {
    if (native) return call("pairBack", { id, level });
    return preview.devices.pairBack(id, level);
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
  /** Adds the SSH client of Windows, for which Windows asks for an administrator. */
  async installSshClient(): Promise<void> {
    if (native) return call("installSshClient");
    return preview.devices.installSshClient();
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
  /** Opens System Settings at Local Network, where the person allows Lazy Worker to find their devices. */
  async openLocalNetworkSettings(): Promise<void> {
    if (native) return call("openLocalNetworkSettings");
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
  async disableScreenSharing(): Promise<ScreenSharing> {
    if (native) return call("disableScreenSharing");
    return preview.devices.disableScreenSharing();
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
};
