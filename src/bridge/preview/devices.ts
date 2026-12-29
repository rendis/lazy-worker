// The sample devices, the controllers, remote access, pairing, Screen Sharing, and the log of Devices.
import claudeIcon from "../../assets/apps/claude.svg";
import notesIcon from "../../assets/apps/notes.svg";
import safariIcon from "../../assets/apps/safari.svg";
import {
  type CapabilityId, everyProvider, lendsProvider, lendsProviders,
  type AccessLevel, type AppMirror, type AppMirrorPermission, type AppMirrorStatus, type SmoothMirror, type Controller, type DeclaredCapability, type DevicesOverview, type DiscoveredDevice, type HubShare, type KeysWarning,
  type OpenedPairing, type PairingPermissions, type PairingState, type RemoteAccess, type RemoteApp, type RemoteDevice,
  type RemoteLogEntry, type ScreenSharing, type ShellState, type Status, type Statuses, type UpdateStatus, levelAllows, offStatus,
} from "../desktop-types";
import { system } from "../system";
import { PROTOCOL, type Session, refusal } from "../remote";
import { type ToolId } from "../tools";
import { previewQuery, previewVersion } from "./base";
import { previewGate, previewGoneId, previewHeldFacts, previewHeldId, previewPermissions, previewStates, remoteId } from "./gate";
import { loadPreviewPreferences } from "./preferences";
import { previewSystem } from "./facts";
import { copyText } from "./system";

/** The controllers and the log of a preview. A change lasts until the page reloads. */
let previewControllers: Controller[] | undefined;
const previewPairing: PairingState = { open: false, expires: null, attemptsLeft: 0 };
/** The full shell that each controlled sample device granted this one. Only that device can turn it on, so a preview never changes it. */
function previewShellOf(id: string): ShellState {
  if (id !== "studio" || previewQuery.has("shell-off")) return null;
  const end = new Date();
  end.setHours(end.getHours() + 3, 0, 0, 0);
  return { until: previewQuery.has("shell-forever") ? "untilOff" : Math.floor(end.getTime() / 1000) };
}
/** The changes of the keys file that a preview shows with `?keys-warning`, until they are dismissed. */
let previewWarnings: KeysWarning[] | undefined;
function previewWarningList(): KeysWarning[] {
  previewWarnings ??= previewQuery.has("keys-warning")
    ? [{ id: 1, peer: "studio", name: "iMac del estudio", time: Math.floor(Date.now() / 1000) - 600 }] : [];
  return previewWarnings;
}
/** A preview shows a device pairing with this one with `?pair-in`, six seconds after the window opens. */
let previewPairingOpened = 0;
/** The window ends by itself, as on the device. */
function settlePreviewPairing(now: number): void {
  if (!previewPairing.open) return;
  if (previewQuery.has("pair-in") && now - previewPairingOpened >= 6) {
    const level = previewPairingChosen ?? previewPairingLevel();
    previewControllerList().push({
      id: "mini", name: "Mac mini de la sala", kind: "desktop", lastAccess: null, connected: false,
      permissions: { level, screen: levelAllows(level, "screen"), mailbox: levelAllows(level, "mailbox"), shell: false, files: false }, shell: null, files: null,
    });
    Object.assign(previewPairing, { open: false, expires: null, attemptsLeft: 0, paired: "mini" });
  } else if (previewPairing.expires !== null && previewPairing.expires <= now) {
    Object.assign(previewPairing, { open: false, expires: null, attemptsLeft: 0 });
  }
}
/** Devices that a preview paired with, so the list shows them. */
const previewDeviceAdditions: RemoteDevice[] = [];
let previewOldChecked = false;
/** What this Mac shares with each sample device as its hub, and when it was last changed. A change lasts until the page reloads. */
export const previewHubShares = new Map<string, HubShare>();
export const previewHubSharedAt = new Map<string, number>();
/** A device whose share is on shows its connections as ready some seconds after the change. */
const previewHubReadyAfter = 1500;
/** A device that also controls this one gets the internet and the providers as its level says, like `lent` in the app. */
function previewLent(id: string, share: HubShare): HubShare {
  const level = previewControllerList().find(item => item.id === id)?.permissions.level;
  if (!level) return share;
  const kept = (share.noProviders ?? []).filter(item => item !== everyProvider);
  return { ...share, noPassThrough: !levelAllows(level, "passThrough"), noProviders: levelAllows(level, "providers") ? kept : [...kept, everyProvider] };
}
/** Saves in the level of a device that also controls this one what its share says as a whole, like `set_hub_share`. */
export function previewFollowShare(id: string, share: HubShare): void {
  const controller = previewControllerList().find(item => item.id === id);
  if (!controller) return;
  const { level } = controller.permissions;
  const wanted: Partial<Record<CapabilityId, boolean>> = { passThrough: !share.noPassThrough, providers: lendsProviders(share) };
  const ids = previewCapabilities.map(({ id: capability }) => capability);
  if (ids.every(item => (wanted[item] ?? levelAllows(level, item)) === levelAllows(level, item))) return;
  const capabilities = ids.filter(item => wanted[item] ?? levelAllows(level, item));
  controller.permissions = { ...controller.permissions, level: { kind: "custom", capabilities } };
}
function previewHubShareOf(id: string, online: boolean | null): Pick<RemoteDevice, "share" | "shareChannels" | "shareServices"> {
  const share = previewLent(id, previewHubShares.get(id) ?? {});
  // The preview hub has its Pass-through on and its saved provider servers.
  const servers = loadPreviewPreferences().providers.filter(server => lendsProvider(share, server.id)).length;
  const services = (share.noPassThrough ? 0 : 1) + servers;
  const ready = services > 0 && online === true && Date.now() - (previewHubSharedAt.get(id) ?? 0) > previewHubReadyAfter;
  return { share: { ...share, noProviders: [...share.noProviders ?? []] }, shareChannels: ready ? 2 : 0, shareServices: services };
}
let previewLog: RemoteLogEntry[] | undefined;

