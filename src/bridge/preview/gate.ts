// The window of a preview that controls a sample device: its id, its link, its permissions, and the checks a request makes.
import { getCurrentWindow } from "@tauri-apps/api/window";
import { type CapabilityId, type RemoteAccess } from "../desktop-types";
import { type Session, refusal } from "../remote";
import { type SystemFacts, system } from "../system";
import { native, previewQuery } from "./base";
import { previewSystem } from "./facts";

/** A preview shows the remote access state with `?remote=off|password|keys|outdated|nouser`. The actions change it until the page reloads. */
export const previewStates: Record<string, RemoteAccess> = {
  off: { remoteLogin: "off", passwordLogin: "unknown", userAllowed: null, managedFile: false, managedCurrent: false, sshProtected: false, macosMajor: 26 },
  password: { remoteLogin: "on", passwordLogin: "allowed", userAllowed: true, managedFile: false, managedCurrent: false, sshProtected: false, macosMajor: 26 },
  keys: { remoteLogin: "on", passwordLogin: "blocked", userAllowed: true, managedFile: true, managedCurrent: true, sshProtected: true, macosMajor: 26 },
  outdated: { remoteLogin: "on", passwordLogin: "blocked", userAllowed: true, managedFile: true, managedCurrent: false, sshProtected: false, macosMajor: 26 },
  nouser: { remoteLogin: "on", passwordLogin: "blocked", userAllowed: false, managedFile: true, managedCurrent: true, sshProtected: false, macosMajor: 26 },
};
/**
 * The device this window controls, or `null` in the panel. A native window must be `remote-<id>` for the id in its address,
 * so a page of the panel cannot pose as one. A preview takes any name that is not an access state: `?remote=studio`.
 * `?lost` drops the link after a moment, `?mismatch` gives the device another version, and `?perm=none|control` limits it.
 */
const remoteParam = previewQuery.get("remote");
export const remoteId: string | null = (() => {
  if (!remoteParam || remoteParam in previewStates) return null;
  if (!native) return remoteParam;
  return getCurrentWindow().label === `remote-${remoteParam}` && /^[0-9a-f]{32}$/.test(remoteParam) ? remoteParam : null;
})();
/** The sample device that keeps its link here (`?held`), and its system. */
export const previewHeldId = "49b9f296c6d928710199384adf48beaf";
export const previewHeldFacts = previewSystem("windows");
/** The system that the page is about: the one of the device, in a window that controls it. */
export const previewedSystem = (): SystemFacts => remoteId === previewHeldId ? previewHeldFacts : system;
export const linkListeners = new Set<(error: string | undefined) => void>();
let linkState: string | undefined;
export function reportLink(error: string | undefined): void {
  if (error === linkState) return;
  linkState = error;
  linkListeners.forEach(listener => listener(error));
}
/** A preview link drops two and a half seconds after the window opens when the address has `?lost`. */
function previewLinkDown(): boolean {
  return previewQuery.has("lost") && performance.now() > 2500;
}
export function previewPermissions(): Session["permissions"] {
  const level = previewQuery.get("perm");
  // `?no-apps` shows a device that has not allowed applications, and `?no-actions` one that has not allowed actions.
  const control = level !== "none";
  const applications = !previewQuery.has("no-apps");
  const actions = level !== "none" && level !== "control" && !previewQuery.has("no-actions");
  // `?no-use-apps` shows a device that did not allow using its applications in a window here.
  const useApplications = level !== "none" && !previewQuery.has("no-use-apps");
  const capabilities: CapabilityId[] = [
    ...(control ? ["tools", "awake", "passThrough", "providers", "hub"] as const : []),
    ...(applications ? ["applications"] as const : []), ...(actions ? ["actions"] as const : []), ...(useApplications ? ["useApplications"] as const : []), "mailbox",
  ];
  // `?no-screen` shows a device that has not allowed its screen.
  return { control, applications, actions, screen: level !== "none" && !previewQuery.has("no-screen"), capabilities };
}
/** What a window that controls a device finds out before a call, as the device would answer it. */
export function previewGate(command: string, args?: { tool?: string; active?: boolean; enabled?: boolean; include?: boolean }): void {
  if (remoteId === null) return;
  if (previewLinkDown()) {
    reportLink("sshUnreachable");
    throw "sshUnreachable";
  }
  reportLink(undefined);
  const reason = refusal(command, args, previewPermissions());
  if (reason) throw reason;
}
