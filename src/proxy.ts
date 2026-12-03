import {
  builtInClient, desktop, noClientModels, type ClientModels, type CommandLine, type ProxyCopy, type LostLaunch, type LinkStreams, type BridgedShare, type ClientRoute, type DeviceKind, type HubShareList, type ProviderLogEntry, type ProviderModels,
  type ProviderServerState, type ProxyApp, type ProxyInstalls, type ProxyLogEntry, type ProxyPeer, type ProxySettings,
  type PassThroughCheck, type ProviderModelList, type RemoteDevice, type HubShare, type ShareCounts, type SharedProviders, type SharedProviderServer, type TlsIssuer,
} from "./desktop";
import { formatBytes } from "./files";
import { messages, type Message } from "./messages";
import { mountStatus } from "./modules";
import { errorKey, infoTip, ModelPicker, mountProviders } from "./providers";
import { flowText } from "./motion";
import { isLinkError } from "./remote";
import { formatMoment } from "./time";
import { sessionTimer } from "./session-timer";
import { tabset } from "./tabs";
import { mountWindow } from "./windows";
import { anyIcon, brandMarks, card, enter, glide, leave, places } from "./cards";
import { collapse, disclosure, h, icon, mountDisclosure, setCollapse } from "./dom";
import "./proxy.css";


/** Brands the icon picker offers, with the name each one shows. */
const brandNames: Record<string, string> = {
  claude: "Claude", openai: "OpenAI", googlegemini: "Gemini", deepseek: "DeepSeek", kimi: "Kimi", qwen: "Qwen",
  mistralai: "Mistral", minimax: "MiniMax", meta: "Meta", perplexity: "Perplexity", ollama: "Ollama",
  lmstudio: "LM Studio", openrouter: "OpenRouter", huggingface: "Hugging Face", githubcopilot: "GitHub Copilot",
  cursor: "Cursor", windsurf: "Windsurf", cline: "Cline", opencode: "OpenCode", zedindustries: "Zed",
};
/** The brand mark of each built-in tool. Its commands live in `builtInClients` in `src/desktop.ts`. */
const builtInBrands: Record<string, string> = { claude: "claude", codex: "openai" };
/** The short words a route option shows for why a provider cannot answer a tool. */
const providerOffHints: Partial<Record<Message, Message>> = {
  providerNeedsCode: "providerOnlyCode", providerNoClaudeCode: "routeNoClaude", providerNoCodex: "routeNoCodex",
  openNeedsKey: "routeNoKey",
};

/** The short words a card's status line shows for a reason that keeps a route from opening. Its tip has the reason in full. */
const shortReasons: Partial<Record<Message, Message>> = {
  deviceOfflineTip: "statusOffline", passThroughOffOn: "statusPassThroughOff", providerOffOn: "statusServerOff",
  providerOff: "statusServerOffHere", providerChoose: "statusServerGone", routeDeviceGone: "statusDeviceGone",
  routeHubGone: "statusNotShared", hubNotShared: "statusNotShared", providerNotShared: "statusNotShared",
  hubChannelUnavailable: "statusNotReady", passThroughNeedsControl: "routeNeedsControl",
};

/** One radio value per route. */
function routeKey(route: ClientRoute): string {
  switch (route.kind) {
    case "plan": return "plan";
    case "provider": return `provider:${route.server}`;
    case "devicePlan": return `device:${route.device}`;
    case "deviceProvider": return `device:${route.device}:${route.server}`;
    case "hubPassThrough": return route.via ? `via:${route.hub}:${route.via}` : `hub:${route.hub}`;
    case "hubProvider": return route.via ? `via:${route.hub}:${route.via}:${route.server}` : `hub:${route.hub}:${route.server}`;
  }
}

/** The route of a radio value. */
function routeFromKey(key: string): ClientRoute | undefined {
  if (key === "plan") return { kind: key };
  if (key.startsWith("provider:")) return { kind: "provider", server: key.slice("provider:".length) };
  if (key.startsWith("via:")) {
    const [, hub, via, server, ...more] = key.split(":");
    if (!hub || !via || more.length > 0) return undefined;
    return server ? { kind: "hubProvider", hub, server, via } : { kind: "hubPassThrough", hub, via };
  }
  const [word, device, server, ...rest] = key.split(":");
  if ((word !== "device" && word !== "hub") || !device || rest.length > 0) return undefined;
  if (word === "hub") return server ? { kind: "hubProvider", hub: device, server } : { kind: "hubPassThrough", hub: device };
  return server ? { kind: "deviceProvider", device, server } : { kind: "devicePlan", device };
}
/** How often the open view asks which desktop apps run, so Open follows an app that quits. */
const APP_CHECK_MS = 2000;
const deviceIcons: Record<DeviceKind, string> = { laptop: "laptop", desktop: "monitor" };
/** How often the paired devices are checked while a client tool's modal shows, in milliseconds. */
const devicePoll = 10_000;
/** After this many milliseconds a power change of another device says that it waits for that device. */
const waitNote = 3_000;
/** The variables a command of the user's own gets with a provider. Names only: their values stay in the launch. */
const commandVariables = ["OPENAI_BASE_URL", "OPENAI_API_KEY", "ANTHROPIC_BASE_URL", "ANTHROPIC_AUTH_TOKEN", "LW_MODEL"];
/** The models each kind of tool asks a provider for, and the server model each one falls back to. */
const clientModels: Record<"claude" | "codex" | "custom", [keyof ClientModels, Message, keyof ProviderServerState["models"]][]> = {
  claude: [["opus", "modelOpus", "opus"], ["sonnet", "modelSonnet", "sonnet"], ["haiku", "modelHaiku", "haiku"]],
  codex: [["model", "modelCodex", "codex"]],
  custom: [["model", "modelCustom", "sonnet"]],
};
const customIcons = [
  "terminal", "sparkles", "bot", "brain", "code", "globe", "cloud", "message-square", "cpu", "rocket", "box",
];
const logOutcomes: Record<ProxyLogEntry["outcome"], Message> = {
  ok: "logOk", blocked: "logBlocked", unreachable: "logUnreachable", invalid: "logInvalid",
};
/** A note shows when this many connections of one app fail within `troubleWindow` seconds. */
const troubleCount = 3;
const troubleWindow = 60;

/** The plain words of a reason code that a failed connection carries. */
function reasonWords(reason: string): Message {
  if (reason === "streamsFull" || reason === "hubStreamsFull" || reason === "tooManyConnections" || reason === "busy") return "logReasonFull";
  if (reason === "notPermitted" || reason === "notPaired") return "logReasonControl";
  if (reason === "passThroughOff") return "logReasonOff";
  if (reason === "appNotRunning") return "logReasonApp";
  return "logReasonLink";
}
/** The short words of a card whose launch from before a restart could not come back. Its tip has the reason in full. */
const lostReasons: Record<string, Message> = {
  restartPortTaken: "statusPortTaken", restartRouteChanged: "statusRouteChanged", restartRouteGone: "statusDeviceGone",
  restartKeyEnded: "statusKeyEnded",
};
/** A link at this share of its connections says so in amber. */
const nearShare = 0.8;
/** The key of the Pass-through of a device among its power changes, which a provider id never is. */
const passThroughKey = "pass-through";

/** The modal shows one card's settings: the built-in server, a client tool, or the form that adds one. */
type Subject = { kind: "server" } | { kind: "app"; id: string } | { kind: "add" } | { kind: "provider" };
type LogRow = { kind: "proxy"; entry: ProxyLogEntry } | { kind: "provider"; entry: ProviderLogEntry };

type Host = {
  translate(key: Message): string;
  quickStartHint(): string;
  update(apply: (settings: ProxySettings) => ProxySettings): void;
  /** Settles once every change asked for so far is saved. */
  saved(): Promise<void>;
  fail(message: Message): void;
  refreshIcons(): void;
  /** The reason that the settings of the server and the client commands cannot change here, or nothing when they can. */
  lockTip?(): string | undefined;
  /** The reason that provider servers cannot change here, or nothing when they can. */
  providerLockTip?(): string | undefined;
};


/** A built-in tool keeps its own brand. Any other tool shows the icon the user chose. */
function appIcon(app: ProxyApp): HTMLElement {
  const tool = builtInClient(app.id)?.tool;
  return anyIcon(tool ? builtInBrands[tool] : app.icon);
}

/**
 * The card of the Pass-through among the servers of AI. Its switch, power, and status are the proxy tool's own, so it
 * is built before the app binds the controls of every tool, and its words are translated with the rest of the markup.
 */
export function mountPassThroughCard(): void {
  // How long the Pass-through has been on. The app sets it with the timers of the tools.
  const timer = sessionTimer();
  timer.dataset.toolTimer = "proxy";
  const passThrough = card({
    id: "proxy-passthrough",
    className: "proxy-card",
    link: { id: "proxy-passthrough-open", "aria-haspopup": "dialog", "aria-expanded": "false", "aria-controls": "proxy-modal" },
    icon: icon("server"),
    name: messages.en.proxyPassThrough,
    afterName: h("span", { class: "tip option-info proxy-built-in", tabindex: "0", role: "img", "data-tip-text": "proxyPassThroughBuiltIn" },
      h("i", { "data-lucide": "lock-keyhole", "aria-hidden": "true" })),
    middle: [
      h("span", { class: "proxy-card-line" },
        h("span", { class: "proxy-card-port", id: "proxy-passthrough-use" }),
        h("span", { class: "status", "data-tool-status": "proxy", "data-mode": "off", role: "status" }, "Off"),
        // What Shared internet does, in one line, because its name alone cannot say it.
        h("span", { class: "provider-card-note proxy-card-about", "data-text": "sharedInternetAbout" }, messages.en.sharedInternetAbout),
        h("span", { class: "provider-card-note", id: "proxy-passthrough-shared" })),
    ],
    quick: {
      input: h("input", { type: "checkbox", role: "switch", "data-tool-include": "proxy", disabled: true }),
      hint: "",
      label: messages.en.quickStart,
    },
    timer,
    end: [h("button", {
      class: "power catalog-power", type: "button", role: "switch", "aria-checked": "false", "data-tool-power": "proxy",
      "aria-labelledby": "proxy-passthrough-name", disabled: true,
    }, icon("power"))],
  });
  passThrough.root.id = "proxy-passthrough-card";
  passThrough.name.dataset.text = "proxyPassThrough";
  document.getElementById("proxy-server-cards")!.append(passThrough.root);
}