/** What the previewed system has behind a capability, as `Capability::exists` answers it. */
function previewOffers(id: CapabilityId): boolean {
  const { can } = system;
  if (id === "applications") return can.applications;
  if (id === "useApplications") return can.deviceWindows;
  if (id === "meetings") return can.meetings;
  return id !== "screen" || can.screenSharing;
}

/** The registry of the browser preview, as `capabilities::registry` answers it. */
const previewCapabilities: DeclaredCapability[] = [
  { id: "tools", module: "tools" }, { id: "awake", module: "awake" }, { id: "passThrough", module: "ai" },
  { id: "providers", module: "ai" }, { id: "hub", module: "ai" }, { id: "applications", module: "applications" },
  { id: "actions", module: "actions" }, { id: "mailbox", module: "mailbox" }, { id: "meetings", module: "meetings" },
  { id: "screen", module: "screen" }, { id: "useApplications", module: "applications" },
];
/** What a pairing window offers first, as `Level::pairing_default`: the mailbox only. */
function previewPairingLevel(): AccessLevel {
  return { kind: "paired" };
}

/** What the shortcut for a device of the person gives, as `Level::recommended`. */
function previewRecommended(): AccessLevel {
  return { kind: "custom", capabilities: ["tools", "awake", "passThrough", "providers", "hub", "applications", "actions", "mailbox", "screen"].filter(id => previewOffers(id as CapabilityId)) as CapabilityId[] };
}

function sampleControllers(now: number): Controller[] {
  // `?stress` gives the first controller a 60-letter name and every permission, with a shell that ends today and files that last.
  // `?stress=far` ends both tomorrow, so their times show the date too.
  if (previewQuery.has("stress")) {
    const tomorrow = new Date();
    tomorrow.setHours(26, 0, 0, 0);
    const far = previewQuery.get("stress") === "far";
    return [{
      id: "studio", name: "Estación de trabajo del estudio de diseño del tercer piso 1B", kind: "desktop", lastAccess: now - 5 * 60, connected: true,
      permissions: { level: { kind: "full" }, screen: true, mailbox: true, shell: true, files: true },
      shell: { until: far ? Math.floor(tomorrow.getTime() / 1000) : now + 3600 },
      files: { scope: "folders", folders: ["~/Lazy Worker"], mode: "read", until: far ? Math.floor(tomorrow.getTime() / 1000) : "untilOff" },
    }];
  }
  const office: Controller = {
    id: "office", name: "MacBook Air de la oficina", kind: "laptop", lastAccess: now - 26 * 3600, connected: false,
    permissions: { level: { kind: "custom", capabilities: ["tools", "awake", "passThrough", "providers"] }, screen: false, mailbox: false, shell: false, files: false }, shell: null, files: null,
  };
  // `?controllers=one` is one controller without Screen, so turning Screen Sharing on offers it by name.
  if (previewQuery.get("controllers") === "one") return [office];
  // The first device has the recommended level with Files for good and Terminal until 18:00 (two hours on after 16:00). With
  // `?shell-expired` its Terminal ends six seconds after the page opens, so its row, its window, and the bell show an end.
  const evening = new Date();
  evening.setHours(evening.getHours() < 16 ? 18 : evening.getHours() + 2, 0, 0, 0);
  const shellEnd = previewQuery.has("shell-expired") ? now + 6 : Math.floor(evening.getTime() / 1000);
  // The second has a Custom level with Files for an hour.
  office.files = { scope: "folders", folders: ["~/Lazy Worker"], mode: "read", until: now + 3600 };
  office.permissions.files = true;
  return [
    {
      id: "studio", name: "iMac del estudio", kind: "desktop", lastAccess: now - 5 * 60, connected: true,
      permissions: { level: previewRecommended(), screen: true, mailbox: true, shell: true, files: true },
      shell: { until: shellEnd },
      files: { scope: "folders", folders: ["~/Documents", "~/Downloads"], mode: "readWrite", until: "untilOff" },
    },
    office,
    {
      id: "new", name: "Mac mini", kind: "desktop", lastAccess: null, connected: false,
      permissions: { level: { kind: "paired" }, screen: false, mailbox: true, shell: false, files: false }, shell: null, files: null,
    },
    // `?mailbox-gone` is a device that left a message here before its mailbox was turned off.
    ...(previewQuery.has("mailbox-gone") ? [{
      id: previewGoneId, name: "Mac mini de la sala", kind: "desktop" as const, lastAccess: now - 7200, connected: false,
      permissions: { level: { kind: "custom" as const, capabilities: ["awake" as const] }, screen: false, mailbox: false, shell: false, files: false }, shell: null, files: null,
    }] : []),
  ];
}

