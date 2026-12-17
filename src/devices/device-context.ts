import { type DevicesOverview, type MailboxSummary, type ScreenSharing, type SavedAction, type MailboxParty, type RemoteApp, type KeysWarning, type RemoteTool, type ShellState, type DeviceKind, type RemoteDevice } from "../bridge/desktop";
import { type FileShare } from "../bridge/files";
import { type Message, type Language } from "../i18n/messages";
import { labels } from "../ui/dom";
import { type Session } from "../bridge/remote";
import type { UiApi } from "./device-ui";
import type { NavApi } from "./device-nav";
import type { LiveApi } from "./device-live";
import type { ActionRowsApi } from "./device-action-rows";
import type { AppsApi } from "./device-apps";
import type { ShareApi } from "./device-share";
import type { RemoteApi } from "./device-remote";
import type { ControllersApi } from "./device-controllers";
import type { ThisApi } from "./device-this";
import type { AccessApi } from "./device-access";
import type { LeavingApi } from "./device-leaving";
import type { ConnectApi } from "./device-connect";
import type { PairingApi } from "./device-pairing";
import type { CardsApi } from "./device-cards";
import type { UpdatesApi } from "./device-updates";
import type { ViewApi } from "./device-view";

/** How long the result of a pairing that worked stays before its window closes by itself, in milliseconds. */
export const RESULT_CLOSE = 8000;
export const openKey = "lazy-worker-devices-open";

export type Host = {
  updateDevices(overview: DevicesOverview): void;
  translate(key: Message): string;
  language(): Language;
  refreshIcons(): void;
  /** Shows the notice of a failed change. `error` is the code that the app sent, when it sent one. */
  fail(error: unknown): void;
  /** Shows a message that is not a failure. */
  notify(message: Message): void;
  /** Opens the mailbox with a device. `online` is nothing for a device that controls this one. */
  openMailbox(party: MailboxParty, name: string, online: boolean | null, trigger: HTMLElement): void;
  /** Goes to a place of the app by its route, such as `tool:proxy` for AI apps. */
  openRoute(route: string): void;
};
export type Row<T> = { root: HTMLElement; update(item: T): void; /** Takes away what the row put outside its own element, when the row goes. */ dispose?(): void };
/** An application row. `use` says that the device lets this one show its applications in a window here, so the row has more columns. */
/** A row of the Applications tab: whether the device lets this one use it here, whether it is pinned, and whether no more can be. */
export type AppItem = RemoteApp & { id: string; use: boolean; pinned: boolean; full: boolean; needsShell: boolean };
export type WarningItem = Omit<KeysWarning, "id"> & { id: string };
/** What the last read of a device found. The session is read less often than the tools, because it rarely changes. */
export type LiveDevice = {
  tools?: RemoteTool[]; error?: string; permissions?: Session["permissions"]; shell?: ShellState;
  /** The version of Lazy Worker there, and the update that waits there, for Update all. */
  version?: string; update?: Session["update"];
  /** What the device shares with this one, and the code that ended the last read of it. */
  files?: FileShare; filesError?: string;
  /** What the last read of its Screen Sharing found, and the code that ended it when it failed. */
  screen?: ScreenSharing; screenError?: string;
};
export type Item = {
  id: string; self: boolean; name: string; kind: DeviceKind;
  /** A device forgotten while out of reach, which this Mac still asks to take its key out. */
  leaving?: true;
  data: DevicesOverview["thisDevice"] | RemoteDevice | DevicesOverview["leaving"][number];
};

/** Replaces `{name}` markers. A function does the replacing, so a `$` in a name stays as it is. */
export type Stored = { tabs: Record<string, string>; recent: Record<string, Record<string, number>> };

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/**
 * The last tab of each device and the applications used last are a per-viewer convenience: the view works without
 * storage. Every device starts closed, so older data that kept which one was open is not read.
 */
