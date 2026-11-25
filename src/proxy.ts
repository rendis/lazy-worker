import {
  desktop, noClientModels, type ClientModels, type CommandLine, type ProxyCopy, type ClientRoute, type DeviceKind, type HubShareList, type ProviderLogEntry, type ProviderModels,
  type ProviderServerState, type ProxyApp, type ProxyInstalls, type ProxyLogEntry, type ProxyPeer, type ProxySettings,
  type PassThroughCheck, type ProviderModelList, type RemoteDevice, type SharedProviders, type SharedProviderServer, type TlsIssuer,
} from "./desktop";
import { formatBytes } from "./files";
import type { Message } from "./messages";
import { mountStatus } from "./modules";
import { errorKey, infoTip, ModelPicker, mountProviders } from "./providers";
import { mountClaudePlan } from "./claude-plan";
import { flowText } from "./motion";
import { isLinkError } from "./remote";
import { formatMoment } from "./time";
import { anyIcon, brandMarks, enter, glide, h, icon, leave, places } from "./cards";

export { h, icon, type Child } from "./cards";

/** Brands the icon picker offers, with the name each one shows. */
const brandNames: Record<string, string> = {
  claude: "Claude", openai: "OpenAI", googlegemini: "Gemini", deepseek: "DeepSeek", kimi: "Kimi", qwen: "Qwen",
  mistralai: "Mistral", minimax: "MiniMax", meta: "Meta", perplexity: "Perplexity", ollama: "Ollama",
  lmstudio: "LM Studio", openrouter: "OpenRouter", huggingface: "Hugging Face", githubcopilot: "GitHub Copilot",
  cursor: "Cursor", windsurf: "Windsurf", cline: "Cline", opencode: "OpenCode", zedindustries: "Zed",
};
const builtInBrands: Record<string, string> = { claude: "claude", codex: "openai" };

// Keep these equal to `src-tauri/src/proxy/apps.rs`.
const builtInCommands: Record<string, Record<ProxyApp["variant"], string>> = {
  claude: { app: "open -a Claude", code: "claude" },
  codex: { app: "open -b com.openai.codex", code: "codex" },
};
/** The short words a route option shows for why a provider cannot answer a tool. */
const providerOffHints: Partial<Record<Message, Message>> = {
  providerNeedsCode: "providerOnlyCode", providerNoClaudeCode: "routeNoClaude", providerNoCodex: "routeNoCodex",
  openNeedsKey: "routeNoKey",
};

/** One radio value per route. */
function routeKey(route: ClientRoute): string {
  switch (route.kind) {
    case "plan": return "plan";
    case "provider": return `provider:${route.server}`;
    case "devicePlan": return `device:${route.device}`;
    case "deviceProvider": return `device:${route.device}:${route.server}`;
    case "hubPassThrough": return `hub:${route.hub}`;
    case "hubProvider": return `hub:${route.hub}:${route.server}`;
    case "hubClaudePlan": return `hubplan:${route.hub}`;
  }
}

/** The route of a radio value. */
function routeFromKey(key: string): ClientRoute | undefined {
  if (key === "plan") return { kind: key };
  if (key.startsWith("provider:")) return { kind: "provider", server: key.slice("provider:".length) };
  if (key.startsWith("hubplan:")) return { kind: "hubClaudePlan", hub: key.slice("hubplan:".length) };
  const [word, device, server, ...rest] = key.split(":");
  if ((word !== "device" && word !== "hub") || !device || rest.length > 0) return undefined;
  if (word === "hub") return server ? { kind: "hubProvider", hub: device, server } : { kind: "hubPassThrough", hub: device };
  return server ? { kind: "deviceProvider", device, server } : { kind: "devicePlan", device };
}
const deviceIcons: Record<DeviceKind, string> = { laptop: "laptop", desktop: "monitor" };
/** How often the paired devices are checked while a client tool's modal shows, in milliseconds. */
const devicePoll = 10_000;
/** After this many milliseconds a power change of another device says that it waits for that device. */
const waitNote = 3_000;
/** The spinner of the route list's refresh button shows at least this long, so the check can be seen. */
const refreshShown = 500;
/** The variables a command of the user's own gets with a provider. Names only: their values stay in the launch. */
const commandVariables = ["OPENAI_BASE_URL", "OPENAI_API_KEY", "ANTHROPIC_BASE_URL", "ANTHROPIC_AUTH_TOKEN", "LW_MODEL"];
/** The models each kind of tool asks a provider for, and the server model each one falls back to. */
const clientModels: Record<"claude" | "codex" | "custom", [keyof ClientModels, Message, keyof ProviderServerState["models"]][]> = {
  claude: [["opus", "modelOpus", "opus"], ["sonnet", "modelSonnet", "sonnet"], ["haiku", "modelHaiku", "haiku"]],
  codex: [["model", "modelCodex", "codex"]],
  custom: [["model", "modelCustom", "sonnet"]],
};
const variants = ["app", "code"] as const;
const variantLabels = { app: "App", code: "Code" };
const variantIcons = { app: "app-window", code: "square-terminal" };
const variantHints: Record<ProxyApp["variant"], Message> = { app: "variantApp", code: "variantCode" };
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
  if (reason === "streamsFull" || reason === "tooManyConnections" || reason === "busy") return "logReasonFull";
  if (reason === "notPermitted" || reason === "notPaired") return "logReasonControl";
  if (reason === "passThroughOff") return "logReasonOff";
  if (reason === "appNotRunning") return "logReasonApp";
  return "logReasonLink";
}
/** The key of the Pass-through of a device among its power changes, which a provider id never is. */
const passThroughKey = "pass-through";

/** The modal shows one card's settings: the built-in server, a client tool, or the form that adds one. */
type Subject = { kind: "server" } | { kind: "app"; id: string } | { kind: "add" } | { kind: "provider" } | { kind: "plan" };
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
  return anyIcon(builtInBrands[app.id] ?? app.icon);
}

/** "Your Claude plan" → "your Claude plan", to sit inside another sentence. */
function lowerFirst(text: string): string {
  return text.charAt(0).toLocaleLowerCase() + text.slice(1);
}