function previewEntries(now: number): RemoteLogEntry[] {
  const studio = { peer: "studio", name: "iMac del estudio" };
  const office = { peer: "office", name: "MacBook Air de la oficina" };
  return [
    { time: now - 20, ...studio, request: "getStatuses", outcome: "ok" },
    { time: now - 95, ...studio, request: "setToolActive", outcome: "ok" },
    { time: now - 240, ...office, request: "getDevices", outcome: "localOnly" },
    { time: now - 400, ...office, request: "setToolActive", outcome: "notPermitted", count: 7 },
    { time: now - 3 * 3600, ...office, request: "launchProxyApp", outcome: "notPermitted" },
    { time: now - 26 * 3600, ...office, request: "getPreferences", outcome: "ok" },
    { time: now - 2 * 86400, ...studio, request: "getStatuses", outcome: "ok" },
    { time: now - 130, ...studio, request: "fileUpload", outcome: "ok", detail: "Proyectos/lazy-worker/docs/informe.pdf", size: 8_000_000 },
    { time: now - 260, ...studio, request: "fileDelete", outcome: "ok", detail: "Lazy Worker/notas viejas.txt", size: 1_200 },
    { time: now - 900, ...studio, request: "fileDownload", outcome: "ok", detail: "Lazy Worker/Clips/demo.mp4", size: 18_400_000 },
    { time: now - 4 * 3600, ...office, request: "beginUpload", outcome: "notPermitted" },
    { time: now - 5 * 3600, ...studio, request: "filesGranted", outcome: "ok", detail: "folders readWrite" },
  ];
}

export function previewControllerList(): Controller[] {
  previewControllers ??= sampleControllers(Math.floor(Date.now() / 1000));
  return previewControllers;
}

export function previewLogList(): RemoteLogEntry[] {
  previewLog ??= previewEntries(Math.floor(Date.now() / 1000)).sort((a, b) => b.time - a.time);
  return previewLog;
}

const previewAccess: RemoteAccess = { ...(previewStates[previewQuery.get("remote") ?? ""] ?? previewStates.keys) };
/** `?macos=12` shows the guide of macOS 12, and `?remote-fails` makes turning on fail until the user does it in Sharing. */
if (previewQuery.has("macos")) previewAccess.macosMajor = Number(previewQuery.get("macos")) || 26;

/** A preview shows Screen Sharing on this device with `?screen=off|nouser`, and on the sample device with `?remote-screen=off|nouser|denied`. */
const previewScreen: ScreenSharing = {
  on: previewQuery.get("screen") !== "off", userAllowed: previewQuery.get("screen") === "nouser" ? false : true,
  ours: previewSystem().name === "linux",
};
function previewRemoteScreen(): ScreenSharing {
  const mode = previewQuery.get("remote-screen");
  return { on: mode !== "off", userAllowed: mode === "nouser" ? false : true };
}

/** The tools that a preview shows on another device. A change lasts until the page reloads. */
const previewRemoteRunning = new Map<string, Set<ToolId>>();

/** The applications of the sample device. A preview has real icons for three of them. */
const previewApps: { bundleId: string; name: string; version: string; icon?: string }[] = [
  ["com.apple.Safari", "Safari", "17.4", safariIcon], ["com.apple.Notes", "Notes", "4.11", notesIcon],
  ["com.anthropic.claudefordesktop", "Claude", "0.9.2", claudeIcon], ["com.apple.Maps", "Maps", "3.0"],
  ["com.apple.mail", "Mail", "16.0"], ["com.apple.iCal", "Calendar", "14.0"], ["com.apple.Photos", "Photos", "9.0"],
  ["com.apple.Music", "Music", "1.4"], ["com.apple.TV", "TV", "1.4"], ["com.apple.podcasts", "Podcasts", "1.1"],
  ["com.apple.reminders", "Reminders", "7.0"], ["com.apple.freeform", "Freeform", "2.0"],
  ["com.apple.Preview", "Preview", "11.0"], ["com.apple.TextEdit", "TextEdit", "1.19"],
  ["com.apple.calculator", "Calculator", "11.0"], ["com.apple.systempreferences", "System Settings", "15.0"],
  ["com.apple.Terminal", "Terminal", "2.14"], ["com.apple.ActivityMonitor", "Activity Monitor", "10.14"],
  ["com.apple.finder", "Finder", "15.0"], ["com.apple.dt.Xcode", "Xcode", "16.1"],
  ["com.microsoft.VSCode", "Visual Studio Code with an extremely long name that has to wrap", "1.95"],
  ["org.mozilla.firefox", "Firefox", "132.0"], ["com.spotify.client", "Spotify", "1.2"],
  ["com.tinyspeck.slackmacgap", "Slack", "4.40"], ["us.zoom.xos", "zoom.us", "6.2"],
  ["com.figma.Desktop", "Figma", "124.0"], ["com.docker.docker", "Docker", "4.35"],
  ["com.rendis.lazyworker", "Lazy Worker", previewVersion],
].map(([bundleId, name, version, icon]) => ({ bundleId, name, version, icon }));
const previewOpen = new Set(["com.apple.Safari", "com.apple.finder", "com.anthropic.claudefordesktop"]);
const previewPinned = ["com.apple.Safari", "com.apple.Notes", "com.anthropic.claudefordesktop"];

/** The sample list a preview shows, so the whole Devices view can be checked. Times follow the clock. */
export function previewDevices(): DevicesOverview {
  const now = Math.floor(Date.now() / 1000);
  settlePreviewPairing(now);
  const overview = previewDeviceList(now);
  // `?no-devices` pairs this Mac with nothing, so the Client view can show that no server exists anywhere.
  if (previewQuery.has("no-devices")) overview.devices = [];
  // `?denied` and `?remote-off` show the first device as refusing this Mac, as a real check finds it.
  const refusing = previewQuery.has("denied") ? "denied" : previewQuery.has("remote-off") ? "remoteOff" : null;
  if (refusing && overview.devices[0]) overview.devices[0] = { ...overview.devices[0], refusal: refusing, online: refusing === "denied" };
  const providers = loadPreviewPreferences().providers.map(server => server.id);
  const shares = overview.devices.map(device => device.share);
  overview.shared = {
    passThrough: shares.filter(share => !share.noPassThrough).length,
    providers: Object.fromEntries(providers.map(id => [id, shares.filter(share => lendsProvider(share, id)).length])),
  };
  return overview;
}

