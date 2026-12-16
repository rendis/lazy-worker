import type {
  CommandLine, HubShareList, LinkStreams, LostLaunch, PassThroughCheck, ProviderModelList, ProxyCopy, ProxyInstalls,
  ProxyLogEntry, ProxyPeer, ProxySettings, RemoteDevice, ShareCounts, SharedProviders,
} from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import type { mountProviders } from "./providers";
import type { Host, Subject } from "./proxy-model";

/** What the view of AI keeps while it shows. Each part of the view reads and writes it through the context. */
export type ProxyState = {
  settings: ProxySettings | undefined;
  running: boolean;
  enabled: boolean;
  /** Set while this window controls another device: its address list, port, role, and commands stay with the person there. */
  locked: string | undefined;
  peers: ProxyPeer[];
  log: ProxyLogEntry[];
  logOpen: boolean;
  windowTrigger: HTMLElement | undefined;
  peersRequested: number;
  installs: ProxyInstalls | undefined;
  /** What the modal shows. It keeps its content while it closes, so only `modalOpen` changes then. */
  subject: Subject | undefined;
  modalOpen: boolean;
  modalTrigger: HTMLElement | undefined;
  editingApp: string | undefined;
  launchedApp: string | undefined;
  /** The app whose Open was pressed and has not opened yet. */
  openingApp: string | undefined;
  /** The client whose route list shows in the route window. One at a time. */
  pickerApp: string | undefined;
  /** The line each client's route runs, as the app built it, for the route it was asked for. */
  commandLines: Map<string, { signature: string; line?: CommandLine; error?: Message }>;
  /** The copied lines whose key lives now, of every client. */
  copies: ProxyCopy[];
  /** The clients whose launch from before a restart of the app lost its way out. */
  lost: LostLaunch[];
  /** The client whose Reopen asks for confirmation now, and the one that reopens now. */
  reopening: string | undefined;
  reopenBusy: string | undefined;
  /** The connections on the Pass-through links now: never what they carry. */
  linkStreams: LinkStreams;
  /** The Internet access choice while it saves on each device. */
  internetPending: boolean | undefined;
  /** What each region of the page was built from, so an unchanged one is not built again. */
  signatures: Record<string, string>;
  /** Counts the groups of the route lists, so each heading has an id of its own. */
  routeGroups: number;
  /**
   * The devices this Mac controls, what each one answered to its last check, and what each one shares of its
   * providers with this Mac, for this session. Names come from those devices, so they are only ever set as text.
   */
  pairedDevices: RemoteDevice[];
  /** How many of those devices get each service of this Mac while it is on. */
  shareCounts: ShareCounts;
  devicesLoaded: boolean;
  devicesAsked: boolean;
  deviceOnline: Map<string, boolean>;
  sharedCache: Map<string, SharedProviders | "failed">;
  deviceTicker: number | undefined;
  /**
   * What each hub that controls this Mac shares with it, for this session. The hub chooses it, and its connections wait
   * here, so this Mac only reads it. Names come from those hubs, so they are only ever set as text.
   */
  hubShares: HubShareList[];
  hubsLoaded: boolean;
  /** The provider servers and Pass-throughs of other devices whose power change runs, as `device server` or `device pass-through`. */
  remotePending: Set<string>;
  /** What the row of a provider server of another device says under it: that it still waits, or why a change failed. */
  remoteNotes: Map<string, string>;
  /** The full model lists of provider servers of other devices, as `device server`, read while the modal shows. */
  remoteModels: Map<string, ProviderModelList | "loading" | "failed">;
  /**
   * Whether the network of each device inspects encrypted traffic, as a TLS handshake through its Pass-through shows it,
   * for this session. A check runs while the Pass-through there is on and usable here.
   */
  tlsChecks: Map<string, PassThroughCheck | "checking">;
  /** Devices whose kept check is out of date, because their Pass-through went off or they went offline. */
  tlsStale: Set<string>;
};

/** What a part asks of the whole view: draw it again, open the app window, open the route window. `proxy.ts` supplies them. */
export type ProxyCalls = {
  render(): void;
  setModal(next: Subject | undefined, trigger?: HTMLElement): void;
  setPicker(id: string | undefined, focusChip: boolean): void;
};

/** The provider servers of this device, which the view lists and reads. */
export type Providers = ReturnType<typeof mountProviders>;

/** The one object each part of the view gets: the words and the app's hooks, the shared state, and the calls between parts. */
export type ProxyContext = {
  host: Host;
  /** The page of AI. */
  view: HTMLElement;
  providers: Providers;
  state: ProxyState;
  calls: ProxyCalls;
};

export function createState(): ProxyState {
  return {
    settings: undefined,
    running: false,
    enabled: false,
    locked: undefined,
    peers: [],
    log: [],
    logOpen: false,
    windowTrigger: undefined,
    peersRequested: 0,
    installs: undefined,
    subject: undefined,
    modalOpen: false,
    modalTrigger: undefined,
    editingApp: undefined,
    launchedApp: undefined,
    openingApp: undefined,
    pickerApp: undefined,
    commandLines: new Map(),
    copies: [],
    lost: [],
    reopening: undefined,
    reopenBusy: undefined,
    linkStreams: { limit: 512, devices: {}, hubs: {} },
    internetPending: undefined,
    signatures: {},
    routeGroups: 0,
    pairedDevices: [],
    shareCounts: { passThrough: 0, providers: {} },
    devicesLoaded: false,
    devicesAsked: false,
    deviceOnline: new Map(),
    sharedCache: new Map(),
    deviceTicker: undefined,
    hubShares: [],
    hubsLoaded: false,
    remotePending: new Set(),
    remoteNotes: new Map(),
    remoteModels: new Map(),
    tlsChecks: new Map(),
    tlsStale: new Set(),
  };
}

/** Builds a region of the page again only when what it shows changed. */
export function sync(ctx: ProxyContext, region: string, state: unknown, build: () => void): void {
  const signature = JSON.stringify(state);
  if (ctx.state.signatures[region] === signature) return;
  ctx.state.signatures[region] = signature;
  build();
  ctx.host.refreshIcons();
}

/** Turns off a control of the proxy that this window may not change, or back on, and gives the reason as its tip. */
export function lock(ctx: ProxyContext, control: HTMLElement, label?: string): void {
  const { locked } = ctx.state;
  control.classList.toggle("reason", locked !== undefined && label === undefined);
  if (locked !== undefined) {
    control.setAttribute("data-tip", locked);
    control.setAttribute("data-blocked", "");
  } else if (control.hasAttribute("data-blocked")) {
    control.removeAttribute("data-blocked");
    if (label === undefined) control.removeAttribute("data-tip");
    else control.setAttribute("data-tip", label);
  }
}