export function mountProxy(host: Host) {
  const element = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
  const view = document.querySelector<HTMLElement>('[data-module-view="proxy"]')!;
  const roles = element("proxy-roles");
  const roleInputs = roles.querySelectorAll<HTMLInputElement>("input");
  const roleCaption = element("proxy-role-caption");
  const serverPanel = element("proxy-server");
  const serverSettings = element("proxy-server-settings");
  const clientPanel = element("proxy-client");
  const port = element<HTMLInputElement>("proxy-port");
  const connected = element("proxy-connected");
  const logCount = element("proxy-log-count");
  const logToggle = element<HTMLButtonElement>("proxy-log-toggle");
  const logPanel = element("proxy-log-window");
  const logTip = element("proxy-log-tip");
  const logWindowCount = element("proxy-log-window-count");
  const logClose = element<HTMLButtonElement>("proxy-log-close");
  const windowTitle = element("proxy-log-title");
  const windowNote = element("proxy-window-note");
  const logList = element("proxy-log");
  const apps = element("proxy-apps");
  const addButton = element<HTMLButtonElement>("proxy-add-button");
  const addForm = element<HTMLFormElement>("proxy-add-form");
  const addIconButton = element<HTMLButtonElement>("proxy-add-icon");
  const addIcons = element("proxy-add-icons");
  const addName = element<HTMLInputElement>("proxy-add-name");
  const addCommand = element<HTMLInputElement>("proxy-add-command");
  const passthroughOpen = element<HTMLButtonElement>("proxy-passthrough-open");
  const passthroughUse = element("proxy-passthrough-use");
  const modal = element("proxy-modal");
  const modalIcon = element("proxy-modal-icon");
  const modalTitle = element("proxy-modal-title");
  const modalLock = element("proxy-modal-lock");
  const modalNote = element("proxy-modal-note");
  const modalClose = element<HTMLButtonElement>("proxy-modal-close");
  const appPanels = element("proxy-app-panels");
  mountStatus(element("proxy-passthrough-card").querySelector<HTMLElement>("[data-tool-status]")!, "proxy");
  // The proxy's own row heads the group. Its arrow takes the place of the row's arrow to the module.
  const serverCard = document.querySelector<HTMLElement>('#tool-catalog [data-tool-power="proxy"]')!.closest<HTMLElement>(".tool-row")!;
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
  });
  // The Claude sign-in of this Mac follows the Pass-through among the servers. Its panel shares the modal.
  const claudePlan = mountClaudePlan({
    translate: host.translate,
    refreshIcons: host.refreshIcons,
    fail: host.fail,
    lockTip: () => host.providerLockTip?.(),
    openModal: trigger => setModal({ kind: "plan" }, trigger),
    closeModal: () => {
      if (subject?.kind === "plan") setModal(undefined);
    },
    openDevices: () => document.querySelector<HTMLButtonElement>('[data-view="devices"]')?.click(),
  });
  element("proxy-passthrough-card").after(claudePlan.card);
  element("proxy-modal-body").append(claudePlan.panel);
  let claudePlanRead = false;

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
  /** The line each client's route runs, as the app built it, for the route it was asked for. */
  const commandLines = new Map<string, { signature: string; line?: CommandLine; error?: Message }>();
  /** The copied lines whose key lives now, of every client. */
  let copies: ProxyCopy[] = [];

  /** What a client's line depends on. Another value asks the app for the line again. */
  function lineSignature(app: ProxyApp): string {
    return JSON.stringify([app.route, app.variant, app.command, app.models, providers.servers().map(server => [server.id, server.port, server.models])]);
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
  /** The client tool whose Advanced part is open. It closes with the modal. */
  let advancedApp: string | undefined;
  const signatures: Record<string, string> = {};
  /**
   * The devices this Mac controls, what each one answered to its last check, and what each one shares of its
   * providers with this Mac, for this session. Names come from those devices, so they are only ever set as text.
   */
  let pairedDevices: RemoteDevice[] = [];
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
  /** True while the refresh button of the route list reads every device again. */
  let refreshing = false;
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

  /** The key a route's TLS check is kept under: its device, or `hub:<id>` for what a hub shares. */
  function tlsKeyOf(route: ClientRoute): string | undefined {
    return route.kind === "devicePlan" ? route.device : route.kind === "hubPassThrough" ? `hub:${route.hub}` : undefined;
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
    devicesLoaded = true;
    for (const id of [...sharedCache.keys()]) if (!pairedDevices.some(device => device.id === id)) sharedCache.delete(id);
    for (const device of pairedDevices) {
      if (device.online !== null && !deviceOnline.has(device.id)) deviceOnline.set(device.id, device.online);
    }
    renderLists();
    await Promise.all([hubs, ...pairedDevices.map(device => checkDevice(device.id, reread))]);
  }

  /** The refresh button of the route list: every device and its provider servers again. Its spinner shows at least a moment. */
  async function refreshRoutes(): Promise<void> {
    if (refreshing || locked !== undefined) return;
    refreshing = true;
    for (const [key, list] of remoteModels) if (list !== "loading") remoteModels.delete(key);
    for (const [device, check] of tlsChecks) if (check !== "checking") dropTls(device);
    renderLists();
    await Promise.all([refreshDevices(true), new Promise(resolve => setTimeout(resolve, refreshShown))]);
    refreshing = false;
    renderLists();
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
    }, devicePoll) : undefined;
  }

  function onlineOf(id: string): boolean | undefined {
    return deviceOnline.get(id);
  }

  /** The provider server of a device that a route names, while this Mac knows what that device shares. */
  function sharedOf(route: ClientRoute): SharedProviderServer | undefined {
    // A provider server that a hub shares with this Mac: the hub's own list says what it is.
    if (route.kind === "hubProvider") return hubOf(route.hub)?.shares.providers.find(server => server.id === route.server);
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
    return app.id in builtInCommands ? `${app.name} ${variantLabels[app.variant]}` : app.name;
  }

  function defaultCommand(app: ProxyApp): string | undefined {
    return builtInCommands[app.id]?.[app.variant];
  }

  function isBuiltIn(app: ProxyApp): boolean {
    return app.id in builtInCommands;
  }

  function kind(app: ProxyApp): "claude" | "codex" | "custom" {
    return app.id === "claude" || app.id === "codex" ? app.id : "custom";
  }

  function providerOf(app: ProxyApp): ProviderServerState | undefined {
    const { route } = app;
    return route.kind === "provider" ? providers.servers().find(server => server.id === route.server) : undefined;
  }

  /** Why a provider server of this Mac cannot answer a tool, or nothing when it can. */
  function providerOff(app: ProxyApp, server: ProviderServerState): Message | undefined {
    // A desktop app may not read the provider's address, so a provider needs the Code form.
    if (isBuiltIn(app) && app.variant === "app") return "providerNeedsCode";
    if (app.id === "claude" && !server.anthropicUrl) return "providerNoClaudeCode";
    if (app.id === "codex" && !server.responsesUrl) return "providerNoCodex";
    if ((providers.template(server.template)?.needsKey ?? true) && !server.hasKey) return "openNeedsKey";
  }

  /** Why a provider server of another device cannot answer a tool, or nothing when it can. */
  function sharedOff(app: ProxyApp, server: SharedProviderServer): Message | undefined {
    if (isBuiltIn(app) && app.variant === "app") return "providerNeedsCode";
    if (app.id === "claude" && !server.anthropic) return "providerNoClaudeCode";
    if (app.id === "codex" && !server.responses) return "providerNoCodex";
    if ((providers.template(server.template)?.needsKey ?? true) && !server.hasKey) return "openNeedsKey";
  }

  function command(app: ProxyApp): string {
    return app.command ?? defaultCommand(app) ?? "";
  }


  function installed(app: ProxyApp, variant = app.variant): boolean {
    if (app.id === "claude") return Boolean(variant === "app" ? installs?.claudeApp : installs?.claudeCode);
    if (app.id === "codex") return Boolean(variant === "app" ? installs?.codexApp : installs?.codexCode);
    return true;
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
      // A desktop app gets the proxy from `open` itself, so a command of the user's own cannot carry it.
      if (isBuiltIn(app) && app.variant === "app" && app.command !== null) return "passThroughAppEdited";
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
      if (isBuiltIn(app) && app.variant === "app" && app.command !== null) return "passThroughAppEdited";
      const hub = hubOf(route.hub);
      if (hubsLoaded) {
        if (!hub?.shares.passThrough) return "hubNotShared";
        if (!hub.shares.passThroughOn) return "passThroughOffOn";
        if (!hub.ready.passthrough) return "hubChannelUnavailable";
      }
      return;
    }
    if (route.kind === "hubClaudePlan") {
      if (locked) return "localOnly";
      if (app.id !== "claude" || app.variant !== "code" || app.command !== null) return "claudePlanNeedsCode";
      if (hubsLoaded) {
        const hub = hubOf(route.hub);
        if (!hub?.shares.claudePlan) return "hubNotShared";
        if (!hub.ready.claudeplan) return "hubChannelUnavailable";
      }
      return;
    }
    if (route.kind === "hubProvider") {
      if (locked) return "localOnly";
      if (isBuiltIn(app) && app.variant === "app") return "providerNeedsCode";
      if (hubsLoaded) {
        const hub = hubOf(route.hub);
        const server = sharedOf(route);
        if (!hub || !server) return "hubNotShared";
        const off = sharedOff(app, server);
        if (off) return off;
        if (!server.on) return "providerOffOn";
        if (!hub.ready[`provider:${server.id}`]) return "hubChannelUnavailable";
      }
      return;
    }
    if (route.kind === "deviceProvider") {
      // Opening with a provider of another device spends the key of that device, so only the person here does it.
      if (locked) return "localOnly";
      if (isBuiltIn(app) && app.variant === "app") return "providerNeedsCode";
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
    if (!installed(app)) return;
    const reason = blocked(app);
    if (reason) {
      host.fail(reason === "providerOffOn" ? "providerOff" : reason === "passThroughOffOn" ? "passThroughOff" : reason);
      return;
    }
    try {
      if (["provider", "deviceProvider", "hubProvider", "hubClaudePlan"].includes(app.route.kind)) {
        await desktop.launchWithProvider(app.id, app.models.model || null);
      } else {
        await desktop.launchProxyApp(app.id);
      }
      launchedApp = app.id;
      window.setTimeout(() => {
        if (launchedApp === app.id) launchedApp = undefined;
        renderLists();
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
  /**
   * `models: false` keeps the models of a chosen option closed, as for a server that is off. `note` is a line under the
   * option, such as a wait for another device.
   */
  type RouteState = {
    title: string; hint: string; checked: boolean; disabled: boolean; tip?: string; warning?: boolean; models?: boolean; note?: string;
  };
  type RouteRow = { root: HTMLElement; update(state: RouteState): void };
  let routeGroups = 0;

  function quickSwitch(app: ProxyApp, card: boolean): { root: HTMLElement; input: HTMLInputElement } {
    const input = h("input", {
      type: "checkbox", role: "switch", "data-quick-start": true, "data-action": "quick", "data-app": app.id,
      "aria-label": `${host.translate("quickStart")} ${title(app)}`,
    });
    return {
      input,
      root: h("label", { class: card ? "switch catalog-switch" : "switch", "data-quick-start-hint": host.quickStartHint() },
        input, h("span", { "aria-hidden": "true" })),
    };
  }

  /** The wrapper carries the tooltip, because a disabled button receives no pointer events. */
  function openButton(app: ProxyApp, compact: boolean) {
    const button = h("button", {
      type: "button", class: compact ? "round-action" : "open-button", "data-action": "open", "data-app": app.id,
    }, icon("play"), !compact && h("span", {}, host.translate("open")));
    const root = h("span", { class: "tip" }, button);
    return {
      root,
      button,
      update(current: ProxyApp): void {
        const reason = blocked(current);
        button.disabled = reason !== undefined;
        button.setAttribute("aria-label", `${host.translate("open")} ${title(current)}`);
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
        if (setIcon(button, launchedApp === current.id ? "check" : "play")) host.refreshIcons();
      },
    };
  }

  /** The words of a reason, with the name of the device of the route in it. */
  function reasonText(app: ProxyApp, reason: Message): string {
    const { route } = app;
    const text = host.translate(reason);
    if (route.kind === "hubProvider" || route.kind === "hubPassThrough" || route.kind === "hubClaudePlan") return text.replace("{device}", () => hubName(route.hub));
    return route.kind === "deviceProvider" || route.kind === "devicePlan" ? text.replace("{device}", () => deviceName(route.device)) : text;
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

  /** How many paired devices use the Pass-through of this Mac now. */
  function renderConnected(): void {
    const count = running ? peers.filter(peer => peer.device && peer.connections > 0).length : 0;
    const text = !running ? host.translate("proxyPeersOff")
      : count === 0 ? host.translate("proxyPeersNone") : host.translate("proxyConnectedCount").replace("{count}", String(count));
    if (connected.textContent !== text) connected.textContent = text;
    const short = running && count > 0 ? host.translate("proxyConnectedShort").replace("{count}", String(count)) : "";
    if (passthroughUse.textContent !== short) passthroughUse.textContent = short;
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
    if (app.route.kind !== "devicePlan") return;
    const since = Date.now() / 1000 - troubleWindow;
    const failed = log.filter(entry => entry.reason && entry.peer === app.name && entry.time >= since);
    if (failed.length < troubleCount) return;
    return host.translate("passThroughTrouble")
      .replace("{tool}", () => title(app))
      .replace("{count}", String(failed.length))
      .replace("{reason}", () => host.translate(reasonWords(failed[0].reason!)).toLowerCase())
      .replace("{device}", () => deviceName((app.route as { device: string }).device));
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

  /** The window over the view lists the requests, which a row cannot hold. */
  function renderWindow(): void {
    const rows = logRows();
    const count = !serving() ? "" : host.translate("proxyLogCount").replace("{count}", String(rows.length));
    logCount.textContent = count;
    logTip.dataset.tip = locked ?? host.translate("proxyLogShow");
    logToggle.disabled = locked !== undefined;
    if (!logOpen) return;
    windowTitle.textContent = host.translate("proxyLog");
    logWindowCount.textContent = count;
    windowNote.textContent = host.translate("proxyLogNote");
    windowNote.hidden = false;
    sync("window", [serving(), rows, host.translate("logOk")], () => {
      logList.dataset.mode = "log";
      if (rows.length === 0) {
        logList.replaceChildren(h("li", { class: "setting-note" }, host.translate(serving() ? "proxyLogEmpty" : "proxyLogOff")));
        return;
      }
      logList.replaceChildren(...rows.map(logItem));
    });
  }

  function builtInLock(): HTMLElement {
    const tip = host.translate("proxyBuiltIn");
    return h("span", { class: "tip option-info proxy-built-in", tabindex: "0", role: "img", "data-tip": tip, "aria-label": tip },
      icon("lock-keyhole"));
  }

  /** Opens or closes a `.collapse`, and keeps its content out of reach while it is closed. */
  function setOpen(node: HTMLElement, open: boolean): void {
    node.toggleAttribute("data-open", open);
    node.inert = !open;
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
    const root = h("div", { class: "route-group", role: "group", "data-place": place, "aria-labelledby": name.id },
      h("div", { class: "route-heading" }, icon(iconName), dot, name), options);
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
  function routeOption(app: ProxyApp, key: string, mark: HTMLElement, below?: HTMLElement, power?: HTMLElement): RouteRow {
    const input = h("input", { type: "radio", name: `proxy-route-${app.id}`, value: key, "data-action": "route", "data-app": app.id });
    const title = h("strong", { class: "route-title" });
    const hint = h("span", { class: "setting-note route-hint" });
    const label = h("label", { class: "route-option" }, input, withClass(mark, "route-mark"), title, hint);
    const details = below && h("div", { class: "collapse route-details", inert: true }, h("div", {}, below));
    const rowNote = h("p", { class: "setting-note route-row-note", role: "status" });
    const rowNoteWrap = h("div", { class: "collapse", inert: true }, h("div", {}, rowNote));
    const root = h("div", { class: "route-item" }, h("div", { class: "route-line" }, label, power), rowNoteWrap, details);
    return {
      root,
      update({ title: text, hint: note, checked, disabled, tip, warning = false, models = true, note: rowText }) {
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
        setOpen(rowNoteWrap, rowText !== undefined);
        if (details) setOpen(details, checked && models);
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
  function hubRouteUnseen(route: Extract<ClientRoute, { kind: "hubProvider" | "hubPassThrough" | "hubClaudePlan" }>): Message | undefined {
    if (locked !== undefined) return route.kind === "hubProvider" ? "routeDeviceHidden" : "routeDevicePlanHidden";
    if (!hubsLoaded) return;
    const hub = hubOf(route.hub);
    if (route.kind === "hubClaudePlan") return hub?.shares.claudePlan ? undefined : "routeHubGone";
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
    const variantInputs = custom ? [] : variants.map(value =>
      h("input", { type: "radio", name: `proxy-variant-${app.id}`, value, "data-action": "variant", "data-app": app.id }));
    const variant = variantInputs.length > 0 && h("div", {
      class: "segments radio-segments mini-segments", role: "radiogroup", "aria-label": `${host.translate("proxyForm")} ${app.name}`,
    }, ...variantInputs.map(input => {
      const value = input.value as ProxyApp["variant"];
      const hint = host.translate(variantHints[value]);
      input.setAttribute("aria-label", hint);
      // Each form says whether it is on this Mac, so App and Code read at a glance without a switch.
      return h("label", { class: "tip", "data-tip": hint }, input,
        h("span", { "aria-hidden": "true" }, icon(variantIcons[value]), variantLabels[value], h("span", { class: "form-state" })));
    }),
    h("span", { class: "segment-indicator", "aria-hidden": "true" }));
    const state = h("span", { class: "proxy-app-state" });
    const cardQuick = quickSwitch(app, true);
    const quick = quickSwitch(app, false);
    const cardOpen = openButton(app, false);
    const open = openButton(app, false);
    const copy = h("button", {
      type: "button", class: "icon-button", "data-action": "copy", "data-app": app.id,
      "aria-label": host.translate("copyCommand"),
    }, icon("copy"));
    const copyTip = h("span", { class: "tip" }, copy);
    const code = h("code");
    const field = h("input", {
      class: "field proxy-command-field", type: "text", "data-command": app.id, hidden: true,
      "aria-label": host.translate("proxyCommand"), autocomplete: "off", spellcheck: "false",
    });
    // A built-in tool is copy only: its line is the one its route runs.
    const edit = custom && tipButton("edit", app, "pencil", "edit");
    const remove = custom && tipButton("delete", app, "trash-2", "remove", "danger");
    const viewLinks = h("span", { class: "proxy-app-links" }, copyTip, edit, remove);
    // A copied line with a key of its own is listed while it lives, with Revoke, like an API key.
    const copyList = h("ul", { class: "copy-list" });
    const copyBlock = h("div", { class: "collapse copy-block", inert: true }, h("div", {},
      h("div", { class: "setting-row copy-row" }, icon("key-round"),
        h("div", { class: "copy-main" },
          h("span", { class: "setting-label" }, host.translate("copiedLines")),
          h("p", { class: "setting-note" }, host.translate("copyKeyNote")),
          copyList))));
    const editLinks = h("span", { class: "proxy-app-links", hidden: true },
      tipButton("save", app, "check", "save", "confirm"), tipButton("cancel", app, "x", "cancel"));
    // Deleting asks first, in the same place, because it cannot be undone.
    const confirmLinks = h("span", { class: "proxy-app-links proxy-delete-confirm", hidden: true },
      h("span", { class: "setting-note" }, host.translate("proxyDeleteConfirm")),
      tipButton("confirm-delete", app, "trash-2", "remove", "danger"), tipButton("cancel", app, "x", "cancel"));
    const hint = h("p", { class: "setting-note proxy-command-hint", hidden: true }, host.translate("proxyCommandHint"));
    const t = host.translate;
    const toolKind = kind(app);

    // Where does it go: one radio list, grouped by the computer the requests leave from.
    const ownPlan: Message = toolKind === "claude" ? "whoClaudePlan" : toolKind === "codex" ? "whoChatGptPlan" : "whoTool";
    const routeTitleId = `proxy-route-${app.id}-title`;
    const refreshButton = h("button", {
      type: "button", class: "icon-button route-refresh", "aria-label": t("routeRefresh"), "aria-busy": "false",
    }, icon("refresh-cw"));
    refreshButton.addEventListener("click", () => void refreshRoutes());
    const refreshTip = h("span", { class: "tip route-refresh-tip", "data-tip": t("routeRefresh") }, refreshButton);
    const routeHead = h("div", { class: "setting-row route-head" },
      icon("share-2"),
      h("div", { class: "route-head-text" },
        h("span", { class: "route-head-title" }, h("span", { class: "setting-label", id: routeTitleId }, t("routeTitle")),
          withClass(infoTip(t("routeTip")), "route-tip")),
        h("span", { class: "setting-note" }, t("routeLead"))),
      refreshTip);
    const here = routeGroup("laptop", "here");
    const planRow = routeOption(app, "plan", appIcon(app));
    const noProviders = h("div", { class: "collapse", inert: true }, h("div", {},
      h("p", { class: "setting-note route-empty" }, t("providerNoneYet"))));
    here.options.append(planRow.root, noProviders);
    const providerRows = new Map<string, { signature: string; row: PowerRow }>();
    // Each device this Mac controls heads its own group, with the providers it shares with this Mac.
    const deviceBox = h("div", { class: "route-devices" });
    // Each group starts with the plan through the Pass-through of that device: the reason to pair.
    type DeviceGroup = {
      signature: string; group: ReturnType<typeof routeGroup>; none: HTMLElement; noneWrap: HTMLElement;
      plan: PassThroughRow; rows: Map<string, { signature: string; row: PowerRow }>;
    };
    const deviceGroups = new Map<string, DeviceGroup>();
    // Each hub that shares with this Mac heads a group of its own, under the devices. It has no power button: only the hub changes it.
    const hubBox = h("div", { class: "route-devices" });
    type HubGroup = {
      group: ReturnType<typeof routeGroup>; plan?: PassThroughRow; rows: Map<string, { signature: string; row: RouteRow }>;
      /** The Claude sign-in of the hub, for Claude Code only. */
      signIn?: RouteRow;
      none: HTMLElement; noneWrap: HTMLElement;
    };
    const hubGroups = new Map<string, HubGroup>();
    const routeNote = h("p", { class: "setting-note route-note" });
    const routeNoteWrap = h("div", { class: "collapse", inert: true }, h("div", {}, routeNote));
    const routeList = h("div", { class: "route-list", role: "radiogroup", "aria-labelledby": routeTitleId },
      here.root, deviceBox, hubBox, routeNoteWrap);

    /**
     * A provider option carries its own models, which open under it while it is chosen. `source` reads the server
     * each time: its models, its template, and the lists it answered, which only a server of this Mac has.
     */
    function modelRow(key: string, mark: HTMLElement, source: () => {
      models: ProviderModels; template: string; listed?: { anthropic: string[]; responses: string[] }; loading?: string; note?: string;
    } | undefined, power?: HTMLElement): RouteRow {
      const pickers = clientModels[toolKind].map(([field, label, fallback]) => ({
        field, label, fallback,
        picker: new ModelPicker(t, value => updateApp(app.id, current => ({ ...current, models: { ...current.models, [field]: value } }))),
      }));
      const variables = toolKind === "custom" && h("div", { class: "client-variables" },
        h("span", { class: "setting-label" }, t("variablesTitle")),
        h("ul", {}, ...commandVariables.map(name => h("li", {}, h("code", {}, name)))),
        h("p", { class: "setting-note" }, t("variablesNote")));
      const models = h("div", { class: "route-models" },
        h("span", { class: "setting-label route-models-title" }, t("routeModels")),
        h("div", { class: "route-models-lines" }, ...pickers.map(({ label, picker }) => h("div", { class: "client-line" },
          h("span", { class: "provider-model-label" }, t(label)), picker.root))),
        variables);
      const row = routeOption(app, key, mark, models, power);
      return {
        ...row,
        update(state) {
          row.update(state);
          const current = settings!.apps.find(entry => entry.id === app.id);
          const latest = source();
          if (!current || !latest) return;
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
              value: state.checked ? current.models[field] : "",
              empty: set ? t("modelServer").replace("{model}", set) : t("modelServerNone"),
              disabled: locked !== undefined || !state.checked,
              loading: latest.loading,
              note: latest.note,
            });
          }
        },
      };
    }

    type PowerRow = RouteRow & { power: ReturnType<typeof routePower> };
    type PassThroughRow = PowerRow & { setTls(view: ReturnType<typeof tlsView>): void };

    /** A provider server of this Mac, with the power of its gateway. */
    function providerRow(server: ProviderServerState): PowerRow {
      const power = routePower();
      power.button.addEventListener("click", () => providers.toggle(server.id));
      const row = modelRow(routeKey({ kind: "provider", server: server.id }), anyIcon(server.icon), () => {
        const latest = providers.servers().find(entry => entry.id === server.id);
        return latest && { models: latest.models, template: latest.template, listed: providers.models(latest.id) };
      }, power.root);
      return { ...row, power };
    }

    /**
     * A provider server of another device, with the power of its gateway there. Its key stays there, and this Mac
     * knows its model names only with Control on that device.
     */
    function sharedRow(device: string, server: SharedProviderServer): PowerRow {
      const route: ClientRoute = { kind: "deviceProvider", device, server: server.id };
      const power = routePower();
      power.button.addEventListener("click", () => {
        const latest = sharedOf(route);
        if (latest) void setRemotePower(device, latest);
      });
      // Its full list comes from that device, which asks its provider with its own key there.
      const row = modelRow(routeKey(route), anyIcon(server.icon), () => {
        const latest = sharedOf(route);
        if (!latest?.models) return undefined;
        const list = remoteModels.get(`${device} ${server.id}`);
        return {
          models: latest.models, template: latest.template,
          listed: typeof list === "object" ? list : undefined,
          loading: list === "loading" ? t("modelLoading").replace("{device}", () => deviceName(device)) : undefined,
          note: list === "failed" ? t("modelListFailed") : undefined,
        };
      }, power.root);
      return { ...row, power };
    }

    /** The plan of this tool through the Pass-through of another device, with the power of that Pass-through there. */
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
      const row = routeOption(app, routeKey(hub ? { kind: "hubPassThrough", hub: device } : { kind: "devicePlan", device }), icon("server"), undefined, end);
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
          const noneWrap = h("div", { class: "collapse", inert: true }, h("div", {}, none));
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
        entry.group.set({ title: device.name, online, available: online !== false });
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
        // The plan through its Pass-through comes first, then the servers in their order.
        let previous: Element = entry.plan.root;
        for (const server of servers) {
          const root = entry.rows.get(server.id)!.row.root;
          if (previous.nextElementSibling !== root) previous.after(root);
          previous = root;
        }
        // Control on that device lets this Mac use its Pass-through and its servers and turn them on or off.
        // Without it they show, dimmed.
        const control = cached && cached !== "failed" ? cached.control : false;
        const needsControl = t("routeNeedsControl").replace("{device}", () => device.name);
        const offThere = (key: Message) => t(key).replace("{device}", () => device.name);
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
            // The server's own name first, as the other device shows it, then whose plan pays.
            title: t("routePassThroughTitle").replace("{plan}", lowerFirst(t(ownPlan))),
            hint: online === false ? t("routeNotAvailable") : !known ? t("routeChecking") : !control ? t("routeNeedsControlShort")
              : on ? t("routeThroughPassThrough") : t("routeOff"),
            checked,
            disabled: off || !usable || !on,
            tip: off ? undefined : online === false ? t("deviceOfflineTip") : known && !control ? needsControl
              : known && !on ? offThere("passThroughOffOn") : undefined,
            warning: checked && (!usable || !on || inspected),
            // The row stays a choice, and while it is the chosen one it says what that network does.
            note: remoteNotes.get(pending) ?? (checked && inspected ? tls.text : undefined),
          });
          const busy = remotePending.has(pending);
          entry.plan.power.set({
            on, busy,
            disabled: off || online === false || !known || !control || busy,
            label: t(on ? "passThroughPowerOff" : "passThroughPowerOn").replace("{device}", () => device.name),
            tip: off ? locked : online === false ? t("deviceOfflineTip") : known && !control ? needsControl : undefined,
          });
        }
        for (const server of servers) {
          const route: ClientRoute = { kind: "deviceProvider", device: device.id, server: server.id };
          const reason = online === false || !control ? undefined : sharedOff(current, server);
          const checked = selected === routeKey(route);
          const pending = `${device.id} ${server.id}`;
          const { row } = entry.rows.get(server.id)!;
          // Off means off for everyone: a server that is off there keeps its power button and hides its models.
          const usable = online !== false && control && reason === undefined;
          const powered = server.on;
          row.update({
            title: server.name,
            hint: online === false ? t("routeNotAvailable") : !control ? t("routeNeedsControlShort")
              : reason ? t(providerOffHints[reason] ?? reason) : powered ? t("routeKeyThere") : t("routeOff"),
            checked,
            disabled: off || !usable || !powered,
            tip: off ? undefined : online === false ? t("deviceOfflineTip") : !control ? needsControl
              : reason ? t(reason === "providerNeedsCode" ? "providerOnlyCode" : reason) : powered ? undefined : offThere("providerOffOn"),
            warning: checked && (!usable || !powered),
            models: powered,
            note: remoteNotes.get(pending),
          });
          if (checked && usable && powered && !off) void readRemoteModels(device.id, server.id);
          const busy = remotePending.has(pending);
          row.power.set({
            on: server.on, busy,
            disabled: off || online === false || !control || busy,
            label: powerLabel(server.on, server.name),
            tip: off ? locked : online === false ? t("deviceOfflineTip") : !control ? needsControl : undefined,
          });
        }
        // A gray line says why a device offers nothing. It keeps its last text while it closes.
        const empty: Message | undefined = cached === "failed" ? "routeSharedFailed"
          : cached && servers.length === 0 ? "routeSharesNone"
            : !cached && online === false ? "routeNotAvailable" : undefined;
        if (empty) entry.none.textContent = t(empty);
        setOpen(entry.noneWrap, empty !== undefined);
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
        const sharesAny = hub.shares.passThrough || hub.shares.providers.length > 0 || hub.shares.claudePlan === true;
        // A hub that shares nothing shows no group, unless the saved route still names it.
        const route = current.route;
        const keep = sharesAny || (route.kind === "hubPassThrough" || route.kind === "hubProvider" || route.kind === "hubClaudePlan") && route.hub === hub.hub;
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
          const noneWrap = h("div", { class: "collapse", inert: true }, h("div", {}, none));
          group.options.append(noneWrap);
          entry = { group, rows: new Map(), none, noneWrap };
          if (!first) enter(entry.group.root);
          hubGroups.set(hub.hub, entry);
          built = true;
        }
        entry.group.set({ title: t("routeHubGroup").replace("{hub}", () => hub.name), online: undefined });
        const offHub = (key: Message) => t(key).replace("{device}", () => hub.name);
        // The plan through the Pass-through that the hub shares comes first.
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
          const ready = hub.ready.passthrough === true;
          const on = hub.shares.passThroughOn;
          const usable = on && ready;
          // The check runs while the Pass-through there is on and a connection waits, and again after it was not.
          if (!usable) dropTls(key);
          else if (!off && !tlsChecks.has(key)) void checkTls(key, false);
          const tls = tlsView(key);
          const inspected = tls.state === "inspected";
          entry.plan.setTls(tls);
          entry.plan.update({
            title: t("routePassThroughTitle").replace("{plan}", lowerFirst(t(ownPlan))),
            hint: !on ? t("routeOff") : ready ? t("routeThroughPassThrough") : t("routeHubNotReady"),
            checked,
            disabled: off || !usable,
            tip: off ? undefined : !on ? offHub("passThroughOffOn") : !ready ? t("routeHubNotReadyTip") : undefined,
            warning: checked && (!usable || inspected),
            note: checked && inspected ? tls.text : undefined,
          });
        }
        // The Claude sign-in of the hub follows its Pass-through: Claude Code uses the hub's plan, with its own models.
        const signInShown = hub.shares.claudePlan === true && toolKind === "claude";
        if (signInShown && !entry.signIn) {
          entry.signIn = routeOption(app, routeKey({ kind: "hubClaudePlan", hub: hub.hub }), anyIcon("claude"));
          if (entry.plan) entry.plan.root.after(entry.signIn.root);
          else entry.group.options.prepend(entry.signIn.root);
          if (!first) enter(entry.signIn.root);
          built = true;
        } else if (!signInShown && entry.signIn) {
          leave(entry.signIn.root);
          entry.signIn = undefined;
        }
        if (entry.signIn) {
          const checked = selected === routeKey({ kind: "hubClaudePlan", hub: hub.hub });
          const needsCode = current.variant !== "code" || current.command !== null;
          const ready = hub.ready.claudeplan === true;
          const usable = !needsCode && ready;
          entry.signIn.update({
            // The group names the hub, so the option names the plan only.
            title: t("routeHubClaudePlanShort"),
            hint: needsCode ? t("providerOnlyCode") : ready ? t("routeHubClaudePlanHint") : t("routeHubNotReady"),
            checked,
            disabled: off || !usable,
            tip: off ? undefined : needsCode ? t("claudePlanNeedsCode") : !ready ? t("routeHubNotReadyTip") : undefined,
            warning: checked && !usable,
          });
        }
        const servers = hub.shares.providers;
        for (const server of servers) {
          const rowSignature = JSON.stringify([server.name, server.icon]);
          const known = entry.rows.get(server.id);
          if (known?.signature === rowSignature) continue;
          const route: ClientRoute = { kind: "hubProvider", hub: hub.hub, server: server.id };
          // Its models and its key stay on the hub. The names it sent are set as text.
          const row = modelRow(routeKey(route), anyIcon(server.icon), () => {
            const latest = sharedOf(route);
            return latest?.models ? { models: latest.models, template: latest.template } : undefined;
          });
          if (known) known.row.root.replaceWith(row.root);
          else if (entry.rows.size > 0 || entry.plan || !first) enter(row.root);
          entry.group.options.insertBefore(row.root, entry.noneWrap);
          entry.rows.set(server.id, { signature: rowSignature, row });
          built = true;
        }
        for (const [id, known] of entry.rows) {
          if (servers.some(server => server.id === id)) continue;
          leave(known.row.root);
          entry.rows.delete(id);
        }
        let previous: Element | undefined = entry.signIn?.root ?? entry.plan?.root;
        for (const server of servers) {
          const root = entry.rows.get(server.id)!.row.root;
          if (previous ? previous.nextElementSibling !== root : entry.group.options.firstElementChild !== root) {
            if (previous) previous.after(root);
            else entry.group.options.prepend(root);
          }
          previous = root;
        }
        for (const server of servers) {
          const route: ClientRoute = { kind: "hubProvider", hub: hub.hub, server: server.id };
          const reason = sharedOff(current, server);
          const checked = selected === routeKey(route);
          const ready = hub.ready[`provider:${server.id}`] === true;
          const usable = reason === undefined && server.on && ready;
          entry.rows.get(server.id)!.row.update({
            title: server.name,
            hint: reason ? t(providerOffHints[reason] ?? reason) : !server.on ? t("routeOff") : !ready ? t("routeHubNotReady") : t("routeKeyThere"),
            checked,
            disabled: off || !usable,
            tip: off ? undefined : reason ? t(reason === "providerNeedsCode" ? "providerOnlyCode" : reason)
              : !server.on ? offHub("providerOffOn") : !ready ? t("routeHubNotReadyTip") : undefined,
            warning: checked && !usable,
            models: server.on,
          });
        }
        // A gray line says why a hub offers nothing now. It keeps its last text while it closes.
        const nothing = !entry.plan && !entry.signIn && servers.length === 0;
        if (nothing) entry.none.textContent = t("routeHubNone");
        setOpen(entry.noneWrap, nothing);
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
        providerRows.set(server.id, { signature, row });
        built = true;
      }
      for (const [id, entry] of providerRows) {
        if (list.some(server => server.id === id)) continue;
        leave(entry.row.root);
        providerRows.delete(id);
      }
      // The plan comes first, then the servers in their order. A leaving option keeps its place.
      let previous: Element = planRow.root;
      for (const server of list) {
        const root = providerRows.get(server.id)!.row.root;
        if (previous.nextElementSibling !== root) previous.after(root);
        previous = root;
      }
      if (built) host.refreshIcons();
    }
    const nameId = `proxy-app-${app.id}-name`;
    const quickId = `proxy-app-${app.id}-quick`;
    cardQuick.input.removeAttribute("aria-label");
    cardQuick.input.setAttribute("aria-labelledby", `${quickId} ${nameId}`);
    const link = h("button", {
      type: "button", class: "tool-row-link", "data-action": "toggle", "data-app": app.id, "aria-labelledby": nameId,
      "aria-haspopup": "dialog", "aria-expanded": "false", "aria-controls": "proxy-modal",
    });
    const form = h("span", { class: "proxy-card-form" });
    const cardState = h("span", { class: "proxy-app-state" });
    cardOpen.root.classList.add("proxy-card-open");
    const root = h("div", { class: "tool-row proxy-card proxy-app-card" },
      link,
      h("span", { class: "tool-name" }, appIcon(app), h("strong", { id: nameId }, app.name)),
      !custom && builtInLock(),
      h("span", { class: "proxy-card-line" }, form, cardState),
      cardQuick.root,
      h("span", { class: "visually-hidden", id: quickId }, host.translate("quickStart")),
      cardOpen.root);
    // The command is for those who want to see or change it, so it waits under Advanced.
    const advancedId = `proxy-advanced-${app.id}`;
    const advancedButton = h("button", {
      type: "button", class: "provider-advanced client-advanced", "data-action": "advanced", "data-app": app.id,
      "aria-expanded": "false", "aria-controls": advancedId,
    }, icon("chevron-right"), h("span", { class: "setting-label" }, t("clientAdvanced")),
    h("span", { class: "setting-note" }, t("clientAdvancedNote")));
    const commandNote = h("p", { class: "setting-note proxy-command-note" });
    const advanced = h("div", { class: "collapse client-advanced-body", id: advancedId, inert: true }, h("div", {},
      h("div", { class: "setting-row proxy-command-row" },
        icon("terminal"),
        h("div", { class: "proxy-command-main" },
          h("span", { class: "setting-label" }, host.translate("proxyCommand")), commandNote, code, field, hint),
        h("span", { class: "proxy-command-actions" }, viewLinks, editLinks, confirmLinks))));
    const panel = h("div", { class: "proxy-modal-panel", "data-app": app.id, hidden: true },
      variant && h("div", { class: "setting-row" },
        icon("layout-grid"), h("span", { class: "setting-label" }, host.translate("proxyForm")),
        h("span", { class: "proxy-app-meta" }, state, variant)),
      routeHead,
      routeList,
      h("div", { class: "setting-row" },
        icon("zap"), h("span", { class: "setting-label" }, host.translate("quickStart")), quick.root),
      copyBlock,
      advancedButton,
      advanced,
      h("footer", { class: "proxy-modal-footer" }, open.root));

    return {
      root,
      panel,
      update(current) {
        const present = installed(current);
        const isOpen = modalOpen && subject?.kind === "app" && subject.id === current.id;
        const editing = isOpen && editingApp === current.id;
        root.toggleAttribute("data-missing", !present);
        panel.toggleAttribute("data-missing", !present);
        link.setAttribute("aria-expanded", String(isOpen));
        if (variant) variant.dataset.selection = current.variant;
        for (const input of variantInputs) input.checked = input.value === current.variant;
        // The card says the route in words: the form, who answers, and the computer it leaves through.
        const server = providerOf(current);
        const route = current.route;
        const shared = sharedOf(route);
        const routeDevice = route.kind === "deviceProvider" ? deviceName(route.device) : route.kind === "hubProvider" ? hubName(route.hub) : "";
        const summary = [
          custom ? host.translate("proxyCommand") : variantLabels[current.variant],
          route.kind === "provider" ? server?.name ?? host.translate("providerChoose")
            : route.kind === "deviceProvider" || route.kind === "hubProvider"
              ? shared ? host.translate("routeOnDevice").replace("{provider}", () => shared.name).replace("{device}", () => routeDevice) : routeDevice
              : host.translate(custom ? "whoToolShort" : "whoPlanShort"),
          route.kind === "devicePlan" && host.translate("routeVia").replace("{place}", () => deviceName(route.device)),
          route.kind === "hubPassThrough" && host.translate("routeVia").replace("{place}", () => hubName(route.hub)),
        ].filter(Boolean).join(" · ");
        // The sign-in of a hub names the hub and the plan, in place of who answers.
        const cardSummary = route.kind === "hubClaudePlan"
          ? [variantLabels[current.variant], host.translate("routeHubClaudePlan").replace("{hub}", () => hubName(route.hub))].join(" · ")
          : summary;
        const formKey = JSON.stringify([custom ? "custom" : current.variant, cardSummary]);
        if (form.dataset.form !== formKey) {
          form.dataset.form = formKey;
          form.replaceChildren(icon(custom ? "terminal" : variantIcons[current.variant]), cardSummary);
          host.refreshIcons();
        }
        const selected = routeKey(route);
        const off = locked !== undefined;
        lock(routeList);
        // A window that controls another device reads no devices, so it has nothing to read again.
        refreshButton.disabled = off;
        refreshButton.setAttribute("aria-busy", String(refreshing));
        refreshTip.dataset.tip = off ? locked! : t("routeRefresh");
        here.set({ title: t("providerThisMacGroup"), online: true, sayOnline: false });
        planRow.update({ title: t(ownPlan), hint: t("routeFromHere"), checked: selected === "plan", disabled: off });
        renderProviderRows();
        renderDeviceGroups(current, selected, off);
        renderHubGroups(current, selected, off);
        const servers = providers.servers();
        setOpen(noProviders, servers.length === 0);
        for (const entry of servers) {
          const reason = providerOff(current, entry);
          const checked = selected === routeKey({ kind: "provider", server: entry.id });
          const { row } = providerRows.get(entry.id)!;
          // A server that is off is used by nobody. It keeps its power button and hides its models until it is on.
          row.update({
            title: entry.name,
            hint: t(reason ? providerOffHints[reason] ?? reason : entry.on ? "routeKeyHere" : "routeOff"),
            checked,
            disabled: off || reason !== undefined || !entry.on,
            tip: off ? undefined : reason ? t(reason === "providerNeedsCode" ? "providerOnlyCode" : reason)
              : entry.on ? undefined : t("providerOff"),
            warning: checked && (reason !== undefined || !entry.on),
            models: entry.on,
          });
          // The gateway of this Mac: a server that needs a key it does not have cannot start.
          const busy = providers.busy(entry.id);
          const powerOff = entry.on ? undefined : providers.powerBlocked(entry);
          row.power.set({
            on: entry.on, busy,
            disabled: off || busy || powerOff !== undefined,
            label: powerLabel(entry.on, entry.name),
            tip: off ? locked : powerOff ? t(powerOff) : undefined,
          });
        }
        // A route that no option shows says what is missing.
        // A saved route to a server or a Pass-through that is off says so: off means off for everyone.
        const planShared = route.kind === "devicePlan" ? sharedCache.get(route.device) : undefined;
        const unseen: Message | undefined = route.kind === "hubPassThrough" || route.kind === "hubProvider" || route.kind === "hubClaudePlan" ? hubRouteUnseen(route)
          : route.kind === "devicePlan"
          ? deviceRouteUnseen(route) ?? (planShared && planShared !== "failed" && !planShared.passThrough ? "passThroughOffOn" : undefined)
          : route.kind === "deviceProvider" ? deviceRouteUnseen(route) ?? (shared && !shared.on ? "providerOffOn" : undefined)
              : route.kind === "provider" && !server ? "providerChoose"
                : route.kind === "provider" && server && !server.on ? "providerOff" : undefined;
        // Connections that keep failing on their way to the device say so, so a failure is never silent.
        const trouble = unseen ? undefined : troubleText(current);
        if (unseen) routeNote.textContent = reasonText(current, unseen);
        else if (trouble) routeNote.textContent = trouble;
        setOpen(routeNoteWrap, unseen !== undefined || trouble !== undefined);
        for (const node of [state, cardState]) {
          // A card shows only a missing tool. The modal says Installed too.
          node.hidden = !installs || custom || (node === cardState && present);
          if (node.dataset.present === String(present)) continue;
          node.dataset.present = String(present);
          node.replaceChildren(...[present && icon("check"),
            host.translate(present ? "proxyInstalled" : "proxyMissing")].filter(Boolean) as (Node | string)[]);
          host.refreshIcons();
        }
        for (const { input } of [quick, cardQuick]) {
          input.checked = current.quickStart;
          input.disabled = !present || locked !== undefined;
        }
        for (const input of variantInputs) {
          input.disabled = locked !== undefined;
          const value = input.value as ProxyApp["variant"];
          const label = input.parentElement!;
          const mark = label.querySelector<HTMLElement>(".form-state")!;
          // Until the check answers, a form says nothing about itself.
          const state = !installs ? "unknown" : installed(current, value) ? "present" : "missing";
          mark.dataset.state = state;
          const hint = host.translate(variantHints[value]);
          const words = state === "unknown" ? hint
            : `${hint} · ${host.translate(state === "present" ? "formInstalled" : "formMissing")}`;
          label.dataset.tip = words;
          input.setAttribute("aria-label", words);
        }
        for (const [button, name] of [[edit, "edit"], [remove, "remove"]] as const) {
          if (!button) continue;
          button.disabled = locked !== undefined;
          lock(button, host.translate(name));
        }
        open.update(current);
        cardOpen.update(current);
        if (setIcon(copy, copiedApp === current.id ? "check" : "copy")) host.refreshIcons();
        // The modal keeps the panel it shows while it closes.
        panel.hidden = subject?.kind !== "app" || subject.id !== current.id;
        // A built-in tool with a provider opens through Lazy Worker, so its command is not used then.
        const opensWith = custom ? undefined : route.kind === "provider" ? server : route.kind === "hubClaudePlan"
          ? { name: host.translate("routeHubClaudePlan").replace("{hub}", () => hubName(route.hub)) } : shared;
        const providerOpens = opensWith !== undefined;
        // Through the Pass-through of a device, the command runs with a proxy of its launch, whose key only it gets.
        const throughDevice = route.kind === "devicePlan" || route.kind === "hubPassThrough";
        // A desktop app cannot send a key, so its proxy takes none and lives only while the app runs.
        const desktopForm = isBuiltIn(current) && current.variant === "app";
        commandNote.hidden = !providerOpens && !throughDevice;
        if (opensWith) {
          commandNote.textContent = t("clientProviderLaunch").replace("{tool}", title(current)).replace("{provider}", () => opensWith.name);
        } else if (throughDevice) {
          commandNote.textContent = t(desktopForm ? "clientPassThroughAppLaunch" : "clientPassThroughLaunch")
            .replace("{device}", () => route.kind === "hubPassThrough" ? hubName(route.hub) : deviceName((route as { device: string }).device))
            .replace("{tool}", () => title(current));
        }
        // The line is the one the route runs, as the app builds it: `•••` stands for a key, `<port>` for a port of each launch.
        if (modalOpen && subject?.kind === "app" && subject.id === current.id) readLine(current);
        const known = commandLines.get(current.id);
        const fresh = known?.signature === lineSignature(current) ? known : undefined;
        const lineText = fresh?.line?.line ?? (fresh?.error ? reasonText(current, fresh.error) : command(current));
        if (code.textContent !== lineText) code.textContent = lineText;
        code.toggleAttribute("data-muted", fresh?.line === undefined);
        code.hidden = editing;
        if (!editing) field.value = command(current);
        field.hidden = !editing;
        const deleting = isOpen && deletingApp === current.id;
        const advancedOpen = subject?.kind === "app" && subject.id === current.id && (advancedApp === current.id || editing || deleting);
        advancedButton.setAttribute("aria-expanded", String(advancedOpen));
        advanced.toggleAttribute("data-open", advancedOpen);
        advanced.inert = !advancedOpen;
        // A route with a key copies a line with a key of its own. A desktop app through a device cannot use one.
        const keyed = route.kind !== "plan";
        const copyOff: Message | undefined = locked !== undefined ? undefined : throughDevice && desktopForm ? "copyNeedsCode"
          : keyed ? blocked(current) : undefined;
        copy.disabled = locked !== undefined || copyOff !== undefined;
        copyTip.dataset.tip = locked ?? (copyOff ? reasonText(current, copyOff) : host.translate(keyed ? "copyKeyedLine" : "copyLine"));
        copy.setAttribute("aria-label", host.translate(keyed ? "copyKeyedLine" : "copyLine"));
        viewLinks.hidden = editing || deleting;
        // The copied lines of this tool, newest first. Each one ends with Revoke, its idle time, or its route.
        const own = copies.filter(entry => entry.app === current.id).sort((a, b) => b.at - a.at);
        const copiesKey = JSON.stringify([own, document.documentElement.lang]);
        if (copyList.dataset.copies !== copiesKey) {
          copyList.dataset.copies = copiesKey;
          copyList.replaceChildren(...own.map(entry => {
            const revoke = h("button", {
              type: "button", class: "icon-button tip danger", "data-action": "revoke-copy", "data-app": current.id, "data-copy": entry.id,
              "data-tip": host.translate("copyRevokeOne"), "aria-label": host.translate("copyRevokeOne"),
            }, icon("shield-off"));
            return h("li", {},
              h("span", { class: "setting-note" }, host.translate("copiedLineAt").replace("{time}", () => formatMoment(entry.at, document.documentElement.lang))),
              revoke);
          }));
          host.refreshIcons();
        }
        setOpen(copyBlock, own.length > 0);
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
      host.translate("open"), host.translate("proxyInstalled"), host.translate("variantApp"), host.translate("proxyBuiltIn"),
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
    claudePlan.setOpen(modalOpen && subject?.kind === "plan");
    claudePlan.render();
    addButton.setAttribute("aria-expanded", String(modalOpen && subject?.kind === "add"));
    if (!subject) return;
    if (subject.kind === "plan") {
      const heading = claudePlan.heading();
      modalTitle.textContent = heading.title;
      modalNote.textContent = heading.note;
      modalNote.hidden = false;
      modalLock.hidden = true;
      serverSettings.hidden = true;
      addForm.hidden = true;
      sync("modal", [subject], () => modalIcon.replaceChildren(anyIcon("claude")));
      return;
    }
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
    const builtIn = subject.kind === "server" || (app !== undefined && defaultCommand(app) !== undefined);
    modalTitle.textContent = app?.name ?? host.translate(subject.kind === "server" ? "proxyPassThrough" : "proxyAddCommand");
    modalNote.textContent = builtIn ? host.translate(subject.kind === "server" ? "proxyPassThroughBuiltIn" : "proxyBuiltIn") : "";
    modalNote.hidden = !builtIn;
    modalLock.hidden = !builtIn;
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
      advancedApp = undefined;
    }
    modalOpen = next !== undefined;
    // The provider form keeps nothing typed in it once it closes or shows something else.
    if (next?.kind !== "provider") providers.discard();
    if (next?.kind !== "plan") claudePlan.discard();
    else void claudePlan.refresh();
    editingApp = undefined;
    deletingApp = undefined;
    addIcons.hidden = true;
    addIconButton.setAttribute("aria-expanded", "false");
    modal.toggleAttribute("data-open", modalOpen);
    modal.inert = !modalOpen;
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
    watchDevices(showsRoute && locked === undefined);
    if (next?.kind === "add") resetAdding();
    renderLists();
    if (next?.kind === "provider") providers.focus();
    else if (next?.kind === "plan") claudePlan.focus();
    else if (next) (next.kind === "add" ? addName : modalClose).focus();
    else if (!view.hidden) {
      const back = previous?.isConnected && !previous.closest("[data-leaving]") ? previous
        : !addButton.disabled && !clientPanel.hidden ? addButton : view.querySelector<HTMLElement>("h1");
      back?.focus({ preventScroll: true });
    }
  }

  function renderLists(): void {
    if (!settings) return;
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
    if (settings?.role !== "server") return;
    void providers.refreshLog().then(renderLists);
    if (!running) return;
    void desktop.getProxyPeers().catch(() => []).then(current => {
      peers = current;
      renderLists();
    });
  }

  function refreshEnvironment(): void {
    void desktop.detectProxyApps().catch(() => ({ claudeCode: false, claudeApp: false, codexCode: false, codexApp: false })).then(current => {
      installs = current;
      renderLists();
    });
    if (devicesAsked && settings?.role === "client") void refreshDevices(false);
  }

  function findApp(target: EventTarget | null): { action: string; app: ProxyApp } | undefined {
    const control = target instanceof Element ? target.closest<HTMLElement>("[data-action]") : null;
    const app = settings?.apps.find(entry => entry.id === (control?.dataset.app ?? "claude"));
    return control && app ? { action: control.dataset.action!, app } : undefined;
  }

  function act(event: Event): void {
    const found = findApp(event.target);
    if (!found) return;
    const { action, app } = found;
    const control = event.target as HTMLInputElement;
    // A switch or radio reports its new value in `change`. Rendering on its click would undo it first.
    if (event.type === "click" && ["quick", "variant", "route"].includes(action)) return;
    // Every one of these saves the list of clients, which only the person at that device may change.
    const saving = ["quick", "variant", "route", "edit", "delete", "confirm-delete", "save", "copy", "revoke-copy"];
    if (locked && saving.includes(action)) return;
    if (event.type === "change") {
      if (action === "quick") updateApp(app.id, current => ({ ...current, quickStart: control.checked }));
      // The saved command belongs to the variant it was written for. A desktop app cannot read a provider's address,
      // so it keeps only its plan, from this Mac or through the Pass-through of a device.
      if (action === "variant") {
        const variant = control.value as ProxyApp["variant"];
        updateApp(app.id, current => ({
          ...current, variant, command: null,
          route: variant === "app" && current.route.kind !== "devicePlan" && current.route.kind !== "hubPassThrough" ? { kind: "plan" } : current.route,
        }));
      }
      // Another provider starts from its own models.
      const route = action === "route" ? routeFromKey(control.value) : undefined;
      if (route) updateApp(app.id, current => ({ ...current, route, models: noClientModels }));
      return;
    }
    if (action === "open") void launch(app);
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
      setModal({ kind: "app", id: app.id }, (event.target as Element).closest<HTMLElement>("[data-action]")!);
      return;
    }
    if (action === "advanced") advancedApp = advancedApp === app.id ? undefined : app.id;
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
  for (const input of roleInputs) {
    input.addEventListener("change", () => {
      if (input.checked) host.update(current => ({ ...current, role: input.value as ProxySettings["role"] }));
    });
  }
  port.addEventListener("change", () => {
    const value = port.valueAsNumber;
    if (Number.isInteger(value) && value >= 1024 && value <= 65535) host.update(current => ({ ...current, port: value }));
    else port.value = String(settings?.port ?? "");
  });
  for (const container of [apps, appPanels]) {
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
    setModal(undefined);
  }).observe(view, { attributes: true, attributeFilter: ["hidden"] });
  document.addEventListener("pointerdown", event => {
    if (addIcons.hidden || (event.target instanceof Node && addIconButton.parentElement!.contains(event.target))) return;
    addIcons.hidden = true;
    addIconButton.setAttribute("aria-expanded", "false");
  });
  addButton.addEventListener("click", () => setModal({ kind: "add" }, addButton));
  passthroughOpen.addEventListener("click", () => setModal({ kind: "server" }, passthroughOpen));
  modalClose.addEventListener("click", () => setModal(undefined));
  modal.addEventListener("pointerdown", event => {
    if (event.target === modal) setModal(undefined);
  });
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
      variant: "code",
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
    logPanel.toggleAttribute("data-open", open);
    logPanel.inert = !open;
    logToggle.setAttribute("aria-expanded", String(open));
    renderLists();
    if (open) logClose.focus();
    else if (!view.hidden && previous?.isConnected) previous.focus();
  }
  logToggle.addEventListener("click", () => setLogOpen(true));
  logClose.addEventListener("click", () => setLogOpen(false));
  logPanel.addEventListener("pointerdown", event => {
    if (event.target === logPanel) setLogOpen(false);
  });
  // Escape closes the top layer only: the list window, then the icon picker, then the modal.
  document.addEventListener("keydown", event => {
    if (event.key !== "Escape") return;
    if (logOpen) setLogOpen(false);
    else if (!addIcons.hidden) {
      addIcons.hidden = true;
      addIconButton.setAttribute("aria-expanded", "false");
      addIconButton.focus();
    } else if (modalOpen) setModal(undefined);
  });
  // The server's card in Tools leads to the server, whatever role was showing last.
  serverCard.addEventListener("click", event => {
    if (!(event.target as Element).closest(".tool-row-link") || settings?.role === "server" || locked) return;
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
      roles.dataset.selection = current.role;
      for (const input of roleInputs) {
        input.checked = input.value === current.role;
        input.disabled = !enabled || locked !== undefined;
      }
      lock(roles);
      lock(port.closest<HTMLElement>(".setting-row")!);
      lock(addButton);
      serverSettings.toggleAttribute("data-locked", locked !== undefined);
      roleCaption.textContent = host.translate(current.role === "server" ? "roleServerCaption" : "roleClientCaption");
      addName.placeholder = host.translate("proxyName");
      addCommand.placeholder = host.translate("proxyCommand");
      serverPanel.hidden = current.role !== "server";
      clientPanel.hidden = current.role !== "client";
      for (const field of [port, addButton]) field.disabled = !enabled || locked !== undefined;
      if (document.activeElement !== port) port.value = String(current.port);
      refreshPeers();
      providers.render(host.providerLockTip?.());
      if (!claudePlanRead && locked === undefined) {
        claudePlanRead = true;
        void claudePlan.refresh();
      }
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