/** The name of this device in the samples. */
const previewName = system.name === "windows" ? "PORTATIL-ALEX" : "MacBook Pro";

/** The devices the preview forgot while they were offline. */
const previewLeaving: DevicesOverview["leaving"] = [];

function previewDeviceList(now: number): DevicesOverview {
  return {
    shared: { passThrough: 0, providers: {} },
    leaving: [...previewLeaving],
    thisDevice: {
      name: previewName, kind: "laptop", remoteAccess: { ...previewAccess }, pairing: { ...previewPairing },
      sshClient: previewSshClient,
      account: "alex",
      home: system.name === "windows" ? "C:\\Users\\alex" : "/Users/alex",
      controllers: previewControllerList().map(controller => {
        // A grant that has ended is off, as on the device.
        const ended = typeof controller.shell?.until === "number" && controller.shell.until <= now;
        const shell = ended ? null : controller.shell;
        const filesEnded = typeof controller.files?.until === "number" && controller.files.until <= now;
        const files = filesEnded ? null : controller.files;
        return { ...controller, shell, files, permissions: { ...controller.permissions, shell: shell !== null, files: files !== null } };
      }),
      capabilities: previewCapabilities.filter(({ id }) => previewOffers(id)).map(capability => ({ ...capability })),
      pairingLevel: previewPairingLevel(),
      recommendedLevel: previewRecommended(),
      socket: { listening: true, error: null },
      warnings: previewWarningList().map(warning => ({ ...warning })),
    },
    devices: previewQuery.has("hub-only") ? [] : [
      {
        id: "studio", name: "iMac del estudio", kind: "desktop", online: true,
        user: "studio", host: "imac-del-estudio.local", port: 22, added: now - 12 * 86400,
        tools: [{ id: "activity", running: true }, { id: "caffeinate", running: false }],
        apps: { pinned: [...previewPinned] }, ...previewHubShareOf("studio", true),
        // With `?share-bridged`, the hub also bridges the Pass-through and a provider of another device it controls.
        ...previewQuery.has("share-bridged") ? { shareBridged: [
          { name: "via:00000000000000000000000000000b1d:passthrough", device: "Office iMac", title: null, icon: "globe" },
          { name: "via:00000000000000000000000000000b1d:provider:p-office-kimi", device: "Office iMac", title: "Kimi", icon: "kimi" },
        ] } : {},
      },
      {
        id: "old", name: "MacBook Air de la oficina con un nombre muy largo para probar el ajuste", kind: "laptop",
        user: "oficina", host: "192.168.1.40", port: 22, added: now - 90 * 86400,
        online: false, lastVersion: "1.0.0-beta.46", tools: [], apps: { pinned: [] }, ...previewHubShareOf("old", false),
      },
      // The samples show a current device (studio), an offline one with its last seen version (old), and, with `?update-all`,
      // an online one that runs an older version (lab).
      // `?update-all` adds a device that runs an older version, so Update all shows; `?update-all=fail` makes its first
      // update fail, and Try again then works; `?update-all=many` adds a second one.
      ...previewQuery.has("update-all") ? [{
        id: "lab", name: "Mac mini del laboratorio", kind: "desktop" as const, online: true,
        user: "lab", host: "mac-mini.local", port: 22, added: now - 3 * 86400, tools: [], apps: { pinned: [] },
        ...previewHubShareOf("lab", true),
      }] : [],
      ...previewQuery.get("update-all") === "many" ? [{
        id: "workshop", name: "Mac mini del taller", kind: "desktop" as const, online: true,
        user: "taller", host: "mac-mini-taller.local", port: 22, added: now - 3 * 86400, tools: [], apps: { pinned: [] },
        ...previewHubShareOf("workshop", true),
      }] : [],
      // `?route-samples` adds a device that gave this Mac no Control, so its provider servers show without use.
      ...previewQuery.has("route-samples") ? [{
        id: "lab", name: "Mac mini del laboratorio", kind: "desktop" as const, online: true,
        user: "lab", host: "mac-mini.local", port: 22, added: now - 3 * 86400, tools: [], apps: { pinned: [] },
        ...previewHubShareOf("lab", true),
      }] : [],
      ...previewDeviceAdditions.map(device => ({ ...device, ...previewHubShareOf(device.id, device.online) })),
    ],
  };
}

/** The tools of a sample device, as a preview shows them in the Devices view. */
export function previewRemoteStatuses(id: string): Statuses {
  const device = previewDevices().devices.find(item => item.id === id);
  const running = previewRemoteRunning.get(id)
    ?? new Set(device?.tools.filter(tool => tool.running).map(tool => tool.id));
  previewRemoteRunning.set(id, running);
  const status = (tool: ToolId): Status => ({
    ...offStatus, supported: true, mode: running.has(tool) ? "manual" : "off",
    elapsedSeconds: running.has(tool) ? 600 : null,
  });
  return { activity: status("activity"), caffeinate: status("caffeinate"), proxy: status("proxy"), meetings: status("meetings") };
}

export async function getSession(): Promise<Session> {
  previewGate("getSession");
  const device = previewDevices().devices.find(item => item.id === remoteId);
  return {
    ...(remoteId === previewHeldId ? previewHeldSystem : {}),
    device: { id: remoteId ?? "", name: device?.name ?? "Device", kind: device?.kind ?? "desktop" },
    permissions: previewPermissions(),
    shell: previewShellOf(remoteId ?? ""),
    version: previewQuery.has("mismatch") ? "0.5.0" : previewVersion,
    // `?update-soon` shows the device about to restart by itself to update, as its banner announces.
    update: previewQuery.has("update-soon") ? { version: previewNextVersion, restartIn: 60 } : { version: null, restartIn: null },
    protocol: previewQuery.has("protocol") ? PROTOCOL + 1 : PROTOCOL,
  };
}