export function readStored(): Stored {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(openKey) ?? "{}");
    if (!isRecord(stored)) return { tabs: {}, recent: {} };
    return {
      tabs: Object.fromEntries(Object.entries(isRecord(stored.tabs) ? stored.tabs : {})
        .filter(([, value]) => typeof value === "string")) as Record<string, string>,
      recent: Object.fromEntries(Object.entries(isRecord(stored.recent) ? stored.recent : {}).flatMap(([device, apps]) => isRecord(apps)
        ? [[device, Object.fromEntries(Object.entries(apps).filter(([, time]) => typeof time === "number"))]] : [])) as Record<string, Record<string, number>>,
    };
  } catch {
    return { tabs: {}, recent: {} };
  }
}
export function createContext(host: Host) {

  const t = host.translate;
  const deviceList = document.getElementById("device-list")!;
  const addButton = document.getElementById("add-device") as HTMLButtonElement;
  // The other way into pairing: let another Mac control this one. It shows the code while the window waits.
  const allowButton = document.getElementById("allow-control") as HTMLButtonElement;
  /** Opens the Access tab of this device and puts the focus on Turn on remote access. Set when its card is built. */
  let revealAccess: (() => void) | undefined;
  /** Set when Allow control led to the Access tab, so the pairing window opens once remote access is on. */
  let pairAfterAccess = false;

  let overview: DevicesOverview | undefined;
  /** What the mailbox knows of each conversation: new items, and whether a device allows it. */
  let mailboxes: MailboxSummary[] = [];
  let enabling = false;
  /** What this device found about its own Screen Sharing. Nothing until the first answer. */
  let localScreen: ScreenSharing | undefined;
  let enablingScreen = false;
  /** Set when the person here just turned Screen Sharing on, so the row offers to let a controller open it. */
  let offerScreen = false;
  /** What waits for a second click: a device id, or `cut` for all access. Only one thing waits at a time. */
  let confirming: string | undefined;
  const storedState = readStored();
  /** When an application was last opened from here, by device and bundle identifier. */
  let recentApps = storedState.recent as Record<string, Record<string, number>>;
  /** How each device row opens and closes, by key. */
  const disclosures = new Map<string, (open: boolean) => void>();
  let built = false;
  /** What the last read of each device's tools found. `error` is the code that ended the last read, if one did. */
  const live = new Map<string, LiveDevice>();
  /** The actions of this device, and of each device that this one controls once its section is open. */
  let localActions: SavedAction[] = [];
  let localActionsError: string | undefined;
  /** The devices whose reachability is being checked now, so a slow check is never started twice. */
  const reaching = new Set<string>();
  /** The provider servers of this Mac, which it can share with a device. The names are its own. */
  let providerServers: { id: string; name: string; icon: string; on: boolean; keyless: boolean }[] = [];

  /** Texts of the windows. They are set again when the language changes. */
  const words = labels(t);
  const { bind, track } = words;

  /** The names of the provider servers of this Mac, for the log. */
  let providerNames = new Map<string, string>();

  /** Fields that hold typed input. They are emptied when the user leaves the view. */
  const searches = new Set<() => boolean>();
  return {
    host,
    t,
    deviceList,
    addButton,
    allowButton,
    revealAccess: revealAccess as (() => void) | undefined,
    pairAfterAccess: pairAfterAccess as boolean,
    overview: overview as DevicesOverview | undefined,
    mailboxes: mailboxes as MailboxSummary[],
    enabling: enabling as boolean,
    localScreen: localScreen as ScreenSharing | undefined,
    enablingScreen: enablingScreen as boolean,
    offerScreen: offerScreen as boolean,
    confirming: confirming as string | undefined,
    storedState,
    recentApps: recentApps as Record<string, Record<string, number>>,
    disclosures,
    built: built as boolean,
    live,
    localActions: localActions as SavedAction[],
    localActionsError: localActionsError as string | undefined,
    reaching,
    providerServers: providerServers as { id: string; name: string; icon: string; on: boolean; keyless: boolean }[],
    words,
    bind,
    track,
    providerNames: providerNames as Map<string, string>,
    searches,
  };
}

/** Everything the parts of the view share: the state and the helpers that each part mounts. */
export type DevicesContext = ReturnType<typeof createContext>
  & UiApi
  & NavApi
  & LiveApi
  & ActionRowsApi
  & AppsApi
  & ShareApi
  & RemoteApi
  & ControllersApi
  & ThisApi
  & AccessApi
  & LeavingApi
  & ConnectApi
  & PairingApi
  & CardsApi
  & UpdatesApi
  & ViewApi;