export function mountProxy(host: Host) {
  const element = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
  const view = document.querySelector<HTMLElement>('[data-module-view="proxy"]')!;
  const roleHost = element("proxy-role-host");
  const description = view.querySelector<HTMLElement>(".module-description")!;
  // Each tab says in one line what it is for, in the header, so no second line sits beside the tabs.
  description.removeAttribute("data-text");
  const serverPanel = element("proxy-server");
  const serverSettings = element("proxy-server-settings");
  const clientPanel = element("proxy-client");
  // The role is a saved setting: a tab asks for it, and `render` shows the panel of the saved one.
  const roles = tabset({
    id: "proxy-role", label: host.translate("proxyRole"), translate: host.translate, natural: true, className: "icon-segments",
    tabs: [
      // By intent: opening one's apps comes first, sharing with the other devices second.
      { id: "client", title: "roleClient", icon: "play", panel: clientPanel },
      { id: "server", title: "roleServer", icon: "share-2", panel: serverPanel },
    ],
    onSelect: role => {
      if (role !== settings?.role) host.update(current => ({ ...current, role: role as ProxySettings["role"] }));
    },
  });
  roleHost.append(roles.bar);
  roleHost.after(roles.panels);
  // The header of Share holds its primary action, Add a provider, and the requests, a technical log, behind an icon. The
  // status, Quick start, and power of the tool are those of the Shared internet card, named once above the cards, so the
  // header does not repeat them. Both buttons belong to Share and fade out while Open my apps shows.
  const providerAdd = h("button", { type: "button", class: "access-action provider-add", id: "provider-add", "aria-haspopup": "dialog", "aria-controls": "provider-add-window" },
    icon("plus"), h("span", {}, messages.en.providerAddButton));
  const providerAddTip = h("span", { class: "tip proxy-header-share" }, providerAdd);
  {
    const actions = view.querySelector<HTMLElement>(".module-actions")!;
    const logTipNode = element("proxy-log-tip");
    logTipNode.classList.add("proxy-header-share");
    actions.replaceChildren(providerAddTip, logTipNode);
  }
  const port = element<HTMLInputElement>("proxy-port");
  // The port is a technical choice, so it waits under Advanced. A window opened again starts folded.
  const advanced = mountDisclosure(element<HTMLButtonElement>("proxy-advanced-toggle"), element("proxy-advanced"));
  const logToggle = element<HTMLButtonElement>("proxy-log-toggle");
  const logPanel = element("proxy-log-window");
  const logTip = element("proxy-log-tip");
  const logWindowCount = element("proxy-log-window-count");
  const logClose = element<HTMLButtonElement>("proxy-log-close");
  const logCopy = element<HTMLButtonElement>("proxy-log-copy");
  const logCopyTip = element("proxy-log-copy-tip");
  let logCopied = 0;
  // One window shows the route list of the card that opened it. Each card keeps its list and moves it in.
  const routePanel = element("proxy-route-window");
  const routeTitle = element("proxy-route-title");
  const routeNote = element("proxy-route-note");
  const routeBody = element("proxy-route-body");
  const routeClose = element<HTMLButtonElement>("proxy-route-close");
  const windowTitle = element("proxy-log-title");
  const windowNote = element("proxy-window-note");
  const logList = element("proxy-log");
  const logHead = element("proxy-log-head");
  const apps = element("proxy-apps");
  /** Picks the columns of the apps from the room they have, so no row is left with one card on its own. */
  function balance(): void {
    const count = [...apps.children].filter(child => !child.hasAttribute("data-leaving")).length;
    const width = apps.clientWidth;
    if (!count || !width) return;
    const gap = 12;
    const min = 230;
    let columns = Math.max(1, Math.min(count, Math.floor((width + gap) / (min + gap))));
    while (columns > 1 && count > columns && count % columns === 1) columns--;
    apps.style.setProperty("--proxy-columns", `repeat(${columns}, minmax(0, 1fr))`);
  }
  new ResizeObserver(balance).observe(apps);
  const addButton = element<HTMLButtonElement>("proxy-add-button");
  const addForm = element<HTMLFormElement>("proxy-add-form");
  const addIconButton = element<HTMLButtonElement>("proxy-add-icon");
  const addIcons = element("proxy-add-icons");
  const addName = element<HTMLInputElement>("proxy-add-name");
  const addCommand = element<HTMLInputElement>("proxy-add-command");
  const passthroughOpen = element<HTMLButtonElement>("proxy-passthrough-open");
  const passthroughUse = element("proxy-passthrough-use");
  const streamsWrap = element("proxy-streams");
  const streamsInfo = element("proxy-streams-info");
  const streamsNote = element("proxy-streams-note");
  const streamsMore = element<HTMLButtonElement>("proxy-streams-more");
  const linksList = element("proxy-links");
  const linksNote = element("proxy-links-note");
  const streamsTotal = element("proxy-streams-total");
  const modal = element("proxy-modal");
  const modalIcon = element("proxy-modal-icon");
  const modalTitle = element("proxy-modal-title");
  const modalLock = element("proxy-modal-lock");
  const modalNote = element("proxy-modal-note");
  const modalClose = element<HTMLButtonElement>("proxy-modal-close");
  const appPanels = element("proxy-app-panels");
  // Each window is part of this view's state, so closing one goes through the function that changes that state.
  const logDialog = mountWindow(logPanel, logClose, { dismiss: () => setLogOpen(false) });
  const linksDialog = mountWindow(element("proxy-links-window"), element("proxy-links-close"));
  const routeDialog = mountWindow(routePanel, routeClose, { dismiss: () => setPicker(undefined, true) });
  const modalDialog = mountWindow(modal, modalClose, {
    dismiss: () => setModal(undefined),
    // The icon picker inside the modal closes first.
    escape: () => {
      if (addIcons.hidden) return false;
      addIcons.hidden = true;
      addIconButton.setAttribute("aria-expanded", "false");
      addIconButton.focus();
      return true;
    },
  });
  mountStatus(element("proxy-passthrough-card").querySelector<HTMLElement>("[data-tool-status]")!, "proxy");
  // The proxy's own row heads the group. Its arrow takes the place of the row's arrow to the module.
  const serverCard = document.querySelector<HTMLElement>('#home-tools [data-tool-power="proxy"]')!.closest<HTMLElement>(".home-tool")!;
  const providers = mountProviders({
    translate: host.translate,
    quickStartHint: host.quickStartHint,
    refreshIcons: host.refreshIcons,
    fail: host.fail,
    lockTip: () => host.providerLockTip?.(),
    openModal: trigger => setModal({ kind: "provider" }, trigger),
    closeModal: () => {
      if (subject?.kind === "provider") setModal(undefined);
    },
    proxyPort: () => settings?.port ?? 0,
    changed: () => renderLists(),
    sharedNote: id => sharedText(shareCounts.providers[id] ?? pairedDevices.length),
  });
  const internet = element<HTMLInputElement>("proxy-internet");
  const internetNote = element("proxy-internet-note");
  const internetTip = element("proxy-internet-tip");
  const remotePower = element<HTMLInputElement>("proxy-remote-power");
  const remotePowerNote = element("proxy-remote-power-note");
  const remotePowerTip = element("proxy-remote-power-tip");
  const passthroughShared = element("proxy-passthrough-shared");
  const emptyBanner = element("proxy-empty");
  /** The Internet access choice while it saves on each device. */
  let internetPending: boolean | undefined;

  let settings: ProxySettings | undefined;
  let running = false;
  let enabled = false;
  /** Set while this window controls another device: its address list, port, role, and commands stay with the person there. */
  let locked: string | undefined;
  /** Turns off a control of the proxy that this window may not change, or back on, and gives the reason as its tip. */
  function lock(control: HTMLElement, label?: string): void {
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
  let peers: ProxyPeer[] = [];
  let log: ProxyLogEntry[] = [];
  let logOpen = false;
  let windowTrigger: HTMLElement | undefined;
  let peersRequested = 0;
  let installs: ProxyInstalls | undefined;
  /** What the modal shows. It keeps its content while it closes, so only `modalOpen` changes then. */
  let subject: Subject | undefined;
  let modalOpen = false;
  let modalTrigger: HTMLElement | undefined;
  let editingApp: string | undefined;
  let launchedApp: string | undefined;
  let copiedApp: string | undefined;
  /** The client whose route list shows under its chip. One at a time. */
  let pickerApp: string | undefined;
  /** The line each client's route runs, as the app built it, for the route it was asked for. */
  const commandLines = new Map<string, { signature: string; line?: CommandLine; error?: Message }>();
  /** The copied lines whose key lives now, of every client. */
  let copies: ProxyCopy[] = [];
  /** The clients whose launch from before a restart of the app lost its way out. */
  let lost: LostLaunch[] = [];
  /** The client whose Reopen asks for confirmation now, and the one that reopens now. */
  let reopening: string | undefined;
  let reopenBusy: string | undefined;
  /** The connections on the Pass-through links now: never what they carry. */
  let linkStreams: LinkStreams = { limit: 512, devices: {}, hubs: {} };

  /** What a client's line depends on. Another value asks the app for the line again. */
  function lineSignature(app: ProxyApp): string {
    return JSON.stringify([app.route, app.command, app.models, providers.servers().map(server => [server.id, server.port, server.models])]);
  }

  /** Asks the app for the line of a client whose modal shows, once per route. */
  function readLine(app: ProxyApp): void {
    if (locked !== undefined) return;
    const signature = lineSignature(app);
    if (commandLines.get(app.id)?.signature === signature) return;
    commandLines.set(app.id, { signature });
    // The app builds the line from the saved clients, so it waits for the change that is saving now.
    void host.saved().then(() => desktop.previewProxyCommand(app.id)).then(line => ({ line }), error => ({ error: errorKey(error, "proxyLaunchFailed") }))
      .then(result => {
        if (commandLines.get(app.id)?.signature !== signature) return;
        commandLines.set(app.id, { signature, ...result });
        renderLists();
      });
  }

  async function readCopies(): Promise<void> {
    if (locked !== undefined) return;
    try {
      const next = await desktop.getProxyCopies();
      if (JSON.stringify(next) === JSON.stringify(copies)) return;
      copies = next;
    } catch {
      return;
    }
    renderLists();
  }
  let deletingApp: string | undefined;
  let addIcon = customIcons[0];
  const signatures: Record<string, string> = {};
  /**
   * The devices this Mac controls, what each one answered to its last check, and what each one shares of its
   * providers with this Mac, for this session. Names come from those devices, so they are only ever set as text.
   */
  let pairedDevices: RemoteDevice[] = [];
  /** How many of those devices get each service of this Mac while it is on. */
  let shareCounts: ShareCounts = { passThrough: 0, providers: {} };
  let devicesLoaded = false;
  let devicesAsked = false;
  const deviceOnline = new Map<string, boolean>();
  const sharedCache = new Map<string, SharedProviders | "failed">();
  let deviceTicker: number | undefined;
  /**
   * What each hub that controls this Mac shares with it, for this session. The hub chooses it, and its connections wait
   * here, so this Mac only reads it. Names come from those hubs, so they are only ever set as text.
   */
  let hubShares: HubShareList[] = [];
  let hubsLoaded = false;
  /** The provider servers and Pass-throughs of other devices whose power change runs, as `device server` or `device pass-through`. */
  const remotePending = new Set<string>();
  /** What the row of a provider server of another device says under it: that it still waits, or why a change failed. */
  const remoteNotes = new Map<string, string>();
  /** The full model lists of provider servers of other devices, as `device server`, read while the modal shows. */
  const remoteModels = new Map<string, ProviderModelList | "loading" | "failed">();
  /**
   * Whether the network of each device inspects encrypted traffic, as a TLS handshake through its Pass-through shows it,
   * for this session. A check runs while the Pass-through there is on and usable here.
   */
  const tlsChecks = new Map<string, PassThroughCheck | "checking">();
  /** Devices whose kept check is out of date, because their Pass-through went off or they went offline. */
  const tlsStale = new Set<string>();

  /** Runs the check of a device. The app keeps its answer, so `again` asks for a new one. */
  async function checkTls(device: string, again: boolean): Promise<void> {
    if (tlsChecks.get(device) === "checking") return;
    tlsChecks.set(device, "checking");
    const fresh = again || tlsStale.has(device);
    let check: PassThroughCheck;
    try {
      // A hub's check is kept under `hub:<id>`.
      check = device.startsWith("hub:") ? await desktop.checkHubPassThrough(device.slice("hub:".length), fresh)
        : await desktop.checkPassThrough(device, fresh);
    } catch {
      check = { hosts: [], checkedAt: 0 };
    }
    // A Pass-through that went off while the check ran keeps no answer.
    if (tlsChecks.get(device) === "checking") {
      tlsChecks.set(device, check);
      if (fresh) tlsStale.delete(device);
    }
    renderLists();
  }

  /** Forgets the check of a device, so the next one runs anew. */
  function dropTls(device: string): void {
    if (!tlsChecks.has(device)) return;
    tlsChecks.delete(device);
    tlsStale.add(device);
  }

  /** The name of who signed a certificate. It comes from the network of another device, so it is only ever set as text. */
  function issuerText(issuer: TlsIssuer): string {
    const { commonName: name, organization } = issuer;
    if (name && organization && name !== organization) return `${name}, ${organization}`;
    return name ?? organization ?? host.translate("tlsIssuerUnknown");
  }

  /** What the check of a device says: nothing yet, running, verified, inspected, or not checked. */
  function tlsView(device: string): { state: "none" | "checking" | "verified" | "inspected" | "unchecked"; text?: string } {
    const check = tlsChecks.get(device);
    if (!check) return { state: "none" };
    if (check === "checking") return { state: "checking", text: host.translate("tlsChecking") };
    const inspected = check.hosts.find(entry => entry.state === "untrustedIssuer");
    if (inspected?.state === "untrustedIssuer") {
      return { state: "inspected", text: host.translate("tlsInspected").replace("{issuer}", () => issuerText(inspected.issuer)) };
    }
    const issuers = [...new Set(check.hosts.flatMap(entry => entry.state === "verified" ? [issuerText(entry.issuer)] : []))];
    if (issuers.length > 0) return { state: "verified", text: host.translate("tlsVerified").replace("{issuer}", () => issuers.join("; ")) };
    return { state: "unchecked", text: host.translate("tlsUnchecked") };
  }

  async function readShared(id: string): Promise<void> {
    try {
      sharedCache.set(id, await desktop.remoteSharedProviders(id));
    } catch (error) {
      if (isLinkError(error)) deviceOnline.set(id, false);
      else if (!sharedCache.has(id) || sharedCache.get(id) === "failed") sharedCache.set(id, "failed");
    }
    renderLists();
  }

  /** Reads what the hubs share with this Mac. A window that controls another device never reads it. */
  async function readHubs(): Promise<void> {
    if (locked !== undefined) return;
    try {
      hubShares = await desktop.getHubShares();
      hubsLoaded = true;
    } catch {
      // The groups keep what they showed.
      return;
    }
    renderLists();
  }

  function hubOf(id: string): HubShareList | undefined {
    return hubShares.find(hub => hub.hub === id);
  }

  function hubName(id: string): string {
    return hubOf(id)?.name ?? host.translate("routeOtherDevice");
  }

  /** What a hub bridges from the device `via` of a route, while the hub says so. */
  function bridgedOf(route: { hub: string; via?: string }): BridgedShare | undefined {
    return route.via === undefined ? undefined : hubOf(route.hub)?.shares.bridged?.find(device => device.device === route.via);
  }

  /** Where a route through a hub leaves from: the hub, or the device it bridges, "Office via Studio". Names are text. */
  function hubPlace(route: { hub: string; via?: string }): string {
    if (route.via === undefined) return hubName(route.hub);
    const device = bridgedOf(route)?.name ?? host.translate("routeOtherDevice");
    return host.translate("routeViaHub").replace("{device}", () => device).replace("{hub}", () => hubName(route.hub));
  }

  /** The key a route's TLS check is kept under: its device, or `hub:<id>` for what a hub shares. */
  function tlsKeyOf(route: ClientRoute): string | undefined {
    // The hub checks only its own Pass-through, so a bridged one has no check here.
    return route.kind === "devicePlan" ? route.device : route.kind === "hubPassThrough" && !route.via ? `hub:${route.hub}` : undefined;
  }

  /** Checks one device. It reads what the device shares when it comes online, or always with `reread`. */
  async function checkDevice(id: string, reread: boolean): Promise<void> {
    const online = await desktop.checkDevice(id).catch(() => undefined);
    if (online === undefined) return;
    const was = deviceOnline.get(id);
    deviceOnline.set(id, online);
    if (online && (reread || was !== true || !sharedCache.has(id))) await readShared(id);
    else renderLists();
  }

  /**
   * Reads the paired devices and checks each one. A window that controls another device never reads them.
   * It ends when every device answered its check, and its list when it was read again.
   */
  async function refreshDevices(reread: boolean): Promise<void> {
    if (locked !== undefined) return;
    devicesAsked = true;
    const hubs = readHubs();
    const overview = await desktop.getDevices().catch(() => undefined);
    if (!overview) {
      await hubs;
      return;
    }
    pairedDevices = overview.devices;
    shareCounts = overview.shared;
    devicesLoaded = true;
    providers.render(host.providerLockTip?.());
    for (const id of [...sharedCache.keys()]) if (!pairedDevices.some(device => device.id === id)) sharedCache.delete(id);
    for (const device of pairedDevices) {
      if (device.online !== null && !deviceOnline.has(device.id)) deviceOnline.set(device.id, device.online);
    }
    renderLists();
    await Promise.all([hubs, ...pairedDevices.map(device => checkDevice(device.id, reread))]);
  }

  /** "Shared with your 3 Macs": the devices this Mac controls that get a service. Nothing while it controls none. */
  function sharedText(count: number): string {
    if (!devicesLoaded || pairedDevices.length === 0) return "";
    if (count === 0) return host.translate("sharedWithNone");
    return count === 1 ? host.translate("sharedWithOne") : host.translate("sharedWithMany").replace("{count}", String(count));
  }

  /** Changes what this Mac, as the hub, keeps back from every device it controls, then reads the devices again. */
  async function shareWithAll(change: (share: HubShare) => HubShare): Promise<void> {
    try {
      for (const device of pairedDevices) await desktop.setHubShare(device.id, change(device.share));
    } catch (error) {
      host.fail(errorKey(error, "saveFailed"));
    }
    await refreshDevices(false);
  }

  function deviceName(id: string): string {
    return pairedDevices.find(device => device.id === id)?.name ?? host.translate("routeOtherDevice");
  }

  /**
   * Turns the gateway of a provider server of another device on or off there. It needs Control on that device. The
   * device may wait for its person, whose Keychain may ask first, so after a moment the row says so. A failure says
   * why under the row, and the button comes back.
   */
  async function setRemotePower(device: string, server: SharedProviderServer): Promise<void> {
    await changeRemote(device, server.id, "providerStartFailed", () => desktop.remoteSetProviderActive(device, server.id, !server.on));
  }

  /**
   * Turns the Pass-through of another device on or off there. It needs Control on that device, and the change is a
   * security event there.
   */
  async function setRemotePassThrough(device: string, on: boolean): Promise<void> {
    await changeRemote(device, passThroughKey, "proxyStartFailed", async () => {
      await desktop.remoteSetToolActive(device, "proxy", !on);
    });
  }

  /** Runs one power change of another device. After a moment its row says that it waits, and a failure says why. */
  async function changeRemote(device: string, item: string, fallback: Message, change: () => Promise<void>): Promise<void> {
    const key = `${device} ${item}`;
    if (remotePending.has(key)) return;
    remotePending.add(key);
    remoteNotes.delete(key);
    renderLists();
    const waiting = window.setTimeout(() => {
      remoteNotes.set(key, host.translate("routePowerWaiting").replace("{device}", () => deviceName(device)));
      renderLists();
    }, waitNote);
    try {
      await change();
      window.clearTimeout(waiting);
      remoteNotes.delete(key);
    } catch (error) {
      window.clearTimeout(waiting);
      // A long wait is no sign that the device went away: it answered its checks.
      if (isLinkError(error) && error !== "sshTimeout") deviceOnline.set(device, false);
      remoteNotes.set(key, host.translate(errorKey(error, fallback)));
    }
    await readShared(device);
    remotePending.delete(key);
    renderLists();
  }

  /** Reads the full model list of a provider server of another device once while the modal shows. */
  async function readRemoteModels(device: string, server: string): Promise<void> {
    const key = `${device} ${server}`;
    if (remoteModels.has(key)) return;
    remoteModels.set(key, "loading");
    renderLists();
    try {
      remoteModels.set(key, await desktop.remoteListProviderModels(device, server));
    } catch {
      remoteModels.set(key, "failed");
    }
    renderLists();
  }

  /** Checks the devices again while a client tool's modal shows, so one that comes online offers its providers. */
  function watchDevices(on: boolean): void {
    window.clearInterval(deviceTicker);
    deviceTicker = on ? window.setInterval(() => {
      for (const device of pairedDevices) void checkDevice(device.id, false);
      void readHubs();
      void readCopies();
      // A desktop app that quit lets its Open work again.
      refreshInstalls();
    }, devicePoll) : undefined;
  }

  // While the view shows, a desktop app that quits or opens outside the app turns its Open back within a moment.
  window.setInterval(() => {
    if (!view.hidden && !document.hidden) refreshInstalls();
  }, APP_CHECK_MS);

  // A hub tells this Mac what it shares when its link comes up and on each change, so its group shows with no refresh.
  void desktop.onHubSharesChanged(() => void readHubs());

  function onlineOf(id: string): boolean | undefined {
    return deviceOnline.get(id);
  }

  /** The provider server of a device that a route names, while this Mac knows what that device shares. */
  function sharedOf(route: ClientRoute): SharedProviderServer | undefined {
    // A provider server that a hub shares with this Mac: the hub's own list says what it is.
    if (route.kind === "hubProvider") {
      const servers = route.via === undefined ? hubOf(route.hub)?.shares.providers : bridgedOf(route)?.providers;
      return servers?.find(server => server.id === route.server);
    }
    if (route.kind !== "deviceProvider") return undefined;
    const shared = sharedCache.get(route.device);
    return shared && shared !== "failed" ? shared.servers.find(server => server.id === route.server) : undefined;
  }

  function sync(region: string, state: unknown, build: () => void): void {
    const signature = JSON.stringify(state);
    if (signatures[region] === signature) return;
    signatures[region] = signature;
    build();
    host.refreshIcons();
  }

  function title(app: ProxyApp): string {
    return app.name;
  }

  function defaultCommand(app: ProxyApp): string | undefined {
    return builtInClient(app.id)?.command;
  }

  function isBuiltIn(app: ProxyApp): boolean {
    return builtInClient(app.id) !== undefined;
  }

  /** A desktop app: it opens once, cannot read a provider's address, and cannot use a copied line. */
  function isApp(app: ProxyApp): boolean {
    return builtInClient(app.id)?.app === true;
  }

  function kind(app: ProxyApp): "claude" | "codex" | "custom" {
    return builtInClient(app.id)?.tool ?? "custom";
  }

  function providerOf(app: ProxyApp): ProviderServerState | undefined {
    const { route } = app;
    return route.kind === "provider" ? providers.servers().find(server => server.id === route.server) : undefined;
  }

  /** Why a provider server of this Mac cannot answer a tool, or nothing when it can. */
  function providerOff(app: ProxyApp, server: ProviderServerState): Message | undefined {
    // A desktop app may not read the provider's address, so a provider needs a command-line tool.
    if (isApp(app)) return "providerNeedsCode";
    if (kind(app) === "claude" && !server.anthropicUrl) return "providerNoClaudeCode";
    if (kind(app) === "codex" && !server.responsesUrl) return "providerNoCodex";
    if ((providers.template(server.template)?.needsKey ?? true) && !server.hasKey) return "openNeedsKey";
  }

  /** Why a provider server of another device cannot answer a tool, or nothing when it can. */
  function sharedOff(app: ProxyApp, server: SharedProviderServer): Message | undefined {
    if (isApp(app)) return "providerNeedsCode";
    if (kind(app) === "claude" && !server.anthropic) return "providerNoClaudeCode";
    if (kind(app) === "codex" && !server.responses) return "providerNoCodex";
    if ((providers.template(server.template)?.needsKey ?? true) && !server.hasKey) return "openNeedsKey";
  }

  function command(app: ProxyApp): string {
    return app.command ?? defaultCommand(app) ?? "";
  }


  function installed(app: ProxyApp): boolean {
    switch (app.id) {
      case "claude-app": return Boolean(installs?.claudeApp);
      case "claude-code": return Boolean(installs?.claudeCode);
      case "codex-app": return Boolean(installs?.codexApp);
      case "codex-code": return Boolean(installs?.codexCode);
      default: return true;
    }
  }

  /** A desktop app that runs now. It opens once, so Open waits until it quits. A command-line tool opens many times. */
  function runningApp(app: ProxyApp): boolean {
    if (app.id === "claude-app") return Boolean(installs?.claudeAppRunning);
    if (app.id === "codex-app") return Boolean(installs?.codexAppRunning);
    return false;
  }

  /** Why a tool cannot open now. The Open button shows it as its tooltip. */
  function blocked(app: ProxyApp): Message | undefined {
    if (!installed(app)) return "proxyNotDetected";
    const { route } = app;
    // `{server}` stood for a typed Pass-through address, which no longer exists.
    if (!isBuiltIn(app) && command(app).includes("{server}")) return "proxyNamesServer";
    if (route.kind === "devicePlan") {
      // Leaving through another device uses this Mac's Control there, so only the person here does it.
      if (locked) return "localOnly";
      if (devicesLoaded && !pairedDevices.some(device => device.id === route.device)) return "routeDeviceGone";
      if (onlineOf(route.device) === false) return "deviceOfflineTip";
      const shared = sharedCache.get(route.device);
      if (shared && shared !== "failed") {
        if (!shared.control) return "passThroughNeedsControl";
        // Off means off for everyone: a Pass-through that is off there opens nothing here.
        if (!shared.passThrough) return "passThroughOffOn";
      }
      return;
    }
    if (route.kind === "hubPassThrough") {
      // Leaving through what a hub shares uses the connections that the hub opened, so only the person here does it.
      if (locked) return "localOnly";
      const hub = hubOf(route.hub);
      if (hubsLoaded && route.via !== undefined) return bridgedOf(route)?.passThrough ? undefined : "hubNotShared";
      if (hubsLoaded) {
        if (!hub?.shares.passThrough) return "hubNotShared";
        if (!hub.shares.passThroughOn) return "passThroughOffOn";
      }
      return;
    }
    if (route.kind === "hubProvider") {
      if (locked) return "localOnly";
      if (isApp(app)) return "providerNeedsCode";
      if (hubsLoaded) {
        const hub = hubOf(route.hub);
        const server = sharedOf(route);
        if (!hub || !server) return "hubNotShared";
        const off = sharedOff(app, server);
        if (off) return off;
        if (!server.on) return "providerOffOn";
      }
      return;
    }
    if (route.kind === "deviceProvider") {
      // Opening with a provider of another device spends the key of that device, so only the person here does it.
      if (locked) return "localOnly";
      if (isApp(app)) return "providerNeedsCode";
      if (devicesLoaded && !pairedDevices.some(device => device.id === route.device)) return "routeDeviceGone";
      if (onlineOf(route.device) === false) return "deviceOfflineTip";
      const shared = sharedCache.get(route.device);
      if (shared && shared !== "failed") {
        const server = sharedOf(route);
        // Control on that device lets this Mac use its servers.
        if (!server || !shared.control) return "providerNotShared";
        // Off means off for everyone: a server that is off there opens nothing here.
        return sharedOff(app, server) ?? (server.on ? undefined : "providerOffOn");
      }
      return;
    }
    if (route.kind === "provider") {
      // Opening with a provider spends this device's key, so only the person here does it.
      if (locked) return "localOnly";
      const server = providerOf(app);
      if (!server) return "providerChoose";
      const off = providerOff(app, server);
      if (off) return off;
      if (!server.on) return "providerOff";
    }
  }

  function updateApp(id: string, change: (app: ProxyApp) => ProxyApp): void {
    host.update(current => ({ ...current, apps: current.apps.map(app => app.id === id ? change(app) : app) }));
  }

  async function launch(app: ProxyApp): Promise<void> {
    // A desktop app that runs is open already, so Quick start leaves it as it is.
    if (!installed(app) || runningApp(app)) return;
    const reason = blocked(app);
    if (reason) {
      host.fail(reason === "providerOffOn" ? "providerOff" : reason === "passThroughOffOn" ? "passThroughOff" : reason);
      return;
    }
    try {
      if (["provider", "deviceProvider", "hubProvider"].includes(app.route.kind)) {
        await desktop.launchWithProvider(app.id, app.models.model || null);
      } else {
        await desktop.launchProxyApp(app.id);
      }
      launchedApp = app.id;
      window.setTimeout(() => {
        if (launchedApp === app.id) launchedApp = undefined;
        renderLists();
        // A desktop app that opened runs now, so its Open waits.
        if (isApp(app)) refreshInstalls();
      }, 1400);
    } catch (error) {
      host.fail(errorKey(error, "proxyLaunchFailed"));
    }
    renderLists();
  }

  /** A client tool has a card in the grid and a panel in the modal. Both keep their elements across updates. */
  type Row = { root: HTMLElement; panel: HTMLElement; update(app: ProxyApp): void };
  type Rows = Map<string, { signature: string; row: Row }>;
  const clientRows: Rows = new Map();
  /** `note` is a line under the option, such as a wait for another device. */
  type RouteState = {
    title: string; hint: string; checked: boolean; disabled: boolean; tip?: string; warning?: boolean; note?: string;
  };
  type RouteRow = { root: HTMLElement; update(state: RouteState): void };
  let routeGroups = 0;

  function quickInput(app: ProxyApp): HTMLInputElement {
    return h("input", {
      type: "checkbox", role: "switch", "data-quick-start": true, "data-action": "quick", "data-app": app.id,
      "aria-label": `${host.translate("quickStart")} ${title(app)}`,
    });
  }

  function quickSwitch(app: ProxyApp): { root: HTMLElement; input: HTMLInputElement } {
    const input = quickInput(app);
    return { input, root: h("label", { class: "switch", "data-quick-start-hint": host.quickStartHint() }, input, h("span", { "aria-hidden": "true" })) };
  }

  /**
   * The wrapper carries the tooltip, because a disabled button receives no pointer events. A desktop app whose port was
   * taken after a restart gets Reopen, which asks first in the same place: `question` puts the question beside it.
   */
  function openButton(app: ProxyApp, compact: boolean, question = false) {
    const button = h("button", {
      type: "button", class: compact ? "round-action" : "open-button", "data-action": "open", "data-app": app.id,
    }, icon("play"), !compact && h("span", {}, host.translate("open")));
    const label = button.querySelector("span");
    const tip = h("span", { class: "tip" }, button);
    const asking = h("span", { class: "setting-note" });
    const confirm = h("span", { class: "proxy-app-links proxy-delete-confirm proxy-reopen-confirm", hidden: true },
      question && asking,
      tipButton("confirm-reopen", app, "rotate-ccw", "reopenConfirm", "danger"), tipButton("cancel-reopen", app, "x", "cancel"));
    const root = h("span", { class: "proxy-open-slot" }, tip, confirm);
    return {
      root,
      button,
      update(current: ProxyApp): void {
        const blockedBy = blocked(current);
        // A desktop app that kept running through a restart but lost its port moves only by Reopen.
        const reopen = lostOf(current)?.reopen === true;
        const confirming = reopen && reopening === current.id;
        tip.hidden = confirming;
        confirm.hidden = !confirming;
        if (confirming) {
          const text = host.translate("reopenQuestion").replace("{tool}", () => title(current));
          if (asking.textContent !== text) asking.textContent = text;
        }
        button.dataset.action = reopen ? "reopen" : "open";
        // An app that is open already says so on the button, so it never looks like one that is missing.
        const running = blockedBy === undefined && !reopen && runningApp(current);
        const reason = blockedBy ?? (running ? "clientAppRunning" : undefined);
        button.disabled = reason !== undefined || reopenBusy === current.id;
        button.toggleAttribute("data-running", running);
        const word = host.translate(reopen ? "reopen" : running ? "openRunning" : "open");
        if (label && label.textContent !== word) label.textContent = word;
        button.setAttribute("aria-label", `${host.translate(reopen ? "reopen" : "open")} ${title(current)}`);
        // Through a device whose network inspects encrypted traffic, Open still works, and its tip warns first.
        const tlsKey = tlsKeyOf(current.route);
        const inspected = !reason && tlsKey ? tlsView(tlsKey) : undefined;
        if (reason) {
          root.dataset.tip = reasonText(current, reason);
          button.setAttribute("aria-description", reasonText(current, reason));
        } else if (inspected?.state === "inspected") {
          root.dataset.tip = inspected.text!;
          button.setAttribute("aria-description", inspected.text!);
        } else {
          delete root.dataset.tip;
          button.removeAttribute("aria-description");
        }
        const shape = reopen ? "rotate-ccw" : running ? "circle-check" : launchedApp === current.id ? "check" : "play";
        if (setIcon(button, shape)) host.refreshIcons();
      },
    };
  }

  /** The words of a reason, with the name of the device of the route in it. */
  function reasonText(app: ProxyApp, reason: Message): string {
    const { route } = app;
    const text = host.translate(reason);
    if (route.kind === "hubProvider" || route.kind === "hubPassThrough") return text.replace("{device}", () => hubPlace(route));
    return route.kind === "deviceProvider" || route.kind === "devicePlan" ? text.replace("{device}", () => deviceName(route.device)) : text;
  }

  /** A status line with the computer and the server of the client's route in it. */
  function fill(app: ProxyApp, text: string): string {
    const { route } = app;
    const place = route.kind === "hubProvider" || route.kind === "hubPassThrough" ? hubPlace(route)
      : route.kind === "deviceProvider" || route.kind === "devicePlan" ? deviceName(route.device) : "";
    const server = route.kind === "provider" ? providerOf(app)?.name : sharedOf(route)?.name;
    return text.replace("{device}", () => place).replace("{server}", () => server ?? host.translate("providerChoose"));
  }

  /** Swaps a button's icon only when it changes, so a steady state keeps its element. */
  function setIcon(button: HTMLElement, name: string): boolean {
    if ((button.dataset.icon ?? "play") === name) return false;
    button.dataset.icon = name;
    button.firstElementChild!.replaceWith(icon(name));
    return true;
  }

  function tipButton(action: string, app: ProxyApp, name: string, label: Message, variant = ""): HTMLButtonElement {
    return h("button", {
      type: "button", class: `icon-button tip ${variant}`.trim(), "data-action": action, "data-app": app.id,
      "data-tip": host.translate(label), "aria-label": host.translate(label),
    }, icon(name));
  }

  /** The name of a device whose link this Mac holds, as the paired list or the Pass-through knows it. */
  function linkName(id: string): string {
    if (pairedDevices.some(device => device.id === id)) return deviceName(id);
    return peers.find(peer => peer.address === id)?.name ?? deviceName(id);
  }

  /**
   * How many paired devices use the Pass-through of this Mac now, and how many connections their links carry. The card
   * has room for one of them: the connections while there are any, the devices otherwise, and both in its tip. A link
   * near its limit turns the line amber and says which device. The modal lists the busiest links.
   */
  function renderConnected(): void {
    const count = running ? peers.filter(peer => peer.device && peer.connections > 0).length : 0;
    const links = running ? Object.entries(linkStreams.devices).sort((a, b) => b[1] - a[1]) : [];
    const total = links.reduce((sum, [, streams]) => sum + streams, 0);
    const connected = count > 0 ? host.translate("proxyConnectedShort").replace("{count}", String(count)) : "";
    const inUse = total > 0 ? countText("proxyInUse", total) : "";
    const short = inUse || connected;
    if (passthroughUse.textContent !== short) passthroughUse.textContent = short;
    const [busiest] = links;
    const near = busiest !== undefined && busiest[1] >= linkStreams.limit * nearShare;
    passthroughUse.toggleAttribute("data-warning", near);
    const tip = [[connected, inUse].filter(Boolean).join(" · "), near ? countText(busiest[1] >= linkStreams.limit ? "proxyFullTip" : "proxyInUseTip", busiest[1], linkName(busiest[0])) : ""]
      .filter(Boolean).join(". ");
    passthroughUse.classList.toggle("tip", tip !== "");
    if (tip) {
      passthroughUse.dataset.tip = tip;
      passthroughUse.tabIndex = 0;
    } else {
      delete passthroughUse.dataset.tip;
      passthroughUse.removeAttribute("tabindex");
    }
    setCollapse(streamsWrap, running);
    // Three devices fit in the row. The rest are behind a count that opens every device in its own window.
    const shown = links.slice(0, 3).map(([id, streams]) => `${linkName(id)}: ${streams}`);
    const rest = links.length - shown.length;
    const note = links.length === 0 ? host.translate("linkStreamsNone") : shown.join(" · ");
    if (streamsNote.textContent !== note) streamsNote.textContent = note;
    streamsNote.toggleAttribute("data-warning", near);
    streamsMore.hidden = rest <= 0;
    if (rest > 0) streamsMore.textContent = countText("linkStreamsMore", rest);
    const everyLink = links.map(([id, streams]) => [linkName(id), streams] as const);
    const key = JSON.stringify(everyLink);
    if (linksList.dataset.key !== key) {
      linksList.dataset.key = key;
      linksList.replaceChildren(...everyLink.map(([name, streams]) =>
        h("li", { class: "proxy-log-entry" }, h("span", { class: "proxy-log-target" }, name), h("span", {}, String(streams)))));
    }
    linksNote.textContent = countText("linkStreamsTip", total);
    if (rest <= 0) linksDialog.close(false);
    const value = String(total);
    if (streamsTotal.textContent !== value) streamsTotal.textContent = value;
    streamsInfo.dataset.tip = countText("linkStreamsTip", total);
    streamsInfo.setAttribute("aria-label", streamsInfo.dataset.tip);
  }

  function logItem(row: LogRow): HTMLElement {
    const language = document.documentElement.lang;
    if (row.kind === "provider") {
      // A provider request shows where it went and how big it was, never what it said.
      const { entry } = row;
      const ok = entry.status > 0 && entry.status < 400;
      const server = providers.servers().find(candidate => candidate.id === entry.server)?.name ?? entry.server;
      return h("li", { class: "proxy-log-entry", "data-outcome": ok ? "ok" : "error" },
        h("time", {}, formatMoment(entry.time, language)),
        h("span", { class: "proxy-log-target" }, server),
        h("span", { class: "proxy-log-target" }, formatBytes(entry.bytesIn + entry.bytesOut, language)),
        h("span", { class: "proxy-log-outcome" },
          ok ? host.translate("logAnswered") : host.translate("logStatus").replace("{status}", String(entry.status))));
    }
    const { entry } = row;
    // A connection that could not get through another device says why, in plain words and its code.
    const why = entry.reason ? `${host.translate(reasonWords(entry.reason))} (${entry.reason})` : undefined;
    return h("li", { class: "proxy-log-entry", "data-outcome": entry.outcome },
      h("time", {}, formatMoment(entry.time, language)),
      h("span", {}, entry.peer),
      h("span", { class: "proxy-log-target" }, entry.target || "—"),
      why
        ? h("span", { class: "proxy-log-outcome tip", tabindex: "0", "data-tip": why, "aria-label": `${host.translate(logOutcomes[entry.outcome])}. ${why}` },
          host.translate(logOutcomes[entry.outcome]))
        : h("span", { class: "proxy-log-outcome" }, host.translate(logOutcomes[entry.outcome])));
  }

  /** A note when connections of an app through another device keep failing, or nothing. */
  function troubleText(app: ProxyApp): string | undefined {
    if (app.route.kind !== "devicePlan" && app.route.kind !== "hubPassThrough") return;
    const since = Date.now() / 1000 - troubleWindow;
    const failed = log.filter(entry => entry.reason && entry.peer === app.name && entry.time >= since);
    if (failed.length < troubleCount) return;
    return host.translate("passThroughTrouble")
      .replace("{tool}", () => title(app))
      .replace("{count}", String(failed.length))
      .replace("{reason}", () => host.translate(reasonWords(failed[0].reason!)).toLowerCase())
      .replace("{device}", () => fill(app, "{device}"));
  }

  /** The launch of a client from before a restart that could not come back, while its process runs. */
  function lostOf(app: ProxyApp): LostLaunch | undefined {
    return lost.find(entry => entry.client === app.id);
  }

  /** The connections in use now on the link that a client's hub route takes, or nothing for any other route. */
  function hubStreams(app: ProxyApp): number | undefined {
    // The count is of the hub's own Pass-through link.
    return app.route.kind === "hubPassThrough" && !app.route.via ? linkStreams.hubs[app.route.hub] ?? 0 : undefined;
  }

  /** Words with a count and the limit of a link in them. */
  function countText(key: Message, count: number, device = ""): string {
    return host.translate(key).split("{count}").join(String(count)).split("{limit}").join(String(linkStreams.limit))
      .replace("{device}", () => device);
  }

  /** A status line about the link of a hub route near or at its limit, or nothing. */
  function streamsStatus(app: ProxyApp): { text: string; warning: boolean; tip?: string } | undefined {
    const count = hubStreams(app);
    if (count === undefined) return;
    const since = Date.now() / 1000 - troubleWindow;
    const refused = log.some(entry => entry.reason === "hubStreamsFull" && entry.peer === app.name && entry.time >= since);
    if (count >= linkStreams.limit || refused) {
      return { text: countText("streamsFull", linkStreams.limit), warning: true, tip: host.translate("hubStreamsFull") };
    }
    if (count >= linkStreams.limit * nearShare) {
      return { text: countText("streamsNear", count), warning: true, tip: countText("streamsNearTip", count, fill(app, "{device}")) };
    }
  }

  /** The requests of the Pass-through and of the provider servers, newest first. */
  function logRows(): LogRow[] {
    return [
      ...log.map((entry): LogRow => ({ kind: "proxy", entry })),
      ...providers.log().map((entry): LogRow => ({ kind: "provider", entry })),
    ].sort((a, b) => b.entry.time - a.entry.time);
  }

  /** The Pass-through, a provider server, or the proxy of a desktop app's launch runs, so requests can arrive. */
  function serving(): boolean {
    return running || providers.anyOn() || log.length > 0;
  }

  /**
   * The list of the window as plain text, one request to a line: when, who, where, and how it ended. It holds what the
   * window shows and nothing else, for pasting somewhere to look at it.
   */
  function logText(): string {
    return logRows().map(row => {
      const when = new Date(row.entry.time * 1000).toISOString();
      if (row.kind === "provider") {
        const { entry } = row;
        return [when, entry.server, `${entry.bytesIn + entry.bytesOut} B`, String(entry.status)].join("\t");
      }
      const { entry } = row;
      return [when, entry.peer, entry.target || "-", entry.outcome, entry.reason ?? ""].join("\t").trimEnd();
    }).join("\n");
  }

  /** The window over the view lists the requests, which a row cannot hold. */
  function renderWindow(): void {
    const rows = logRows();
    const count = !serving() ? "" : host.translate(rows.length === 1 ? "proxyLogCountOne" : "proxyLogCount").replace("{count}", String(rows.length));
    // The button names the requests; its tip adds how many there are.
    const words = host.translate("proxyLogShow");
    logTip.dataset.tip = locked ?? (count ? `${words} · ${count}` : words);
    logToggle.disabled = locked !== undefined;
    if (!logOpen) return;
    windowTitle.textContent = host.translate("proxyLog");
    logWindowCount.textContent = count;
    const copyWord = host.translate(performance.now() - logCopied < 1800 ? "proxyLogCopied" : "proxyLogCopy");
    logCopyTip.dataset.tip = copyWord;
    logCopy.setAttribute("aria-label", copyWord);
    logCopy.disabled = rows.length === 0;
    windowNote.textContent = host.translate("proxyLogNote");
    windowNote.hidden = false;
    logHead.hidden = rows.length === 0;
    sync("window", [serving(), rows, host.translate("logOk")], () => {
      logList.dataset.mode = "log";
      if (rows.length === 0) {
        logList.replaceChildren(h("li", { class: "setting-note" }, host.translate(serving() ? "proxyLogEmpty" : "proxyLogOff")));
        return;
      }
      logList.replaceChildren(...rows.map(logItem));
    });
  }

  function withClass(node: HTMLElement, name: string): HTMLElement {
    node.classList.add(name);
    return node;
  }

  /**
   * The options of one computer under a heading with its icon and an online dot. Paired devices will use it too:
   * an offline group dims its options and says they are not available.
   */
  function routeGroup(iconName: string, place: string) {
    const name = h("span", { class: "route-name", id: `proxy-route-group-${place}-${++routeGroups}` });
    const dot = h("span", { class: "route-dot", "aria-hidden": "true" });
    const options = h("div", { class: "route-options" });
    const heading = h("div", { class: "route-heading tip" }, icon(iconName), dot, name);
    // A long device name ends in an ellipsis, and the tip then shows the whole heading.
    heading.addEventListener("pointerenter", () => {
      if (name.scrollWidth > name.clientWidth) heading.dataset.tip = name.textContent ?? "";
      else delete heading.dataset.tip;
    });
    const root = h("div", { class: "route-group", role: "group", "data-place": place, "aria-labelledby": name.id },
      heading, options);
    return {
      root,
      options,
      /**
       * `online` is unknown while a check runs, and `sayOnline: false` keeps it to the dot, as for this Mac.
       * `available: false` turns the options off, as for an offline device.
       */
      set({ title, online, sayOnline = true, available = true }: {
        title: string; online?: boolean; sayOnline?: boolean; available?: boolean;
      }): void {
        name.textContent = online === undefined || !sayOnline ? title
          : `${title} · ${host.translate(online ? "routeOnline" : "routeOffline")}`;
        if (online === undefined) delete dot.dataset.online;
        else dot.dataset.online = String(online);
        root.toggleAttribute("data-unavailable", !available);
      },
    };
  }

  /** One radio of the route list: its mark, a bold title, and a gray hint at the end. */
  function routeOption(app: ProxyApp, key: string, mark: HTMLElement, power?: HTMLElement): RouteRow {
    const input = h("input", { type: "radio", name: `proxy-route-${app.id}`, value: key, "data-action": "route", "data-app": app.id });
    const title = h("strong", { class: "route-title" });
    const hint = h("span", { class: "setting-note route-hint" });
    const label = h("label", { class: "route-option" }, input, withClass(mark, "route-mark"), title, hint);
    const rowNote = h("p", { class: "setting-note route-row-note", role: "status" });
    const rowNoteWrap = collapse(rowNote).root;
    const root = h("div", { class: "route-item" }, h("div", { class: "route-line" }, label, power), rowNoteWrap);
    return {
      root,
      update({ title: text, hint: note, checked, disabled, tip, warning = false, note: rowText }) {
        title.textContent = text;
        flowText(hint, note);
        hint.toggleAttribute("data-warning", warning);
        input.checked = checked;
        input.disabled = disabled;
        input.setAttribute("aria-description", note);
        label.toggleAttribute("data-disabled", disabled && !checked);
        label.classList.toggle("reason", tip !== undefined);
        if (tip) label.dataset.tip = tip;
        else delete label.dataset.tip;
        // The line keeps its last text while it closes.
        if (rowText) rowNote.textContent = rowText;
        setCollapse(rowNoteWrap, rowText !== undefined);
      },
    };
  }

  /** What a device route says when no option shows it, or nothing while it shows or this Mac still asks. */
  function deviceRouteUnseen(route: Extract<ClientRoute, { kind: "deviceProvider" | "devicePlan" }>): Message | undefined {
    if (locked !== undefined) return route.kind === "devicePlan" ? "routeDevicePlanHidden" : "routeDeviceHidden";
    if (devicesLoaded && !pairedDevices.some(device => device.id === route.device)) return "routeDeviceGone";
    const cached = sharedCache.get(route.device);
    if (route.kind === "deviceProvider" && cached && cached !== "failed" && !sharedOf(route)) return "providerNotShared";
  }

  /** What a route through a hub says when no option shows it, or nothing while it shows or this Mac still asks. */
  function hubRouteUnseen(route: Extract<ClientRoute, { kind: "hubProvider" | "hubPassThrough" }>): Message | undefined {
    if (locked !== undefined) return route.kind === "hubProvider" ? "routeDeviceHidden" : "routeDevicePlanHidden";
    if (!hubsLoaded) return;
    const hub = hubOf(route.hub);
    if (route.kind === "hubPassThrough" && route.via !== undefined) return bridgedOf(route)?.passThrough ? undefined : "routeHubGone";
    if (route.kind === "hubPassThrough") return !hub?.shares.passThrough ? "routeHubGone" : hub.shares.passThroughOn ? undefined : "passThroughOffOn";
    const server = sharedOf(route);
    return !server ? "routeHubGone" : server.on ? undefined : "providerOffOn";
  }

  /** The power button of a provider server in the route list. The wrapper holds its tip, which says why it is off. */
  function routePower() {
    // While a change runs, a spinner takes the place of the power mark.
    const button = h("button", { type: "button", class: "power route-power", role: "switch", "aria-checked": "false" },
      icon("power"), icon("loader-circle"));
    const root = h("span", { class: "tip route-power-tip" }, button);
    return {
      root,
      button,
      set({ on, busy, disabled, label, tip }: { on: boolean; busy: boolean; disabled: boolean; label: string; tip?: string }): void {
        button.setAttribute("aria-checked", String(on));
        button.setAttribute("aria-busy", String(busy));
        button.disabled = disabled;
        button.setAttribute("aria-label", label);
        root.dataset.tip = tip ?? label;
      },
    };
  }

  function clientRow(app: ProxyApp): Row {
    const custom = defaultCommand(app) === undefined;
    const t = host.translate;
    const toolKind = kind(app);
    const cardQuick = { input: quickInput(app) };
    const quick = quickSwitch(app);
    const cardOpen = openButton(app, false);
    const open = openButton(app, false, true);
    // On a hub route, how many connections its link carries now, of how many it can.
    const streamsValue = h("span", { class: "proxy-streams-value" });
    const streamsRow = h("div", { class: "collapse", inert: true }, h("div", {},
      h("div", { class: "setting-row" }, icon("activity"),
        h("span", { class: "route-head-title" }, h("span", { class: "setting-label" }, t("linkStreams")), infoTip("")),
        streamsValue)));
    // The card and the modal each copy the line the route runs. The wrapper holds the tip of a disabled button.
    const copyButton = () => {
      const button = h("button", {
        type: "button", class: "icon-button", "data-action": "copy", "data-app": app.id, "aria-label": t("copyCommand"),
      }, icon("copy"));
      return { button, root: h("span", { class: "tip" }, button) };
    };
    const copy = copyButton();
    const cardCopy = copyButton();
    const code = h("code");
    const field = h("input", {
      class: "field proxy-command-field", type: "text", "data-command": app.id, hidden: true,
      "aria-label": t("proxyCommand"), autocomplete: "off", spellcheck: "false",
    });
    // A built-in tool is copy only: its line is the one its route runs.
    const edit = custom && tipButton("edit", app, "pencil", "edit");
    const remove = custom && tipButton("delete", app, "trash-2", "remove", "danger");
    const viewLinks = h("span", { class: "proxy-app-links" }, copy.root, edit, remove);
    // A copied line with a key of its own is listed under the command while it lives: when, the line with its key
    // masked, and Revoke, like an API key.
    const copyList = h("ul", { class: "copy-list", "aria-label": t("copiedLines") });
    const copyBlock = h("div", { class: "collapse copy-block", inert: true }, h("div", {}, copyList));
    const editLinks = h("span", { class: "proxy-app-links", hidden: true },
      tipButton("save", app, "check", "save", "confirm"), tipButton("cancel", app, "x", "cancel"));
    // Deleting asks first, in the same place, because it cannot be undone.
    const confirmLinks = h("span", { class: "proxy-app-links proxy-delete-confirm", hidden: true },
      h("span", { class: "setting-note" }, t("proxyDeleteConfirm")),
      tipButton("confirm-delete", app, "trash-2", "remove", "danger"), tipButton("cancel", app, "x", "cancel"));
    const hint = h("p", { class: "setting-note proxy-command-hint", hidden: true }, t("proxyCommandHint"));

    // Where it goes: a chip on the card opens the list of every server, grouped by the computer it leaves from.
    const chipDot = h("span", { class: "route-chip-dot", "aria-hidden": "true" });
    const chipText = h("span", { class: "route-chip-text" });
    const chip = h("button", {
      type: "button", class: "route-chip", "data-action": "pick", "data-app": app.id, "aria-haspopup": "dialog",
      "aria-expanded": "false", "aria-controls": "proxy-route-window",
    }, chipDot, chipText, icon("chevron-down"));
    const chipTip = h("span", { class: "tip route-chip-tip" }, chip);
    const planRow = routeOption(app, "plan", appIcon(app));
    const here = routeGroup("laptop", "here");
    const hereWrap = collapse(here.root).root;
    const providerRows = new Map<string, { signature: string; row: PowerRow }>();
    // Each device this Mac controls heads its own group: its Pass-through, then its provider servers.
    const deviceBox = h("div", { class: "route-devices" });
    type DeviceGroup = {
      signature: string; group: ReturnType<typeof routeGroup>; none: HTMLElement; noneWrap: HTMLElement;
      plan: PassThroughRow; rows: Map<string, { signature: string; row: PowerRow }>;
    };
    const deviceGroups = new Map<string, DeviceGroup>();
    // Each hub that shares with this Mac heads a group of its own, under the devices. It has no power button: only the hub changes it.
    const hubBox = h("div", { class: "route-devices" });
    type HubGroup = {
      group: ReturnType<typeof routeGroup>; plan?: PassThroughRow; rows: Map<string, { signature: string; row: RouteRow }>;
      none: HTMLElement; noneWrap: HTMLElement;
    };
    const hubGroups = new Map<string, HubGroup>();
    const routeList = h("div", { class: "route-list", role: "radiogroup", "aria-labelledby": `proxy-app-${app.id}-name` },
      planRow.root, hereWrap, deviceBox, hubBox);
    const chipWrap = h("div", { class: "route-chip-wrap" }, chipTip);

    // The models of the chosen provider server, in the modal: they come from that server unless the user picks others.
    const pickers = clientModels[toolKind].map(([field, label, fallback]) => ({
      field, label, fallback,
      picker: new ModelPicker(t, value => updateApp(app.id, current => ({ ...current, models: { ...current.models, [field]: value } }))),
    }));
    const variables = toolKind === "custom" && h("div", { class: "client-variables" },
      h("span", { class: "setting-label" }, t("variablesTitle")),
      h("ul", {}, ...commandVariables.map(name => h("li", {}, h("code", {}, name)))),
      h("p", { class: "setting-note" }, t("variablesNote")));
    const modelsWrap = h("div", { class: "collapse", inert: true }, h("div", {},
      h("div", { class: "setting-row route-models-row" }, icon("layers"),
        h("div", { class: "route-models" },
          h("span", { class: "setting-label route-models-title" }, t("routeModels")),
          h("div", { class: "route-models-lines" }, ...pickers.map(({ label, picker }) => h("div", { class: "client-line" },
            h("span", { class: "provider-model-label" }, t(label)), picker.root))),
          variables))));

    /** The models of the server a route names, its template, and the lists it answered, while it is on. */
    function modelSource(route: ClientRoute): {
      models: ProviderModels; template: string; listed?: { anthropic: string[]; responses: string[] }; loading?: string; note?: string;
    } | undefined {
      if (route.kind === "provider") {
        const server = providers.servers().find(entry => entry.id === route.server);
        return server?.on ? { models: server.models, template: server.template, listed: providers.models(server.id) } : undefined;
      }
      if (route.kind === "hubProvider") {
        const server = sharedOf(route);
        return server?.on && server.models ? { models: server.models, template: server.template } : undefined;
      }
      if (route.kind !== "deviceProvider") return undefined;
      // Its full list comes from that device, which asks its provider with its own key there.
      const server = sharedOf(route);
      if (!server?.on || !server.models) return undefined;
      const list = remoteModels.get(`${route.device} ${server.id}`);
      return {
        models: server.models, template: server.template,
        listed: typeof list === "object" ? list : undefined,
        loading: list === "loading" ? t("modelLoading").replace("{device}", () => deviceName(route.device)) : undefined,
        note: list === "failed" ? t("modelListFailed") : undefined,
      };
    }

    function renderModels(current: ProxyApp, isOpen: boolean): void {
      const { route } = current;
      if (isOpen && route.kind === "deviceProvider" && !blocked(current) && locked === undefined) void readRemoteModels(route.device, route.server);
      const latest = modelSource(route);
      setCollapse(modelsWrap, latest !== undefined);
      if (!latest) return;
      // Claude Code takes the provider's Anthropic ids, Codex its Responses ids, and a command of its own both.
      const { listed, models: own } = latest;
      const recommended = providers.recommended(latest.template);
      const side = toolKind === "claude" ? ["anthropic"] as const : toolKind === "codex" ? ["responses"] as const
        : ["anthropic", "responses"] as const;
      const serverModels = toolKind === "codex" ? [own.codex, own.codexReview ?? "", own.codexSubagent ?? ""]
        : toolKind === "claude" ? [own.opus, own.sonnet, own.haiku]
          : [own.opus, own.sonnet, own.haiku, own.codex];
      for (const { field, label, fallback, picker } of pickers) {
        const set = own[fallback] ?? "";
        picker.set({
          label: t(label),
          recommended: [...serverModels, ...side.flatMap(name => recommended[name])],
          options: listed ? side.flatMap(name => listed[name]) : [],
          value: current.models[field],
          empty: set ? t("modelServer").replace("{model}", set) : t("modelServerNone"),
          disabled: locked !== undefined,
          loading: latest.loading,
          note: latest.note,
        });
      }
    }

    type PowerRow = RouteRow & { power: ReturnType<typeof routePower> };
    type PassThroughRow = PowerRow & { setTls(view: ReturnType<typeof tlsView>): void };

    /** A provider server of this Mac, with the power of its gateway. */
    function providerRow(server: ProviderServerState): PowerRow {
      const power = routePower();
      power.button.addEventListener("click", () => providers.toggle(server.id));
      return { ...routeOption(app, routeKey({ kind: "provider", server: server.id }), anyIcon(server.icon), power.root), power };
    }

    /** A provider server of another device, with the power of its gateway there. Its key stays there. */
    function sharedRow(device: string, server: SharedProviderServer): PowerRow {
      const route: ClientRoute = { kind: "deviceProvider", device, server: server.id };
      const power = routePower();
      power.button.addEventListener("click", () => {
        const latest = sharedOf(route);
        if (latest) void setRemotePower(device, latest);
      });
      return { ...routeOption(app, routeKey(route), anyIcon(server.icon), power.root), power };
    }

    /** The Pass-through of another device, with the power of that Pass-through there. */
    function passThroughRow(device: string, hub = false): PassThroughRow {
      const power = routePower();
      power.button.addEventListener("click", () => {
        const shared = sharedCache.get(device);
        if (shared && shared !== "failed") void setRemotePassThrough(device, shared.passThrough);
      });
      // The check of a hub's Pass-through is kept under `hub:<id>`.
      const checkKey = hub ? `hub:${device}` : device;
      // Whether the network there inspects encrypted traffic: a quiet mark, and Test again when it does or is unknown.
      const tls = h("span", { class: "route-tls tip", role: "img", "data-state": "none" },
        icon("loader-circle"), icon("shield-check"), icon("triangle-alert"), icon("circle-help"));
      const again = h("button", { type: "button", class: "icon-button route-tls-again", "aria-label": t("tlsTestAgain") }, icon("rotate-ccw"));
      again.addEventListener("click", () => void checkTls(checkKey, true));
      // Only the hub turns what it shares on or off, so its option has no power button.
      const end = h("span", { class: "route-end" }, tls, h("span", { class: "tip route-tls-again-tip", "data-tip": t("tlsTestAgain") }, again), ...hub ? [] : [power.root]);
      // The mark of the Pass-through server, as its card shows it, not the mark of the tool.
      const row = routeOption(app, routeKey(hub ? { kind: "hubPassThrough", hub: device } : { kind: "devicePlan", device }), icon("server"), end);
      return {
        ...row, power,
        setTls({ state, text }: ReturnType<typeof tlsView>): void {
          tls.dataset.state = state;
          end.dataset.tls = state;
          if (text) {
            tls.dataset.tip = text;
            tls.setAttribute("aria-label", text);
            tls.tabIndex = 0;
          } else {
            delete tls.dataset.tip;
            tls.removeAttribute("aria-label");
            tls.tabIndex = -1;
          }
          tls.setAttribute("aria-hidden", String(!text));
          const offered = state === "inspected" || state === "unchecked";
          again.disabled = !offered;
          again.tabIndex = offered ? 0 : -1;
        },
      };
    }

    /** The words of a power button: what a press does, with the name of the server. */
    function powerLabel(on: boolean, name: string): string {
      return t(on ? "routePowerOff" : "routePowerOn").replace("{name}", () => name);
    }

    /** Keeps each device group and each of its options in place, so a new one opens and a removed one closes. */
    function renderDeviceGroups(current: ProxyApp, selected: string, off: boolean): void {
      const list = locked === undefined ? pairedDevices : [];
      const first = deviceGroups.size === 0;
      let built = false;
      for (const device of list) {
        const signature = JSON.stringify([device.kind]);
        let entry = deviceGroups.get(device.id);
        if (entry?.signature !== signature) {
          const group = routeGroup(deviceIcons[device.kind] ?? "monitor", "device");
          const none = h("p", { class: "setting-note route-empty" });
          const noneWrap = collapse(none).root;
          const plan = passThroughRow(device.id);
          group.options.append(plan.root, noneWrap);
          if (entry) entry.group.root.replaceWith(group.root);
          else if (!first) enter(group.root);
          entry = { signature, group, none, noneWrap, plan, rows: new Map() };
          deviceGroups.set(device.id, entry);
          built = true;
        }
        const online = onlineOf(device.id);
        const cached = sharedCache.get(device.id);
        const servers = cached && cached !== "failed" ? cached.servers : [];
        // Choosing an option here sends the traffic out from that Mac, over SSH that this Mac opens.
        entry.group.set({ title: t("routeDeviceGroup").replace("{device}", () => device.name), online, available: online !== false });
        for (const server of servers) {
          const rowSignature = JSON.stringify([server.name, server.icon]);
          const known = entry.rows.get(server.id);
          if (known?.signature === rowSignature) continue;
          const row = sharedRow(device.id, server);
          if (known) known.row.root.replaceWith(row.root);
          else if (entry.rows.size > 0 || !first) enter(row.root);
          entry.rows.set(server.id, { signature: rowSignature, row });
          built = true;
        }
        for (const [id, known] of entry.rows) {
          if (servers.some(server => server.id === id)) continue;
          leave(known.row.root);
          entry.rows.delete(id);
        }
        // The Pass-through comes first, then the servers in their order.
        let previous: Element = entry.plan.root;
        for (const server of servers) {
          const root = entry.rows.get(server.id)!.row.root;
          if (previous.nextElementSibling !== root) previous.after(root);
          previous = root;
        }
        // Control on that device lets this Mac use its Pass-through and its servers. Without it they show, dimmed.
        const control = cached && cached !== "failed" ? cached.control : false;
        // The person there may keep turning them on and off to themselves. Then no power button shows here.
        const remotePower = cached && cached !== "failed" ? cached.remotePower !== false : false;
        const needsControl = t("routeNeedsControl").replace("{device}", () => device.name);
        const offThere = (key: Message) => t(key).replace("{device}", () => device.name);
        const offHint = remotePower ? t("routeOffTurnOn") : offThere("routeOffThere");
        {
          const known = cached !== undefined && cached !== "failed";
          const on = known && cached.passThrough;
          const checked = selected === routeKey({ kind: "devicePlan", device: device.id });
          const usable = online !== false && known && control;
          const pending = `${device.id} ${passThroughKey}`;
          // The check runs while the Pass-through there is on and usable here, and again after it was not.
          if (!usable || !on) dropTls(device.id);
          else if (!off && !tlsChecks.has(device.id)) void checkTls(device.id, false);
          const tls = tlsView(device.id);
          const inspected = tls.state === "inspected";
          entry.plan.setTls(tls);
          entry.plan.update({
            title: t("routeChipPassThrough"),
            hint: online === false ? t("routeOfflineShort") : !known ? t("routeChecking") : !control ? t("routeNeedsControlShort")
              : on ? "" : offHint,
            checked,
            disabled: off || !usable || !on,
            tip: off ? undefined : online === false ? t("deviceOfflineTip") : known && !control ? needsControl
              : known && !on ? offThere("passThroughOffOn") : undefined,
            warning: checked && (!usable || !on || inspected),
            // The row stays a choice, and while it is the chosen one it says what that network does.
            note: remoteNotes.get(pending) ?? (checked && inspected ? tls.text : undefined),
          });
          const busy = remotePending.has(pending);
          // A power button shows beside a Pass-through that is off, where the person there allows it.
          entry.plan.power.root.hidden = !busy && (on || !usable || !remotePower);
          entry.plan.power.set({
            on, busy,
            disabled: off || busy,
            label: t(on ? "passThroughPowerOff" : "passThroughPowerOn").replace("{device}", () => device.name),
            tip: off ? locked : undefined,
          });
        }
        for (const server of servers) {
          const route: ClientRoute = { kind: "deviceProvider", device: device.id, server: server.id };
          const reason = online === false || !control ? undefined : sharedOff(current, server);
          const checked = selected === routeKey(route);
          const pending = `${device.id} ${server.id}`;
          const { row } = entry.rows.get(server.id)!;
          const usable = online !== false && control && reason === undefined;
          const powered = server.on;
          row.update({
            title: server.name,
            hint: online === false ? t("routeOfflineShort") : !control ? t("routeNeedsControlShort")
              : reason ? t(providerOffHints[reason] ?? reason) : powered ? "" : offHint,
            checked,
            disabled: off || !usable || !powered,
            tip: off ? undefined : online === false ? t("deviceOfflineTip") : !control ? needsControl
              : reason ? t(reason === "providerNeedsCode" ? "providerOnlyCode" : reason) : powered ? undefined : offThere("providerOffOn"),
            warning: checked && (!usable || !powered),
            note: remoteNotes.get(pending),
          });
          const busy = remotePending.has(pending);
          row.power.root.hidden = !busy && (powered || online === false || !control || !remotePower);
          row.power.set({
            on: server.on, busy,
            disabled: off || busy,
            label: powerLabel(server.on, server.name),
            tip: off ? locked : undefined,
          });
        }
        // A gray line says why a device offers nothing. It keeps its last text while it closes.
        const empty: Message | undefined = cached === "failed" ? "routeSharedFailed"
          : !cached && online === false ? "routeNotAvailable" : undefined;
        if (empty) entry.none.textContent = t(empty);
        setCollapse(entry.noneWrap, empty !== undefined);
      }
      for (const [id, entry] of deviceGroups) {
        if (list.some(device => device.id === id)) continue;
        leave(entry.group.root);
        deviceGroups.delete(id);
      }
      let previous: Element | undefined;
      for (const device of list) {
        const root = deviceGroups.get(device.id)!.group.root;
        if (previous ? previous.nextElementSibling !== root : deviceBox.firstElementChild !== root) {
          if (previous) previous.after(root);
          else deviceBox.prepend(root);
        }
        previous = root;
      }
      if (built) host.refreshIcons();
    }

    /**
     * Keeps each hub's group and its options in place. A hub chooses what it shares, so an option is only a choice:
     * it shows dimmed, with its reason, while the hub has it off or no free connection waits for this Mac.
     */
    function renderHubGroups(current: ProxyApp, selected: string, off: boolean): void {
      const list = locked === undefined ? hubShares : [];
      const first = hubGroups.size === 0;
      let built = false;
      for (const hub of list) {
        const sharesAny = hub.shares.passThrough || hub.shares.providers.length > 0 || (hub.shares.bridged?.length ?? 0) > 0;
        // A hub that shares nothing shows no group, unless the saved route still names it.
        const route = current.route;
        const keep = sharesAny || (route.kind === "hubPassThrough" || route.kind === "hubProvider") && route.hub === hub.hub;
        let entry = hubGroups.get(hub.hub);
        if (!keep) {
          if (entry) {
            leave(entry.group.root);
            hubGroups.delete(hub.hub);
          }
          continue;
        }
        if (!entry) {
          const group = routeGroup("share-2", "hub");
          const none = h("p", { class: "setting-note route-empty" });
          const noneWrap = collapse(none).root;
          group.options.append(noneWrap);
          entry = { group, rows: new Map(), none, noneWrap };
          if (!first) enter(entry.group.root);
          hubGroups.set(hub.hub, entry);
          built = true;
        }
        entry.group.set({ title: t("routeHubGroup").replace("{hub}", () => hub.name), online: undefined });
        const offHub = (key: Message) => t(key).replace("{device}", () => hub.name);
        // The Pass-through that the hub shares comes first.
        if (hub.shares.passThrough && !entry.plan) {
          entry.plan = passThroughRow(hub.hub, true);
          entry.group.options.prepend(entry.plan.root);
          if (!first) enter(entry.plan.root);
          built = true;
        } else if (!hub.shares.passThrough && entry.plan) {
          leave(entry.plan.root);
          entry.plan = undefined;
        }
        if (entry.plan) {
          const key = `hub:${hub.hub}`;
          const checked = selected === routeKey({ kind: "hubPassThrough", hub: hub.hub });
          // Whether a channel waits at this moment never blocks it: a desktop app uses them all at once, the hub opens
          // a new one for each one used, and a connection waits a moment for the next.
          const on = hub.shares.passThroughOn;
          const usable = on;
          // The check runs while the Pass-through there is on, and again after it was not.
          if (!usable) dropTls(key);
          else if (!off && !tlsChecks.has(key)) void checkTls(key, false);
          const tls = tlsView(key);
          const inspected = tls.state === "inspected";
          entry.plan.setTls(tls);
          entry.plan.update({
            title: t("routeChipPassThrough"),
            hint: !on ? offHub("routeOffThere") : "",
            checked,
            disabled: off || !usable,
            tip: off ? undefined : !on ? offHub("passThroughOffOn") : undefined,
            warning: checked && (!usable || inspected),
            note: checked && inspected ? tls.text : undefined,
          });
        }
        // The hub's own servers, then what it bridges from the other devices it controls, each with that device's name.
        type Item = { route: ClientRoute; title: string; icon: string; server?: SharedProviderServer; device?: string };
        const items: Item[] = [
          ...hub.shares.providers.map(server => ({ route: { kind: "hubProvider", hub: hub.hub, server: server.id } as ClientRoute, title: server.name, icon: server.icon, server })),
          ...(hub.shares.bridged ?? []).flatMap(device => [
            ...device.passThrough ? [{ route: { kind: "hubPassThrough", hub: hub.hub, via: device.device } as ClientRoute, title: t("routeChipPassThrough"), icon: "server", device: device.name }] : [],
            ...device.providers.map(server => ({
              route: { kind: "hubProvider", hub: hub.hub, server: server.id, via: device.device } as ClientRoute, title: server.name, icon: server.icon, server, device: device.name,
            })),
          ]),
        ];
        const keyOf = (item: Item) => routeKey(item.route);
        for (const item of items) {
          const rowSignature = JSON.stringify([item.title, item.icon, item.device]);
          const known = entry.rows.get(keyOf(item));
          if (known?.signature === rowSignature) continue;
          // Its models and its key stay on the hub, or on the device it bridges. The names it sent are set as text.
          const row = routeOption(app, keyOf(item), anyIcon(item.icon));
          if (known) known.row.root.replaceWith(row.root);
          else if (entry.rows.size > 0 || entry.plan || !first) enter(row.root);
          entry.group.options.insertBefore(row.root, entry.noneWrap);
          entry.rows.set(keyOf(item), { signature: rowSignature, row });
          built = true;
        }
        for (const [key, known] of entry.rows) {
          if (items.some(item => keyOf(item) === key)) continue;
          leave(known.row.root);
          entry.rows.delete(key);
        }
        let previous: Element | undefined = entry.plan?.root;
        for (const item of items) {
          const root = entry.rows.get(keyOf(item))!.row.root;
          if (previous ? previous.nextElementSibling !== root : entry.group.options.firstElementChild !== root) {
            if (previous) previous.after(root);
            else entry.group.options.prepend(root);
          }
          previous = root;
        }
        for (const item of items) {
          const { server } = item;
          const reason = server ? sharedOff(current, server) : undefined;
          const checked = selected === keyOf(item);
          const on = server?.on ?? true;
          const usable = reason === undefined && on;
          const via = item.device === undefined ? "" : t("routeViaHub").replace("{device}", () => item.device!).replace("{hub}", () => hub.name);
          entry.rows.get(keyOf(item))!.row.update({
            title: item.title,
            hint: reason ? t(providerOffHints[reason] ?? reason) : !on ? offHub("routeOffThere") : via,
            checked,
            disabled: off || !usable,
            tip: off ? undefined : reason ? t(reason === "providerNeedsCode" ? "providerOnlyCode" : reason)
              : !on ? offHub("providerOffOn") : undefined,
            warning: checked && !usable,
          });
        }
        // A gray line says why a hub offers nothing now. It keeps its last text while it closes.
        const nothing = !entry.plan && items.length === 0;
        if (nothing) entry.none.textContent = t("routeHubNone");
        setCollapse(entry.noneWrap, nothing);
      }
      for (const [id, entry] of hubGroups) {
        if (list.some(hub => hub.hub === id)) continue;
        leave(entry.group.root);
        hubGroups.delete(id);
      }
      let previous: Element | undefined;
      for (const hub of list) {
        const root = hubGroups.get(hub.hub)?.group.root;
        if (!root) continue;
        if (previous ? previous.nextElementSibling !== root : hubBox.firstElementChild !== root) {
          if (previous) previous.after(root);
          else hubBox.prepend(root);
        }
        previous = root;
      }
      if (built) host.refreshIcons();
    }

    /** Keeps each provider option's element, so a new one opens and a removed one closes in place. */
    function renderProviderRows(): void {
      const list = providers.servers();
      const first = providerRows.size === 0;
      let built = false;
      for (const server of list) {
        const signature = JSON.stringify([server.name, server.icon]);
        const entry = providerRows.get(server.id);
        if (entry?.signature === signature) continue;
        const row = providerRow(server);
        if (entry) entry.row.root.replaceWith(row.root);
        else if (!first) enter(row.root);
        here.options.append(row.root);
        providerRows.set(server.id, { signature, row });
        built = true;
      }
      for (const [id, entry] of providerRows) {
        if (list.some(server => server.id === id)) continue;
        leave(entry.row.root);
        providerRows.delete(id);
      }
      // The servers in their order. A leaving option keeps its place.
      let previous: Element | undefined;
      for (const server of list) {
        const root = providerRows.get(server.id)!.row.root;
        if (previous ? previous.nextElementSibling !== root : here.options.firstElementChild !== root) {
          if (previous) previous.after(root);
          else here.options.prepend(root);
        }
        previous = root;
      }
      if (built) host.refreshIcons();
    }

    /** What the chip says: the computer the requests leave from, and the server there. */
    function chipLabel(route: ClientRoute): string {
      const pair = (place: string, what: string | undefined) => what ? `${place} · ${what}` : place;
      switch (route.kind) {
        case "plan": return t("routeNormal");
        case "provider": return pair(t("providerThisMacGroup"), providers.servers().find(server => server.id === route.server)?.name);
        case "devicePlan": return pair(deviceName(route.device), t("routeChipPassThrough"));
        case "deviceProvider": return pair(deviceName(route.device), sharedOf(route)?.name);
        case "hubPassThrough": return pair(hubPlace(route), t("routeChipPassThrough"));
        case "hubProvider": return pair(hubPlace(route), sharedOf(route)?.name);
      }
    }

    /** The line under the chip: where it leaves from in gray, or what keeps it from opening in amber. */
    function cardStatus(current: ProxyApp): { text: string; warning: boolean; tip?: string } {
      if (installs && !installed(current)) {
        return { text: t("proxyMissing"), warning: false, tip: t("proxyMissingTip").replace("{tool}", () => title(current)) };
      }
      // Reopen asks here, beside its buttons.
      if (reopening === current.id) {
        return { text: t("reopenAsk"), warning: true, tip: t("reopenQuestion").replace("{tool}", () => title(current)) };
      }
      const gone = lostOf(current);
      if (gone) {
        const full = fill(current, t((gone.reason in lostReasons ? gone.reason : "restartRouteChanged") as Message)).replace("{tool}", () => title(current));
        return { text: t(lostReasons[gone.reason] ?? "statusRouteChanged"), warning: true, tip: full };
      }
      const reason = blocked(current);
      if (reason) {
        const short = shortReasons[reason];
        return { text: short ? fill(current, t(short)) : reasonText(current, reason), warning: true, tip: reasonText(current, reason) };
      }
      // A link near or at its limit says so before new connections fail.
      const full = streamsStatus(current);
      if (full) return full;
      // Connections that keep failing on their way to the device say so, so a failure is never silent.
      const trouble = troubleText(current);
      if (trouble) return { text: trouble, warning: true, tip: trouble };
      const tlsKey = tlsKeyOf(current.route);
      const tls = tlsKey ? tlsView(tlsKey) : undefined;
      if (tls?.state === "inspected") return { text: tls.text!, warning: true, tip: tls.text };
      const { route } = current;
      if (route.kind === "plan") return { text: t("statusOpensAsUsual"), warning: false };
      if (route.kind === "provider") return { text: t("routeFromHere"), warning: false };
      return { text: fill(current, t("statusLeavesFrom")), warning: false };
    }

    // One line, always there, so a card keeps its height whatever it says. A long one ends with an ellipsis and its tip.
    const status = h("span", { class: "proxy-card-status" });
    const statusTip = h("span", { class: "tip proxy-card-status-tip" }, icon("triangle-alert"), status);
    // What kind of app it is, under its name: a command for the terminal, or an app of the desktop.
    const sub = h("span", { class: "proxy-card-sub" });
    // A small bolt at the end of that line says the app is marked for Quick start.
    const quickMark = h("span", { class: "tip proxy-card-quick", role: "img", "data-tip": t("quickLegend"), "aria-label": t("quickLegend") }, icon("zap"));
    // An app that is not installed offers its official install page in place of a disabled Open.
    const install = h("button", { type: "button", class: "open-button install-button", "data-action": "install", "data-app": app.id },
      icon("book-open"), h("span", {}, t("installHow")));
    const installTip = h("span", { class: "tip proxy-install-tip", "data-tip": t("installHowTip"), hidden: true }, install);
    cardOpen.root.classList.add("proxy-card-open");
    const { root, link, quick: cardQuickLabel } = card({
      id: `proxy-app-${app.id}`,
      className: "proxy-card proxy-app-card",
      link: { "data-action": "toggle", "data-app": app.id, "aria-haspopup": "dialog", "aria-expanded": "false", "aria-controls": "proxy-modal" },
      icon: appIcon(app),
      name: app.name,
      afterName: quickMark,
      middle: [sub, chipWrap, statusTip],
      quick: { input: cardQuick.input, hint: host.quickStartHint(), label: t("quickStart") },
      end: [h("span", { class: "proxy-card-actions" }, !isApp(app) && cardCopy.root, installTip, cardOpen.root)],
    });
    // Quick start lives in the app's window, so a card holds only what it is, where it goes, and its action.
    cardQuickLabel.remove();
    root.querySelector(".visually-hidden")?.remove();
    // The route also changes from inside the window, first among its rows.
    const routeValue = h("span", { class: "route-link-text" });
    const routeLink = h("button", { type: "button", class: "text-link route-link", "data-action": "pick", "data-app": app.id, "aria-haspopup": "dialog", "aria-controls": "proxy-route-window" },
      routeValue, icon("chevron-right"));
    const routeRow = h("div", { class: "setting-row" }, icon("route"), h("span", { class: "setting-label" }, t("routeRow")), routeLink);
    // The line the route runs, to copy for any terminal. Its copies with a key list under it while they live.
    const commandRow = h("div", { class: "setting-row proxy-command-row" },
      icon("terminal"),
      h("div", { class: "proxy-command-main" },
        h("span", { class: "proxy-command-title" }, h("span", { class: "setting-label" }, t("proxyCommand")), infoTip(t("clientCommandTip"))),
        code, field, hint, copyBlock),
      h("span", { class: "proxy-command-actions" }, viewLinks, editLinks, confirmLinks));
    // The line for a terminal is for one who wants it, so it waits in a disclosure.
    const terminal = disclosure({ label: [h("span", { class: "setting-label" }, t("terminalUse"))] }, commandRow);
    const panel = h("div", { class: "proxy-modal-panel", "data-app": app.id, hidden: true },
      routeRow,
      modelsWrap,
      streamsRow,
      h("div", { class: "setting-row" },
        icon("zap"), h("span", { class: "setting-label" }, t("quickStart")), quick.root),
      terminal.trigger, terminal.root,
      h("footer", { class: "proxy-modal-footer" }, open.root));

    return {
      root,
      panel,
      update(current) {
        const present = installed(current);
        const isOpen = modalOpen && subject?.kind === "app" && subject.id === current.id;
        const editing = isOpen && editingApp === current.id;
        const picking = pickerApp === current.id;
        root.toggleAttribute("data-missing", !present);
        root.toggleAttribute("data-picking", picking);
        link.setAttribute("aria-expanded", String(isOpen));
        const route = current.route;
        const selected = routeKey(route);
        const off = locked !== undefined;
        // The chip: a gray dot for no proxy, green while the route can open, amber while it cannot.
        const reason = blocked(current);
        const label = chipLabel(route);
        if (chipText.textContent !== label) chipText.textContent = label;
        chipDot.dataset.state = route.kind === "plan" ? "none" : reason && reason !== "proxyNotDetected" ? "warning" : "ok";
        chip.setAttribute("aria-expanded", String(picking));
        chip.setAttribute("aria-label", t("routeChipLabel").replace("{tool}", () => title(current)).replace("{route}", () => label));
        chip.disabled = off;
        routeLink.disabled = off;
        if (routeValue.textContent !== label) routeValue.textContent = label;
        const missing = installs !== undefined && !present && builtInClient(current.id) !== undefined;
        installTip.hidden = !missing;
        cardOpen.root.hidden = missing;
        cardCopy.root.hidden = missing;
        install.disabled = locked !== undefined;
        quickMark.toggleAttribute("data-on", current.quickStart);
        quickMark.tabIndex = current.quickStart ? 0 : -1;
        quickMark.setAttribute("aria-hidden", String(!current.quickStart));
        const kindWord = t(isApp(current) ? "clientKindApp" : "clientKindTerminal");
        if (sub.textContent !== kindWord) sub.textContent = kindWord;
        if (off) chipTip.dataset.tip = locked!;
        else delete chipTip.dataset.tip;
        if (picking && routeList.parentElement !== routeBody) {
          routeBody.replaceChildren(routeList);
          routeTitle.textContent = title(current);
        }
        if (picking) {
          here.set({ title: t("providerThisMacGroup"), online: true, sayOnline: false });
          planRow.update({ title: t("routeNormal"), hint: "", checked: selected === "plan", disabled: off });
          renderProviderRows();
          renderDeviceGroups(current, selected, off);
          renderHubGroups(current, selected, off);
          const servers = providers.servers();
          setCollapse(hereWrap, servers.length > 0);
          for (const entry of servers) {
            const why = providerOff(current, entry);
            const checked = selected === routeKey({ kind: "provider", server: entry.id });
            const { row } = providerRows.get(entry.id)!;
            // A server that is off is used by nobody. Its power button shows until it is on.
            row.update({
              title: entry.name,
              hint: why ? t(providerOffHints[why] ?? why) : entry.on ? "" : t("routeOffTurnOn"),
              checked,
              disabled: off || why !== undefined || !entry.on,
              tip: off ? undefined : why ? t(why === "providerNeedsCode" ? "providerOnlyCode" : why)
                : entry.on ? undefined : t("providerOff"),
              warning: checked && (why !== undefined || !entry.on),
            });
            // The gateway of this Mac: a server that needs a key it does not have cannot start.
            const busy = providers.busy(entry.id);
            const powerOff = entry.on ? undefined : providers.powerBlocked(entry);
            row.power.root.hidden = entry.on && !busy;
            row.power.set({
              on: entry.on, busy,
              disabled: off || busy || powerOff !== undefined,
              label: powerLabel(entry.on, entry.name),
              tip: off ? locked : powerOff ? t(powerOff) : undefined,
            });
          }
        }
        const line = cardStatus(current);
        if (status.textContent !== line.text) status.textContent = line.text;
        statusTip.toggleAttribute("data-warning", line.warning);
        if (line.tip) {
          statusTip.dataset.tip = line.tip;
          statusTip.tabIndex = 0;
        } else {
          delete statusTip.dataset.tip;
          statusTip.removeAttribute("tabindex");
        }
        for (const { input } of [quick, cardQuick]) {
          input.checked = current.quickStart;
          input.disabled = !present || locked !== undefined;
        }
        for (const [button, name] of [[edit, "edit"], [remove, "remove"]] as const) {
          if (!button) continue;
          button.disabled = locked !== undefined;
          lock(button, t(name));
        }
        open.update(current);
        cardOpen.update(current);
        const inUse = hubStreams(current);
        setCollapse(streamsRow, inUse !== undefined);
        if (inUse !== undefined) {
          const value = countText("linkStreamsOf", inUse);
          if (streamsValue.textContent !== value) streamsValue.textContent = value;
          streamsValue.toggleAttribute("data-warning", inUse >= linkStreams.limit * nearShare);
          const info = streamsRow.querySelector<HTMLElement>(".option-info");
          if (info) {
            info.dataset.tip = countText("linkStreamsTip", inUse);
            info.setAttribute("aria-label", info.dataset.tip);
          }
        }
        // The modal keeps the panel it shows while it closes.
        panel.hidden = subject?.kind !== "app" || subject.id !== current.id;
        renderModels(current, isOpen);
        // Through the Pass-through of a device, a desktop app gets a proxy that lives only while it runs, so no line holds it.
        const throughDevice = route.kind === "devicePlan" || route.kind === "hubPassThrough";
        // The line is the one the route runs, as the app builds it: `•••` stands for a key, `<port>` for a port of each launch.
        if (isOpen) readLine(current);
        const known = commandLines.get(current.id);
        const fresh = known?.signature === lineSignature(current) ? known : undefined;
        const lineText = fresh?.line?.line ?? (fresh?.error ? reasonText(current, fresh.error) : command(current));
        if (code.textContent !== lineText) code.textContent = lineText;
        code.toggleAttribute("data-muted", fresh?.line === undefined);
        code.hidden = editing;
        if (!editing) field.value = command(current);
        field.hidden = !editing;
        const deleting = isOpen && deletingApp === current.id;
        // A command that is being edited stays in view.
        if (editing) terminal.set(true);
        // A route with a key copies a line with a key of its own. A desktop app through a device cannot use one.
        const keyed = route.kind !== "plan";
        const copyOff: Message | undefined = locked !== undefined ? undefined : throughDevice && isApp(current) ? "copyNeedsCode"
          : keyed ? blocked(current) : undefined;
        for (const { button, root: tip } of [copy, cardCopy]) {
          button.disabled = locked !== undefined || copyOff !== undefined;
          tip.dataset.tip = locked ?? (copyOff ? reasonText(current, copyOff) : t(keyed ? "copyKeyedLine" : "copyLine"));
          button.setAttribute("aria-label", t(keyed ? "copyKeyedLine" : "copyLine"));
          if (setIcon(button, copiedApp === current.id ? "check" : "copy")) host.refreshIcons();
        }
        viewLinks.hidden = editing || deleting;
        // The copied lines of this tool, newest first. Each one ends with Revoke, its idle time, or its route.
        const own = copies.filter(entry => entry.app === current.id).sort((a, b) => b.at - a.at);
        const copiesKey = JSON.stringify([own, document.documentElement.lang]);
        if (copyList.dataset.copies !== copiesKey) {
          copyList.dataset.copies = copiesKey;
          copyList.replaceChildren(...own.map(entry => {
            const revoke = h("button", {
              type: "button", class: "icon-button tip danger", "data-action": "revoke-copy", "data-app": current.id, "data-copy": entry.id,
              "data-tip": t("copyRevokeOne"), "aria-label": t("copyRevokeOne"),
            }, icon("shield-off"));
            // The line came from the app with its key masked. It is set as text.
            return h("li", {},
              h("time", { class: "setting-note" }, formatMoment(entry.at, document.documentElement.lang)),
              h("code", { class: "copy-line" }, entry.line),
              revoke);
          }));
          host.refreshIcons();
        }
        setCollapse(copyBlock, own.length > 0);
        editLinks.hidden = !editing;
        confirmLinks.hidden = !deleting;
        hint.hidden = !editing;
      },
    };
  }


  /** Keeps each card's element across updates, so its controls can animate between states. */
  function reconcile(container: HTMLElement, rows: Rows, build: (app: ProxyApp) => Row): void {
    const first = rows.size === 0;
    // Measuring costs a layout, so it happens only when a card arrives.
    const before = !first && settings!.apps.some(app => !rows.has(app.id)) ? places(container) : undefined;
    const added: HTMLElement[] = [];
    const labels = [
      host.translate("open"), host.translate("proxyMissing"), host.translate("clientCommandTip"), host.translate("routeNormal"),
      host.quickStartHint(),
    ];
    let built = false;
    for (const app of settings!.apps) {
      const signature = JSON.stringify([app.name, app.icon, labels]);
      let entry = rows.get(app.id);
      if (entry?.signature !== signature) {
        const row = build(app);
        if (entry) {
          entry.row.root.replaceWith(row.root);
          entry.row.panel.replaceWith(row.panel);
        } else {
          appPanels.append(row.panel);
          if (!first) added.push(row.root);
        }
        entry = { signature, row };
        rows.set(app.id, entry);
        built = true;
      }
      entry.row.update(app);
    }
    for (const [id, entry] of rows) {
      if (settings!.apps.every(app => app.id !== id)) {
        entry.row.panel.remove();
        leave(entry.row.root);
        rows.delete(id);
      }
    }
    // A card that is closing keeps its place and does not count for the order.
    settings!.apps.forEach((app, index) => {
      const root = rows.get(app.id)!.row.root;
      const placed = [...container.children].filter(child => !child.hasAttribute("data-leaving"));
      if (placed[index] !== root) container.insertBefore(root, placed[index] ?? null);
    });
    if (built) host.refreshIcons();
    added.forEach(enter);
    if (before) glide(before);
  }

  function renderApps(): void {
    reconcile(apps, clientRows, clientRow);
    balance();
  }

  /** Fills the modal's head for its subject, and shows that subject's panel. */
  function renderModal(): void {
    if (subject?.kind === "app" && !settings!.apps.some(app => app.id === (subject as { id: string }).id)) {
      // A deleted tool takes its modal with it.
      subject = undefined;
      setModal(undefined);
      return;
    }
    passthroughOpen.setAttribute("aria-expanded", String(modalOpen && subject?.kind === "server"));
    providers.panel.hidden = subject?.kind !== "provider";
    addButton.setAttribute("aria-expanded", String(modalOpen && subject?.kind === "add"));
    if (!subject) return;
    if (subject.kind === "provider") {
      const heading = providers.heading();
      modalTitle.textContent = heading?.title ?? "";
      modalNote.textContent = heading?.note ?? "";
      modalNote.hidden = !heading?.note;
      modalLock.hidden = true;
      serverSettings.hidden = true;
      addForm.hidden = true;
      sync("modal", [subject, heading?.icon], () => modalIcon.replaceChildren(anyIcon(heading?.icon ?? "server")));
      return;
    }
    const app = subject.kind === "app" ? settings!.apps.find(entry => entry.id === (subject as { id: string }).id) : undefined;
    // The Pass-through is built in, so it keeps its lock. A client's card says where it goes, so its modal says nothing more.
    const server = subject.kind === "server";
    modalTitle.textContent = app?.name ?? host.translate(server ? "proxyPassThrough" : "proxyAddCommand");
    modalNote.textContent = server ? host.translate("passThroughModalNote") : "";
    modalNote.hidden = !server;
    modalLock.hidden = !server;
    serverSettings.hidden = subject.kind !== "server";
    addForm.hidden = subject.kind !== "add";
    sync("modal", [subject, app?.icon], () => {
      modalIcon.replaceChildren(app ? appIcon(app) : icon(subject!.kind === "server" ? "server" : "plus"));
    });
  }

  /** Opens the modal for one card, or closes it. Focus goes back to the card that opened it. */
  function setModal(next: Subject | undefined, trigger?: HTMLElement): void {
    const previous = modalTrigger;
    if (next) {
      subject = next;
      modalTrigger = trigger;
    }
    modalOpen = next !== undefined;
    // The provider form keeps nothing typed in it once it closes or shows something else.
    if (next?.kind !== "provider") providers.discard();
    if (next?.kind === "server") advanced.set(false);
    editingApp = undefined;
    deletingApp = undefined;
    reopening = undefined;
    addIcons.hidden = true;
    addIconButton.setAttribute("aria-expanded", "false");
    if (modalOpen) modalDialog.open();
    else modalDialog.close(false);
    // A client tool's route lists the providers of other devices: read them again each time it opens.
    const showsRoute = modalOpen && subject?.kind === "app";
    if (showsRoute && next) {
      remoteNotes.clear();
      for (const [key, list] of remoteModels) if (list !== "loading") remoteModels.delete(key);
      void refreshDevices(true);
      // A line asked before may have changed with what another device shares, and a copied line may have ended.
      commandLines.clear();
      void readCopies();
    }
    watchDevices((showsRoute || pickerApp !== undefined) && locked === undefined);
    if (next?.kind === "add") resetAdding();
    renderLists();
    if (next?.kind === "provider") providers.focus();
    else if (next) (next.kind === "add" ? addName : modalClose).focus();
    else if (!view.hidden) {
      const back = previous?.isConnected && !previous.closest("[data-leaving]") ? previous
        : !addButton.disabled && !clientPanel.hidden ? addButton : view.querySelector<HTMLElement>("h1");
      back?.focus({ preventScroll: true });
    }
  }

  /** The rows of the Pass-through that say what it shares, and the card that sums them up. */
  function renderServer(): void {
    const t = host.translate;
    const none = devicesLoaded && pairedDevices.length === 0;
    // Sharing is on by default, so with no device yet the switch shows on and waits for one.
    internet.checked = internetPending ?? (none || shareCounts.passThrough > 0);
    internet.disabled = locked !== undefined || !devicesLoaded || none;
    internetNote.textContent = t(none ? "internetAccessNoMac" : "internetAccessNote");
    if (locked) internetTip.dataset.tip = locked;
    else delete internetTip.dataset.tip;
    remotePower.checked = settings!.remotePower;
    remotePower.disabled = locked !== undefined;
    remotePowerNote.textContent = t(settings!.remotePower ? "remotePowerAllowed" : "remotePowerKept");
    if (locked) remotePowerTip.dataset.tip = locked;
    else delete remotePowerTip.dataset.tip;
    const shared = sharedText(shareCounts.passThrough);
    if (passthroughShared.textContent !== shared) passthroughShared.textContent = shared;
    // With no server anywhere, the Client view says how to get one.
    const empty = locked === undefined && devicesLoaded && hubsLoaded && providers.loaded() && providers.servers().length === 0
      && pairedDevices.length === 0
      && !hubShares.some(hub => hub.shares.passThrough || hub.shares.providers.length > 0);
    setCollapse(emptyBanner, empty);
  }

  function renderLists(): void {
    if (!settings) return;
    renderServer();
    renderConnected();
    renderWindow();
    renderApps();
    renderModal();
  }

  function refreshPeers(): void {
    if (!running) peers = [];
    if (locked || view.hidden || performance.now() - peersRequested < 900) return;
    peersRequested = performance.now();
    // A desktop app that leaves through another device's Pass-through logs here too, while it runs, in
    // either role: its failures show as a note on its route.
    void desktop.getProxyLog().catch(() => []).then(current => {
      log = current;
      renderLists();
    });
    if (locked === undefined) {
      void desktop.getLinkStreams().catch(() => undefined).then(current => {
        if (!current || JSON.stringify(current) === JSON.stringify(linkStreams)) return;
        linkStreams = current;
        renderLists();
      });
    }
    if (settings?.role !== "server") return;
    void providers.refreshLog().then(renderLists);
    if (!running) return;
    void desktop.getProxyPeers().catch(() => []).then(current => {
      peers = current;
      renderLists();
    });
  }

  /** Reads which tools are on this Mac and which desktop apps run now. */
  function refreshInstalls(): void {
    void desktop.detectProxyApps().catch(() => undefined).then(current => {
      if (!current || JSON.stringify(current) === JSON.stringify(installs)) return;
      installs = current;
      renderLists();
    });
    // The apps that run here are the person's own, so a window that controls another device reads none.
    if (locked !== undefined) return;
    void desktop.getLostLaunches().catch(() => undefined).then(current => {
      if (!current || JSON.stringify(current) === JSON.stringify(lost)) return;
      lost = current;
      if (reopening && !lost.some(entry => entry.client === reopening && entry.reopen)) reopening = undefined;
      renderLists();
    });
  }

  function refreshEnvironment(): void {
    refreshInstalls();
    if (devicesAsked && settings?.role === "client") void refreshDevices(false);
  }

  function findApp(target: EventTarget | null): { action: string; app: ProxyApp } | undefined {
    const control = target instanceof Element ? target.closest<HTMLElement>("[data-action]") : null;
    const app = settings?.apps.find(entry => entry.id === control?.dataset.app);
    return control && app ? { action: control.dataset.action!, app } : undefined;
  }

  function act(event: Event): void {
    const found = findApp(event.target);
    if (!found) return;
    const { action, app } = found;
    const control = event.target as HTMLInputElement;
    // A switch or radio reports its new value in `change`. Rendering on its click would undo it first.
    if (event.type === "click" && ["quick", "route"].includes(action)) return;
    // Every one of these saves the list of clients, which only the person at that device may change.
    const saving = ["quick", "route", "edit", "delete", "confirm-delete", "save", "copy", "revoke-copy", "reopen", "confirm-reopen"];
    if (locked && saving.includes(action)) return;
    if (event.type === "change") {
      if (action === "quick") updateApp(app.id, current => ({ ...current, quickStart: control.checked }));
      // Another provider starts from its own models.
      const route = action === "route" ? routeFromKey(control.value) : undefined;
      if (route) {
        updateApp(app.id, current => ({ ...current, route, models: noClientModels }));
        // A choice closes the list, and the focus goes back to its chip.
        setPicker(undefined, true);
      }
      return;
    }
    if (action === "pick") {
      setPicker(pickerApp === app.id ? undefined : app.id, false);
      return;
    }
    if (action === "open") void launch(app);
    if (action === "install") void desktop.openProxyInstallPage(app.id).catch(error => host.fail(errorKey(error, "proxyLaunchFailed")));
    // Reopen quits an app, which cannot be undone, so it asks first in the same place.
    if (action === "reopen") reopening = app.id;
    if (action === "cancel-reopen") reopening = undefined;
    if (action === "confirm-reopen") {
      reopening = undefined;
      reopenBusy = app.id;
      void desktop.reopenProxyApp(app.id)
        .then(() => {
          launchedApp = app.id;
          window.setTimeout(() => {
            if (launchedApp === app.id) launchedApp = undefined;
            renderLists();
          }, 1400);
        })
        .catch(error => host.fail(errorKey(error, "proxyLaunchFailed")))
        .finally(() => {
          reopenBusy = undefined;
          refreshInstalls();
          renderLists();
        });
    }
    if (action === "copy") {
      // The app copies the line itself: a key goes to the pasteboard only, marked concealed, and never to this page.
      void host.saved().then(() => desktop.copyProxyCommand(app.id)).then(copied => {
        copiedApp = app.id;
        if (copied.session) void readCopies();
        renderLists();
        window.setTimeout(() => {
          if (copiedApp === app.id) copiedApp = undefined;
          renderLists();
        }, 1400);
      }).catch(error => host.fail(errorKey(error, "copyFailed")));
    }
    if (action === "revoke-copy") {
      const id = (event.target as Element).closest<HTMLElement>("[data-copy]")?.dataset.copy;
      if (id) void desktop.revokeProxyCopy(id).catch(() => {}).then(readCopies);
    }
    if (action === "toggle") {
      setPicker(undefined, false);
      setModal({ kind: "app", id: app.id }, (event.target as Element).closest<HTMLElement>("[data-action]")!);
      return;
    }
    if (action === "edit") editingApp = app.id;
    if (action === "cancel") {
      editingApp = undefined;
      deletingApp = undefined;
    }
    if (action === "delete") deletingApp = app.id;
    if (action === "confirm-delete") {
      deletingApp = undefined;
      host.update(current => ({ ...current, apps: current.apps.filter(entry => entry.id !== app.id) }));
    }
    if (action === "save") {
      const value = appPanels.querySelector<HTMLInputElement>(`[data-command="${app.id}"]`)!.value.trim();
      if (!value) return;
      updateApp(app.id, current => ({ ...current, command: value === defaultCommand(app) ? null : value }));
      editingApp = undefined;
    }
    renderLists();
    if (action === "edit") appPanels.querySelector<HTMLInputElement>(`[data-command="${app.id}"]`)?.focus();
    // The focus follows the question of Reopen and comes back to its button.
    const slot = (event.target as Element).closest(".proxy-open-slot");
    if (action === "reopen") slot?.querySelector<HTMLElement>('[data-action="confirm-reopen"]')?.focus();
    if (action === "cancel-reopen") slot?.querySelector<HTMLElement>('[data-action="reopen"]')?.focus();
  }

  /**
   * Shows the route list of one client under its chip, or closes it. While it shows, the devices are read again and
   * checked, so one that comes online offers its servers.
   */
  function setPicker(id: string | undefined, focusChip: boolean): void {
    const previous = pickerApp;
    if (previous === id) return;
    pickerApp = id;
    if (id) {
      remoteNotes.clear();
      void refreshDevices(true);
    }
    watchDevices((id !== undefined || (modalOpen && subject?.kind === "app")) && locked === undefined);
    routeNote.textContent = host.translate("routeWindowNote");
    renderLists();
    if (id) routeDialog.open();
    else routeDialog.close(false);
    if (id) (routeBody.querySelector<HTMLElement>("input:checked:enabled") ?? routeClose).focus();
    else if (focusChip && previous) apps.querySelector<HTMLElement>(`[data-action="pick"][data-app="${previous}"]`)?.focus();
  }

  /** The add form starts empty each time its modal opens, so input left in it earlier does not come back. */
  function resetAdding(): void {
    addName.value = "";
    addCommand.value = "";
    chooseIcon(customIcons[0]);
  }

  function chooseIcon(name: string): void {
    addIcon = name;
    addIconButton.replaceChildren(anyIcon(name));
    for (const option of addIcons.querySelectorAll("button")) {
      option.setAttribute("aria-pressed", String(option.dataset.icon === name));
    }
    host.refreshIcons();
  }

  addIcons.replaceChildren(...[...customIcons, ...Object.keys(brandNames).filter(name => name in brandMarks)].map(name =>
    h("button", {
      type: "button", class: brandNames[name] ? "tip" : undefined, "data-icon": name, "data-tip": brandNames[name],
      "aria-label": brandNames[name] ?? name, "aria-pressed": "false",
    }, anyIcon(name))));
  port.addEventListener("change", () => {
    const value = port.valueAsNumber;
    if (Number.isInteger(value) && value >= 1024 && value <= 65535) host.update(current => ({ ...current, port: value }));
    else port.value = String(settings?.port ?? "");
  });
  for (const container of [apps, appPanels, routeBody]) {
    container.addEventListener("click", act);
    container.addEventListener("change", act);
  }
  appPanels.addEventListener("keydown", event => {
    const field = event.target instanceof HTMLInputElement && event.target.dataset.command;
    if (!field) return;
    if (event.key === "Enter") appPanels.querySelector<HTMLElement>(`[data-action="save"][data-app="${field}"]`)?.click();
    if (event.key === "Escape") {
      // Escape leaves the edit first. The modal stays open.
      event.stopPropagation();
      appPanels.querySelector<HTMLElement>(`[data-action="cancel"][data-app="${field}"]`)?.click();
    }
  });
  // Leaving the view discards unsaved input, so it does not reappear later.
  new MutationObserver(() => {
    if (!view.hidden) return;
    setLogOpen(false);
    setPicker(undefined, false);
    setModal(undefined);
  }).observe(view, { attributes: true, attributeFilter: ["hidden"] });
  document.addEventListener("pointerdown", event => {
    if (addIcons.hidden || (event.target instanceof Node && addIconButton.parentElement!.contains(event.target))) return;
    addIcons.hidden = true;
    addIconButton.setAttribute("aria-expanded", "false");
  });
  addButton.addEventListener("click", () => setModal({ kind: "add" }, addButton));
  internet.addEventListener("change", () => {
    // The switch keeps the choice while each device saves it, so a render in between does not undo it.
    const on = internet.checked;
    internetPending = on;
    void shareWithAll(share => ({ ...share, noPassThrough: !on })).then(() => {
      internetPending = undefined;
      renderLists();
    });
  });
  remotePower.addEventListener("change", () => host.update(current => ({ ...current, remotePower: remotePower.checked })));
  // The banner's Add a provider leads to Share and opens the list there.
  element("proxy-empty-add").addEventListener("click", () => {
    host.update(current => ({ ...current, role: "server" }));
    providers.openPicker(providerAdd);
  });
  providerAdd.addEventListener("click", () => providers.openPicker(providerAdd));
  // Pairing starts in Devices, in its Add device window.
  element("proxy-empty-pair").addEventListener("click", () => {
    document.querySelector<HTMLButtonElement>('[data-view="devices"]')?.click();
    requestAnimationFrame(() => document.getElementById("add-device")?.click());
  });
  passthroughOpen.addEventListener("click", () => setModal({ kind: "server" }, passthroughOpen));
  addIconButton.addEventListener("click", () => {
    addIcons.hidden = !addIcons.hidden;
    addIconButton.setAttribute("aria-expanded", String(!addIcons.hidden));
  });
  addIcons.addEventListener("click", event => {
    const name = (event.target as Element).closest<HTMLElement>("[data-icon]")?.dataset.icon;
    if (!name) return;
    chooseIcon(name);
    addIcons.hidden = true;
    addIconButton.setAttribute("aria-expanded", "false");
  });
  addForm.addEventListener("reset", event => {
    event.preventDefault();
    setModal(undefined);
  });
  addForm.addEventListener("submit", event => {
    event.preventDefault();
    const name = addName.value.trim();
    const entered = addCommand.value.trim();
    if (!name || !entered) return;
    const app: ProxyApp = {
      id: `custom-${Date.now().toString(36)}`,
      name,
      icon: addIcon,
      command: entered,
      quickStart: false,
      route: { kind: "plan" },
      models: noClientModels,
    };
    host.update(current => ({ ...current, apps: [...current.apps, app] }));
    setModal(undefined);
  });
  function setLogOpen(open: boolean): void {
    if (logOpen === open) return;
    const previous = windowTrigger;
    logOpen = open;
    windowTrigger = open ? logToggle : undefined;
    if (open) logDialog.open();
    else logDialog.close(false);
    logToggle.setAttribute("aria-expanded", String(open));
    renderLists();
    if (open) logClose.focus();
    else if (!view.hidden && previous?.isConnected) previous.focus();
  }
  logToggle.addEventListener("click", () => setLogOpen(true));
  streamsMore.addEventListener("click", () => linksDialog.open(streamsMore, element("proxy-links-close")));
  logCopy.addEventListener("click", () => {
    // The app writes it to the pasteboard itself: the web clipboard drops a click that waited.
    void desktop.copyText(logText()).then(() => {
      logCopied = performance.now();
      renderWindow();
      window.setTimeout(renderWindow, 1900);
    }, () => undefined);
  });
  // The server's row in Inicio leads to the server, whatever role was showing last.
  serverCard.addEventListener("click", event => {
    if (!(event.target as Element).closest(".home-tool-link") || settings?.role === "server" || locked) return;
    host.update(current => ({ ...current, role: "server" }));
  });
  refreshEnvironment();

  return {
    refresh: refreshEnvironment,
    render(current: ProxySettings, quickStart: boolean, active: boolean, isEnabled: boolean): void {
      settings = current;
      running = active;
      enabled = isEnabled;
      locked = host.lockTip?.();
      view.dataset.role = current.role;
      roles.select(current.role);
      roles.disable(!enabled || locked !== undefined);
      roles.retranslate();
      providerAdd.lastElementChild!.textContent = host.translate("providerAddButton");
      roles.bar.setAttribute("aria-label", host.translate("proxyRole"));
      lock(roles.bar);
      lock(port.closest<HTMLElement>(".setting-row")!);
      lock(addButton);
      lock(providerAddTip);
      providerAdd.disabled = !enabled || locked !== undefined;
      serverSettings.toggleAttribute("data-locked", locked !== undefined);
      const about = host.translate(current.role === "server" ? "roleServerCaption" : "roleClientCaption");
      if (description.textContent !== about) flowText(description, about);
      addName.placeholder = host.translate("proxyName");
      addCommand.placeholder = host.translate("proxyCommand");
      for (const field of [port, addButton]) field.disabled = !enabled || locked !== undefined;
      if (document.activeElement !== port) port.value = String(current.port);
      refreshPeers();
      providers.render(host.providerLockTip?.());
      if (!devicesAsked && locked === undefined) void refreshDevices(true);
      renderLists();
    },
    hasQuickStart(): boolean {
      return Boolean(settings?.apps.some(app => app.quickStart && installed(app)));
    },
    async launchQuickStart(): Promise<void> {
      for (const app of settings?.apps ?? []) {
        if (app.quickStart) await launch(app);
      }
    },
  };
}