/** The version a sample device updates to. */
const previewNextVersion = previewVersion.replace(/(\d+)$/, digits => String(Number(digits) + 1));
/** The older version of each `?update-all` device until it updates, and how many updates of the first were asked. */
const previewOlder = new Map([["lab", "1.0.0-beta.44"], ["workshop", "1.0.0-beta.44"]]);
let previewLabTries = 0;

export async function remoteCheckForUpdate(id: string): Promise<UpdateStatus> {
  await new Promise(resolve => setTimeout(resolve, 600));
  if (!previewOlder.has(id)) return { version: null, back: false, checked: Math.floor(Date.now() / 1000) };
  return { version: previewVersion, back: false, checked: Math.floor(Date.now() / 1000) };
}

/** The sample device downloads for a few seconds, then its app restarts and answers with the new version. */
export async function remoteRestartToUpdate(id: string): Promise<void> {
  await new Promise(resolve => setTimeout(resolve, 3000));
  if (id === "lab") previewLabTries += 1;
  if (id === "lab" && previewQuery.get("update-all") === "fail" && previewLabTries === 1) throw "updateWaitsForMeeting";
  previewRestarting.add(id);
  window.setTimeout(() => { previewOlder.set(id, previewVersion); previewRestarting.delete(id); }, 4000);
  // `?update-all=installing`: its automatic update got there first, so it says so and restarts by itself all the same.
  if (id === "lab" && previewQuery.get("update-all") === "installing") throw "updateAlreadyInstalling";
}
/** While its app restarts, a sample device does not answer. */
const previewRestarting = new Set<string>();

export async function remoteName(): Promise<string> {
  return previewDevices().devices.find(item => item.id === remoteId)?.name ?? "Device";
}

export async function openRemoteWindow(id: string): Promise<void> {
  window.open(`${location.pathname}?remote=${encodeURIComponent(id)}`, "_blank");
}

export async function remoteStatuses(id: string): Promise<Statuses> {
  if (!previewDevices().devices.some(device => device.id === id)) throw "notPaired";
  const statuses = previewRemoteStatuses(id);
  return id === previewHeldId ? { ...statuses, meetings: { ...statuses.meetings, supported: previewHeldFacts.can.meetings } } : statuses;
}

export async function remoteSession(id: string): Promise<Session> {
  const session = { ...(await getSession()), shell: previewShellOf(id), device: { id, name: "", kind: "desktop" as const } };
  if (previewRestarting.has(id)) throw "appNotRunning";
  if (id === previewHeldId) Object.assign(session, previewHeldSystem);
  return { ...session, version: previewOlder.get(id) ?? session.version };
}

export async function remoteSetToolActive(id: string, tool: ToolId, active: boolean): Promise<Statuses> {
  if (refusal("setToolActive", { tool, active }, undefined)) throw "localOnly";
  const running = previewRemoteStatuses(id) && previewRemoteRunning.get(id)!;
  if (active) running.add(tool);
  else running.delete(tool);
  return previewRemoteStatuses(id);
}

export async function remoteApplications(id: string): Promise<RemoteApp[]> {
  if (!previewDevices().devices.some(device => device.id === id)) throw "notPaired";
  if (refusal("listApplications", undefined, previewPermissions())) throw "notPermitted";
  return previewApps.map(({ bundleId, name, version }) => ({
    bundleId, name, version, open: previewOpen.has(bundleId),
    // The sample shows one application with something waiting, as the Dock of that device would.
    ...bundleId === "com.tinyspeck.slackmacgap" ? { badge: "3" } : {},
    ...bundleId === "com.apple.Terminal" ? { terminal: true } : {},
    // Claude leaves that device through this one, as Open of Open my apps there opens it. `?route=straight` is a copy
    // that was opened without its route.
    ...bundleId === "com.anthropic.claudefordesktop" ? { route: { through: previewName, routed: previewQuery.get("route") !== "straight" } } : {},
  }));
}

export async function remoteOpenApplication(bundleId: string): Promise<void> {
  if (refusal("openApplication", undefined, previewPermissions())) throw "notPermitted";
  await new Promise(resolve => setTimeout(resolve, 700));
  if (!previewApps.some(app => app.bundleId === bundleId)) throw "appNotFound";
  previewOpen.add(bundleId);
}

export async function remoteQuitApplication(bundleId: string): Promise<void> {
  if (refusal("quitApplication", undefined, previewPermissions())) throw "notPermitted";
  await new Promise(resolve => setTimeout(resolve, 700));
  if (bundleId === "com.rendis.lazyworker") throw "appQuitSelf";
  if (!previewOpen.has(bundleId)) throw "appNotOpen";
  previewOpen.delete(bundleId);
}

/**
 * Using an application in a window here. `?mirror=denied` is a device that lacks Accessibility (and this device lacks both
 * permissions), `?mirror=unsupported` one whose macOS cannot share, `?mirror=refused` one that does not allow it, and
 * `?mirror=fails` one that fails for no known reason. `?smooth-remote` is a device that has Prioritize smoothness on.
 */
const mirrorMode = previewQuery.get("mirror");
/** The sample starts with one application in use here and marked for Quick start, so the preview shows every state. */
const previewMirrors: AppMirror[] = [{ id: "studio", bundleId: "com.anthropic.claudefordesktop" }];
const previewQuick: AppMirror[] = [{ id: "studio", bundleId: "com.anthropic.claudefordesktop" }];
const mirrorListeners = new Set<() => void>();
const previewLocalMirror: AppMirrorStatus = { supported: mirrorMode !== "unsupported", screenRecording: mirrorMode !== "denied", accessibility: mirrorMode !== "denied" };
const previewSmooth: SmoothMirror = { on: false, ready: false };
const sameMirror = (a: AppMirror, id: string, bundleId: string): boolean => a.id === id && a.bundleId === bundleId;
const wait = (ms: number): Promise<void> => new Promise(resolve => setTimeout(resolve, ms));

export async function getAppMirrorStatus(): Promise<AppMirrorStatus> {
  return { ...previewLocalMirror };
}

export async function remoteAppMirrorStatus(id: string): Promise<AppMirrorStatus> {
  if (!previewDevices().devices.some(device => device.id === id)) throw "notPaired";
  if (refusal("getAppMirrorStatus", undefined, previewPermissions())) throw "notPermitted";
  return { supported: mirrorMode !== "unsupported", screenRecording: true, accessibility: mirrorMode !== "denied" };
}

export async function requestAppMirrorAccess(permission: AppMirrorPermission): Promise<AppMirrorStatus> {
  previewGate("requestAppMirrorAccess");
  await wait(500);
  previewLocalMirror[permission] = true;
  return { ...previewLocalMirror };
}

/** `?old-displays` is a Mac that keeps displays of earlier versions, and `?old-displays=fails` one that does not let them go. */
let previewOldDisplays = previewQuery.has("old-displays") ? 191 : 0;

export async function getOldDisplays(): Promise<number> {
  return previewOldDisplays;
}

export async function forgetOldDisplays(): Promise<void> {
  previewGate("forgetOldDisplays");
  await wait(900);
  if (previewQuery.get("old-displays") === "fails") throw "oldDisplaysFailed";
  previewOldDisplays = 0;
}

export async function useApplication(id: string, bundleId: string): Promise<void> {
  previewGate("useApplication");
  await wait(mirrorMode === null ? 1200 : 700);
  if (mirrorMode === "refused") throw "useApplicationsNotAllowed";
  if (mirrorMode === "unsupported") throw "appMirrorUnsupported";
  if (mirrorMode === "denied") throw "appMirrorNotAllowed";
  if (mirrorMode === "fails") throw "appMirrorFailed";
  if (!previewApps.some(app => app.bundleId === bundleId)) throw "appNotFound";
  if (previewMirrors.some(mirror => sameMirror(mirror, id, bundleId))) return;
  previewMirrors.push({ id, bundleId });
  previewOpen.add(bundleId);
  mirrorListeners.forEach(listener => listener());
}

export async function getAppMirrors(): Promise<AppMirror[]> {
  return previewMirrors.map(mirror => ({ ...mirror }));
}

export function onAppMirrorsChanged(refresh: () => void): void {
  mirrorListeners.add(refresh);
}

export async function endAppMirror(id: string, bundleId: string): Promise<void> {
  previewGate("endAppMirror");
  const index = previewMirrors.findIndex(mirror => sameMirror(mirror, id, bundleId));
  if (index >= 0) previewMirrors.splice(index, 1);
  mirrorListeners.forEach(listener => listener());
}

export async function getAppMirrorQuickStart(): Promise<AppMirror[]> {
  return previewQuick.map(mirror => ({ ...mirror }));
}

export async function setAppMirrorQuickStart(id: string, bundleId: string, on: boolean): Promise<void> {
  previewGate("setAppMirrorQuickStart");
  const index = previewQuick.findIndex(mirror => sameMirror(mirror, id, bundleId));
  if (on && index < 0) previewQuick.push({ id, bundleId });
  if (!on && index >= 0) previewQuick.splice(index, 1);
}

export async function getSmoothMirror(): Promise<SmoothMirror> {
  return { ...previewSmooth };
}

export async function remoteSmoothMirror(id: string): Promise<SmoothMirror> {
  if (!previewDevices().devices.some(device => device.id === id)) throw "notPaired";
  if (refusal("getSmoothMirror", undefined, previewPermissions())) throw "notPermitted";
  return { on: previewQuery.has("smooth-remote"), ready: true };
}

export async function setSmoothMirror(on: boolean): Promise<SmoothMirror> {
  previewGate("setSmoothMirror");
  // The first time on, macOS asks for an administrator password.
  if (on && !previewSmooth.ready) await wait(900);
  Object.assign(previewSmooth, { on, ready: previewSmooth.ready || on });
  return { ...previewSmooth };
}

export async function remoteAppIcon(bundleId: string): Promise<string | null> {
  await new Promise(resolve => setTimeout(resolve, 150));
  return previewApps.find(app => app.bundleId === bundleId)?.icon ?? null;
}

export async function setPinnedApps(bundleIds: string[]): Promise<void> {
  previewPinned.splice(0, previewPinned.length, ...bundleIds);
}

export async function getDevices(): Promise<DevicesOverview> {
  return previewDevices();
}

export async function setPeerPermissions(id: string, permissions: PairingPermissions): Promise<void> {
  const controller = previewControllerList().find(item => item.id === id);
  if (!controller) throw "notPaired";
  controller.permissions = { ...controller.permissions, ...permissions, mailbox: levelAllows(permissions.level, "mailbox") };
}

export async function grantShell(id: string, minutes: number | null): Promise<ShellState> {
  const controller = previewControllerList().find(item => item.id === id);
  if (!controller) throw "notPaired";
  if (minutes !== null && (!Number.isInteger(minutes) || minutes < 1 || minutes > 1440)) throw "shellDurationInvalid";
  controller.shell = { until: minutes === null ? "untilOff" : Math.floor(Date.now() / 1000) + minutes * 60 };
  previewLogList().unshift({
    time: Math.floor(Date.now() / 1000), peer: id, name: controller.name, request: "shellGranted", outcome: "ok",
  });
  return controller.shell;
}

export async function revokeShell(id: string): Promise<void> {
  const controller = previewControllerList().find(item => item.id === id);
  if (!controller) throw "notPaired";
  controller.shell = null;
  previewLogList().unshift({
    time: Math.floor(Date.now() / 1000), peer: id, name: controller.name, request: "shellRevoked", outcome: "ok",
  });
}

export async function dismissKeysWarning(id: number): Promise<void> {
  previewWarnings = previewWarningList().filter(warning => warning.id !== id);
}

export async function openShell(id: string): Promise<void> {
  if (previewShellOf(id) === null) throw "notPermitted";
  if (previewQuery.has("terminal-fails")) throw "terminalFailed";
}

export async function copyShellCommand(id: string): Promise<void> {
  if (previewShellOf(id) === null) throw "notPermitted";
  await copyText("'/usr/bin/ssh' '-F' '/Users/alex/Library/Application Support/lazy-worker/remote/ssh_config' '-o' 'AddressFamily=inet' '-t' '-l' 'studio' '--' 'imac-del-estudio.local' 'shell'");
}

export async function discoverDevices(): Promise<DiscoveredDevice[]> {
  await new Promise(resolve => setTimeout(resolve, 1400));
  // The studio has a pairing window open. The living room one does not, so its account is typed.
  return [
    {
      name: "iMac del estudio", host: "imac-del-estudio.local", port: 22,
      pairing: { account: "estudio", id: "0123456789abcdef0123456789abcdef" },
    },
    { name: "Mac mini de la sala", host: "mac-mini-de-la-sala.local", port: 22, pairing: null },
    // `?many-found` fills the list like a busy office network.
    ...(previewQuery.has("held") ? [{ name: "PC del taller", host: "pc-del-taller.local", port: 22, pairing: { account: "device", id: previewHeldId, dials: true } }] : []),
    ...(previewQuery.has("many-found") ? Array.from({ length: 12 }, (_, at) => ({
      name: `MacBook de la oficina ${at + 1}`, host: `macbook-oficina-${at + 1}.local`, port: 22, pairing: null,
    })) : []),
  ];
}

export async function checkDevice(id: string): Promise<boolean> {
  await new Promise(resolve => setTimeout(resolve, 700));
  const device = previewDevices().devices.find(item => item.id === id);
  if (!device) throw "notPaired";
  // `?route-samples`: the offline device answers its first check, so its servers are known when it goes away.
  if (id === "old" && previewQuery.has("route-samples") && !previewOldChecked) {
    previewOldChecked = true;
    return true;
  }
  // A device that refuses this Mac (`?denied`, `?remote-off`) cannot be used.
  return device.online === true && !device.refusal;
}

/** What the person here chose for the device that pairs next, as the window sends it. */
let previewPairingChosen: AccessLevel | undefined;
export async function setPairingPermissions(permissions: PairingPermissions): Promise<void> {
  previewPairingChosen = permissions.level;
}

export async function openPairing(permissions?: PairingPermissions): Promise<OpenedPairing> {
  previewPairingChosen = permissions?.level;
  const expires = Math.floor(Date.now() / 1000) + 600;
  previewPairingOpened = Math.floor(Date.now() / 1000);
  Object.assign(previewPairing, { open: true, expires, attemptsLeft: 3, paired: undefined });
  return { code: "482913", account: "alex", expires };
}

export async function closePairing(): Promise<void> {
  Object.assign(previewPairing, { open: false, expires: null, attemptsLeft: 0 });
}

/** A device that keeps its link here: with `?held` it can be paired, and with `?held=paired` it is paired already. */
function previewHeld(id: string): RemoteDevice {
  return {
    id, name: "PC del taller", kind: "desktop", user: "device", host: "pc-del-taller.local", port: 22, added: Math.floor(Date.now() / 1000), held: true,
    // It comes in through the remote access of this device, so it is away while that is off (`&remote=off`).
    get online() { return previewAccess.remoteLogin === "on"; }, tools: [], apps: { pinned: [] }, share: {}, shareChannels: 0, shareServices: 0,
  };
}
if (previewQuery.get("held") === "paired") previewDeviceAdditions.push(previewHeld(previewHeldId));
/** What a held device says of its system. */
const previewHeldSystem: Pick<Session, "offers" | "system"> = {
  offers: { capabilities: ["tools", "awake", "passThrough", "providers", "hub", "actions", "mailbox"], files: false },
  system: previewHeldFacts,
};

export async function pairDevice(user: string, host: string, port: number | null, code: string, dials?: string): Promise<RemoteDevice> {
  await new Promise(resolve => setTimeout(resolve, 900));
  if (!/^\d{6}$/.test(code)) throw "pairingCodeInvalid";
  // A preview takes one code, so a wrong one can be tried too.
  if (code !== "123456") throw "wrongCode";
  const device: RemoteDevice = dials ? previewHeld(dials) : {
    id: Array.from({ length: 32 }, () => Math.floor(Math.random() * 16).toString(16)).join(""),
    name: host, kind: "desktop", user, host, port: port ?? 22, added: Math.floor(Date.now() / 1000), online: true,
    tools: [], apps: { pinned: [] }, share: {}, shareChannels: 0, shareServices: 0,
  };
  previewDeviceAdditions.push(device);
  // `?mutual=known` was paired here before the other way, with Messages only.
  if (previewQuery.get("mutual") === "known") previewControllerList().push({
    id: device.id, name: device.name, kind: device.kind, lastAccess: null, connected: false,
    permissions: { level: { kind: "paired" }, screen: false, mailbox: true, shell: false, files: false }, shell: null, files: null,
  });
  return device;
}

/** `?mutual=old|late|fails`: why mutual control cannot be turned on after a pairing. `?mutual=known` works. */
export async function pairBack(id: string, level: AccessLevel): Promise<void> {
  await new Promise(resolve => setTimeout(resolve, 1200));
  const failure = previewQuery.get("mutual");
  if (failure === "old") throw "pairBackUnsupported";
  if (failure === "late") throw "pairBackClosed";
  if (failure && failure !== "known") throw "sshUnreachable";
  const device = previewDevices().devices.find(item => item.id === id);
  if (!device) throw "notPaired";
  // One that is paired here already only gets the level, like `pair_back` in the app.
  if (previewControllerList().some(item => item.id === id)) return setPeerPermissions(id, { level });
  previewControllers = [...previewControllerList(), {
    id, name: device.name, kind: device.kind, lastAccess: Math.floor(Date.now() / 1000), connected: true,
    permissions: { level, screen: levelAllows(level, "screen"), shell: false, files: false, mailbox: levelAllows(level, "mailbox") }, shell: null, files: null,
  }];
}

export async function forgetDevice(id: string): Promise<{ removeOnDevice: boolean; pending: boolean }> {
  const index = previewDeviceAdditions.findIndex(device => device.id === id);
  if (index >= 0) previewDeviceAdditions.splice(index, 1);
  const known = previewDeviceList(Date.now()).devices.find(device => device.id === id);
  // Forgetting ends both ways.
  previewControllers = previewControllerList().filter(item => item.id !== id);
  if (known && known.online !== true) {
    previewLeaving.push({ id, name: known.name, kind: known.kind });
    return { removeOnDevice: false, pending: true };
  }
  return { removeOnDevice: false, pending: false };
}

export async function undoForgetDevice(id: string): Promise<void> {
  const index = previewLeaving.findIndex(device => device.id === id);
  if (index >= 0) previewLeaving.splice(index, 1);
}

export async function dropForgetDevice(id: string): Promise<void> {
  const index = previewLeaving.findIndex(device => device.id === id);
  if (index >= 0) previewLeaving.splice(index, 1);
}

export async function removePeer(id: string): Promise<void> {
  const controller = previewControllerList().find(item => item.id === id);
  if (!controller) throw "notPaired";
  previewControllers = previewControllerList().filter(item => item.id !== id);
  previewLogList().unshift({
    time: Math.floor(Date.now() / 1000), peer: id, name: controller.name, request: "removePeer", outcome: "ok",
  });
}

/** `?no-ssh`: a device whose system has no SSH client yet. With `?ssh-fails` it cannot be installed. */
let previewSshClient = !previewQuery.has("no-ssh");
export async function installSshClient(): Promise<void> {
  await new Promise(resolve => setTimeout(resolve, 1500));
  if (previewQuery.has("ssh-fails")) throw "sshClientInstallFailed";
  previewSshClient = true;
}

export async function enableRemoteAccess(): Promise<RemoteAccess> {
  await new Promise(resolve => setTimeout(resolve, 900));
  if (previewQuery.has("remote-fails") && previewAccess.remoteLogin === "off") throw "remoteLoginStillOff";
  Object.assign(previewAccess, { remoteLogin: "on", passwordLogin: "blocked", userAllowed: true, managedFile: true, managedCurrent: true, sshProtected: true });
  return { ...previewAccess };
}

export async function disableRemoteAccess(): Promise<RemoteAccess> {
  Object.assign(previewAccess, { remoteLogin: "off" });
  return { ...previewAccess };
}

export async function openSharingSettings(): Promise<void> {
  // A preview acts as if the user turned Remote Login on and allowed themselves there.
  Object.assign(previewAccess, { remoteLogin: "on", userAllowed: true, passwordLogin: previewAccess.passwordLogin === "unknown" ? "allowed" : previewAccess.passwordLogin });
}

export async function getScreenSharing(): Promise<ScreenSharing> {
  return { ...previewScreen };
}

export async function remoteScreenSharing(id: string): Promise<ScreenSharing> {
  if (!previewDevices().devices.some(device => device.id === id)) throw "notPaired";
  // `?remote-screen=denied` is a device that has not allowed its screen to this one.
  if (previewQuery.get("remote-screen") === "denied") throw "notPermitted";
  return previewRemoteScreen();
}

export async function enableScreenSharing(): Promise<ScreenSharing> {
  await new Promise(resolve => setTimeout(resolve, 900));
  if (previewQuery.has("screen-fails") && !previewScreen.on) throw "screenStillOff";
  Object.assign(previewScreen, { on: true, userAllowed: true });
  return { ...previewScreen };
}

export async function disableScreenSharing(): Promise<ScreenSharing> {
  previewScreen.on = false;
  return { ...previewScreen };
}

export async function openScreenSharingSettings(): Promise<void> {
  // A preview acts as if the user turned Screen Sharing on and allowed themselves there.
  Object.assign(previewScreen, { on: true, userAllowed: true });
}

export async function openScreen(): Promise<void> {
  if (!previewRemoteScreen().on) throw "screenOpenFailed";
}

export async function cutAllAccess(): Promise<void> {
  previewControllers = [];
  previewLogList().unshift({
    time: Math.floor(Date.now() / 1000), peer: null, name: null, request: "cutAll", outcome: "ok",
  });
}

export async function getRemoteLog(): Promise<RemoteLogEntry[]> {
  return previewLogList().map(entry => ({ ...entry }));
}
