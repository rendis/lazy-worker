import {
  desktop, noClientModels, type ClientModels, type ClientRoute, type DeviceKind, type ProviderLogEntry, type ProviderModels,
  type ProviderServerState, type ProxyApp, type ProxyInstalls, type ProxyLogEntry, type ProxyNetwork, type ProxyPeer, type ProxySettings,
  type ProviderModelList, type RemoteDevice, type SharedProviders, type SharedProviderServer,
} from "./desktop";
import { formatBytes } from "./files";
import type { Message } from "./messages";
import { mountStatus } from "./modules";
import { errorKey, infoTip, ModelPicker, mountProviders } from "./providers";
import { flowText } from "./motion";
import { isLinkError } from "./remote";
import { age, formatMoment, type AgeUnit } from "./time";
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

const proxyEnvironment = "HTTPS_PROXY=http://{server} HTTP_PROXY=http://{server} NO_PROXY=localhost,127.0.0.1,::1";
const chromiumProxy = '--args --proxy-server="http://{server}" --proxy-bypass-list="localhost;127.0.0.1;::1"';
/** A built-in tool opens straight from this Mac, or through a Pass-through. */
type Way = "direct" | "passThrough";
// Keep these equal to `src-tauri/src/proxy/apps.rs`.
const builtInCommands: Record<string, Record<ProxyApp["variant"], Record<Way, string>>> = {
  claude: {
    app: { passThrough: `open -a Claude ${chromiumProxy}`, direct: "open -a Claude" },
    code: { passThrough: `${proxyEnvironment} claude`, direct: "claude" },
  },
  codex: {
    app: {
      passThrough: `open -b com.openai.codex --env HTTPS_PROXY=http://{server} --env HTTP_PROXY=http://{server} --env NO_PROXY=localhost,127.0.0.1,::1 ${chromiumProxy}`,
      direct: "open -b com.openai.codex",
    },
    code: { passThrough: `${proxyEnvironment} codex`, direct: "codex" },
  },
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
    case "passThrough": return "passThrough";
    case "provider": return `provider:${route.server}`;
    case "devicePlan": return `device:${route.device}`;
    case "deviceProvider": return `device:${route.device}:${route.server}`;
  }
}

/** The routes a radio can offer now. The Pass-through of a device comes with step 4. */
function routeFromKey(key: string): ClientRoute | undefined {
  if (key === "plan" || key === "passThrough") return { kind: key };
  if (key.startsWith("provider:")) return { kind: "provider", server: key.slice("provider:".length) };
  const [word, device, server, ...rest] = key.split(":");
  if (word === "device" && device && server && rest.length === 0) return { kind: "deviceProvider", device, server };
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
  ok: "logOk", denied: "logDenied", blocked: "logBlocked", unreachable: "logUnreachable", invalid: "logInvalid",
};
const listPreview = 3;
const maxAllowed = 64;
type WindowMode = "log" | "access" | "peers";
const windowTitles: Record<WindowMode, Message> = { log: "proxyLog", access: "proxyAccess", peers: "proxyPeers" };
const serverAddressPattern = /^[A-Za-z0-9.\-[\]:]+:\d{1,5}$/;
/** A server address uses only these signs, so the fields drop any other as the user types. */
const addressSigns = /[^A-Za-z0-9.\-[\]:]/g;
const ageMessages: Record<AgeUnit, Message> = {
  seconds: "secondsAgo", minutes: "minutesAgo", hours: "hoursAgo", days: "daysAgo",
};
const ipv4 = /^(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)$/;

/** The modal shows one card's settings: the built-in server, a client tool, or the form that adds one. */
type Subject = { kind: "server" } | { kind: "app"; id: string } | { kind: "add" } | { kind: "provider" };
type LogRow = { kind: "proxy"; entry: ProxyLogEntry } | { kind: "provider"; entry: ProviderLogEntry };

type Host = {
  translate(key: Message): string;
  quickStartHint(): string;
  update(apply: (settings: ProxySettings) => ProxySettings): void;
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

export function mountProxy(host: Host) {
  const element = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
  const view = document.querySelector<HTMLElement>('[data-module-view="proxy"]')!;
  const roles = element("proxy-roles");
  const roleInputs = roles.querySelectorAll<HTMLInputElement>("input");
  const roleCaption = element("proxy-role-caption");
  const serverPanel = element("proxy-server");
  const serverSettings = element("proxy-server-settings");
  const clientPanel = element("proxy-client");
  const addresses = element("proxy-addresses");
  const port = element<HTMLInputElement>("proxy-port");
  const accessNote = element("proxy-access-note");
  const allowed = element("proxy-allowed");
  const allowForm = element<HTMLFormElement>("proxy-allow-form");
  const allow = element<HTMLInputElement>("proxy-allow");
  const peerList = element("proxy-peers");
  const logCount = element("proxy-log-count");
  const logToggle = element<HTMLButtonElement>("proxy-log-toggle");
  const logPanel = element("proxy-log-window");
  const logTip = element("proxy-log-tip");
  const logWindowCount = element("proxy-log-window-count");
  const logClose = element<HTMLButtonElement>("proxy-log-close");
  const windowTitle = element("proxy-log-title");
  const windowNote = element("proxy-window-note");
  const logList = element("proxy-log");
  const serverAddress = element<HTMLInputElement>("proxy-server-address");
  const serverState = element("proxy-server-state");
  const apps = element("proxy-apps");
  const addButton = element<HTMLButtonElement>("proxy-add-button");
  const addForm = element<HTMLFormElement>("proxy-add-form");
  const addIconButton = element<HTMLButtonElement>("proxy-add-icon");
  const addIcons = element("proxy-add-icons");
  const addName = element<HTMLInputElement>("proxy-add-name");
  const addCommand = element<HTMLInputElement>("proxy-add-command");
  const passthroughOpen = element<HTMLButtonElement>("proxy-passthrough-open");
  const passthroughPort = element("proxy-passthrough-port");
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
  let network: ProxyNetwork = { hostname: null, addresses: [] };
  let peers: ProxyPeer[] = [];
  let log: ProxyLogEntry[] = [];
  let windowMode: WindowMode | undefined;
  let windowTrigger: HTMLElement | undefined;
  let allowInvalid = false;
  let peersRequested = 0;
  let installs: ProxyInstalls | undefined;
  let reachable: boolean | undefined;
  let checkedAddress: string | undefined;
  /** What the modal shows. It keeps its content while it closes, so only `modalOpen` changes then. */
  let subject: Subject | undefined;
  let modalOpen = false;
  let modalTrigger: HTMLElement | undefined;
  let editingApp: string | undefined;
  let launchedApp: string | undefined;
  let copiedApp: string | undefined;
  let deletingApp: string | undefined;
  let serverRequested = false;
  let copied: string | undefined;
  let addIcon = customIcons[0];
  let addressDelay: number | undefined;
  let typedAddress: string | undefined;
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
  /** The provider servers of other devices whose power change runs, as `device server`. */
  const remotePending = new Set<string>();
  /** What the row of a provider server of another device says under it: that it still waits, or why a change failed. */
  const remoteNotes = new Map<string, string>();
  /** The full model lists of provider servers of other devices, as `device server`, read while the modal shows. */
  const remoteModels = new Map<string, ProviderModelList | "loading" | "failed">();
  /** True while the refresh button of the route list reads every device again. */
  let refreshing = false;

  async function readShared(id: string): Promise<void> {
    try {
      sharedCache.set(id, await desktop.remoteSharedProviders(id));
    } catch (error) {
      if (isLinkError(error)) deviceOnline.set(id, false);
      else if (!sharedCache.has(id) || sharedCache.get(id) === "failed") sharedCache.set(id, "failed");
    }
    renderLists();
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
    const overview = await desktop.getDevices().catch(() => undefined);
    if (!overview) return;
    pairedDevices = overview.devices;
    devicesLoaded = true;
    for (const id of [...sharedCache.keys()]) if (!pairedDevices.some(device => device.id === id)) sharedCache.delete(id);
    for (const device of pairedDevices) {
      if (device.online !== null && !deviceOnline.has(device.id)) deviceOnline.set(device.id, device.online);
    }
    renderLists();
    await Promise.all(pairedDevices.map(device => checkDevice(device.id, reread)));
  }

  /** The refresh button of the route list: every device and its provider servers again. Its spinner shows at least a moment. */
  async function refreshRoutes(): Promise<void> {
    if (refreshing || locked !== undefined) return;
    refreshing = true;
    for (const [key, list] of remoteModels) if (list !== "loading") remoteModels.delete(key);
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
    const key = `${device} ${server.id}`;
    if (remotePending.has(key)) return;
    remotePending.add(key);
    remoteNotes.delete(key);
    renderLists();
    const waiting = window.setTimeout(() => {
      remoteNotes.set(key, host.translate("routePowerWaiting").replace("{device}", () => deviceName(device)));
      renderLists();
    }, waitNote);
    try {
      await desktop.remoteSetProviderActive(device, server.id, !server.on);
      window.clearTimeout(waiting);
      remoteNotes.delete(key);
    } catch (error) {
      window.clearTimeout(waiting);
      // A long wait is no sign that the device went away: it answered its checks.
      if (isLinkError(error) && error !== "sshTimeout") deviceOnline.set(device, false);
      remoteNotes.set(key, host.translate(errorKey(error, "providerStartFailed")));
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
    }, devicePoll) : undefined;
  }

  function onlineOf(id: string): boolean | undefined {
    return deviceOnline.get(id);
  }

  /** The provider server of a device that a route names, while this Mac knows what that device shares. */
  function sharedOf(route: ClientRoute): SharedProviderServer | undefined {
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
    return builtInCommands[app.id]?.[app.variant][app.route.kind === "passThrough" ? "passThrough" : "direct"];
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

  function resolved(app: ProxyApp): string {
    return command(app).split("{server}").join(settings!.server.trim() || "{server}");
  }

  function installed(app: ProxyApp): boolean {
    if (app.id === "claude") return Boolean(app.variant === "app" ? installs?.claudeApp : installs?.claudeCode);
    if (app.id === "codex") return Boolean(app.variant === "app" ? installs?.codexApp : installs?.codexCode);
    return true;
  }

  /** A command needs the server address only when it goes through the Pass-through and names it. */
  function needsServer(app: ProxyApp): boolean {
    return app.route.kind === "passThrough" && command(app).includes("{server}") && !hasServer();
  }

  /** Why a tool cannot open now. The Open button shows it as its tooltip. */
  function blocked(app: ProxyApp): Message | undefined {
    if (!installed(app)) return "proxyNotDetected";
    const { route } = app;
    if (route.kind === "devicePlan") return "routeNotYet";
    if (route.kind === "deviceProvider") {
      // Opening with a provider of another device spends the key of that device, so only the person here does it.
      if (locked) return "localOnly";
      if (isBuiltIn(app) && app.variant === "app") return "providerNeedsCode";
      if (!isBuiltIn(app) && command(app).includes("{server}")) return "proxyDirectNamesServer";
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
      // A provider leaves from this Mac, so nothing fills in a Pass-through address.
      if (!isBuiltIn(app) && command(app).includes("{server}")) return "proxyDirectNamesServer";
      return;
    }
    if (route.kind === "plan" && command(app).includes("{server}")) return "proxyDirectNamesServer";
    if (needsServer(app)) return "proxyNeedsServer";
  }

  function hasServer(): boolean {
    return serverAddressPattern.test(settings!.server.trim());
  }

  function updateApp(id: string, change: (app: ProxyApp) => ProxyApp): void {
    host.update(current => ({ ...current, apps: current.apps.map(app => app.id === id ? change(app) : app) }));
  }

  async function launch(app: ProxyApp): Promise<void> {
    if (!installed(app)) return;
    const reason = blocked(app);
    if (reason === "proxyNeedsServer") {
      // Start selected reaches this point for a marked tool without a server address.
      serverRequested = true;
      host.fail("proxyServerMissing");
      renderLists();
      return;
    }
    if (reason) {
      host.fail(reason === "providerOffOn" ? "providerOff" : reason);
      return;
    }
    try {
      if (app.route.kind === "provider" || app.route.kind === "deviceProvider") {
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

  function elapsed(seconds: number): string {
    const { value, unit } = age(seconds);
    return host.translate(ageMessages[unit]).replace("{n}", String(value));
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
        if (reason) {
          root.dataset.tip = reasonText(current, reason);
          button.setAttribute("aria-description", reasonText(current, reason));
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
    return route.kind === "deviceProvider" ? text.replace("{device}", () => deviceName(route.device)) : text;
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

  function renderAddresses(): void {
    const targets = [network.hostname, ...network.addresses].filter((host): host is string => Boolean(host))
      .map(host => `${host}:${settings!.port}`);
    sync("addresses", [targets, copied, host.translate("copy")], () => {
      addresses.replaceChildren(...(targets.length ? targets.map(target => h("div", { class: "proxy-address" },
        h("code", {}, target),
        h("button", {
          type: "button", class: "icon-button", "data-copy": target, "aria-label": `${host.translate("copy")} ${target}`,
        }, icon(copied === target ? "check" : "copy")),
      )) : [h("span", { class: "setting-note" }, host.translate("proxyNoAddress"))]));
    });
  }

  function moreButton(mode: WindowMode, hidden: number): HTMLElement {
    return h("button", { type: "button", class: "text-link", "data-window": mode },
      host.translate("moreCount").replace("{count}", String(hidden)));
  }

  function allowedItem(address: string): HTMLElement {
    return h("li", {},
      h("span", {}, address),
      h("button", {
        type: "button", "data-remove": address,
        "aria-label": host.translate("removeAddress").replace("{address}", address),
      }, icon("x")));
  }

  function peerItem(peer: ProxyPeer): HTMLElement {
    const active = peer.connections > 0;
    const allowed = settings!.allowed.includes(peer.address);
    // The server always admits its own computer, so that one needs no entry.
    const allowable = ipv4.test(peer.address) && !peer.address.startsWith("127.");
    const label = host.translate(allowed ? "proxyAllowed" : "proxyAllowPeer");
    return h("li", { class: "proxy-peer", "data-active": active },
      h("span", { class: "proxy-peer-name" }, peer.name ?? peer.address),
      peer.name ? h("span", { class: "setting-note" }, peer.address) : false,
      h("span", { class: "setting-note proxy-peer-activity" }, active
        ? host.translate("proxyPeerActive").replace("{count}", String(peer.connections))
        : elapsed(peer.idleSeconds)),
      allowable && h("span", { class: "tip", "data-tip": label },
        h("button", {
          type: "button", class: "icon-button", "data-allow": peer.address, "aria-label": `${label} ${peer.address}`,
          disabled: allowed || settings!.allowed.length >= maxAllowed,
        }, icon(allowed ? "check" : "plus"))));
  }

  function renderAccess(): void {
    const list = settings!.allowed;
    accessNote.textContent = host.translate(
      allowInvalid ? "proxyInvalidAddress" : list.length ? "proxyAccessLimited" : "proxyAccessOpen");
    accessNote.toggleAttribute("data-warning", allowInvalid || list.length === 0);
    if (allowInvalid) allow.setAttribute("aria-invalid", "true");
    else allow.removeAttribute("aria-invalid");
    sync("allowed", [list, host.translate("moreCount")], () => {
      allowed.replaceChildren(...list.slice(0, listPreview).map(allowedItem),
        list.length > listPreview && h("li", { class: "list-more" }, moreButton("access", list.length - listPreview)) || "");
    });
  }

  function renderPeers(): void {
    sync("peers", [running, peers, settings!.allowed, host.translate("proxyPeerIdle")], () => {
      if (!running || peers.length === 0) {
        peerList.replaceChildren(h("li", { class: "setting-note" },
          host.translate(running ? "proxyPeersNone" : "proxyPeersOff")));
        return;
      }
      peerList.replaceChildren(...peers.slice(0, listPreview).map(peerItem),
        peers.length > listPreview && h("li", { class: "list-more" }, moreButton("peers", peers.length - listPreview)) || "");
    });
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
    return h("li", { class: "proxy-log-entry", "data-outcome": entry.outcome },
      h("time", {}, formatMoment(entry.time, language)),
      h("span", {}, entry.peer),
      h("span", { class: "proxy-log-target" }, entry.target || "—"),
      h("span", { class: "proxy-log-outcome" }, host.translate(logOutcomes[entry.outcome])));
  }

  /** The requests of the Pass-through and of the provider servers, newest first. */
  function logRows(): LogRow[] {
    return [
      ...log.map((entry): LogRow => ({ kind: "proxy", entry })),
      ...providers.log().map((entry): LogRow => ({ kind: "provider", entry })),
    ].sort((a, b) => b.entry.time - a.entry.time);
  }

  /** The Pass-through or a provider server runs, so requests can arrive. */
  function serving(): boolean {
    return running || providers.anyOn();
  }

  /** One window over the view lists what a row cannot hold: requests, allowed addresses, or computers. */
  function renderWindow(): void {
    const rows = logRows();
    const count = !serving() ? "" : host.translate("proxyLogCount").replace("{count}", String(rows.length));
    logCount.textContent = count;
    logTip.dataset.tip = locked ?? host.translate("proxyLogShow");
    logToggle.disabled = locked !== undefined;
    const mode = windowMode;
    if (!mode) return;
    const items = { log: rows, access: settings!.allowed, peers }[mode];
    windowTitle.textContent = host.translate(windowTitles[mode]);
    logWindowCount.textContent = mode === "log" ? count : String(items.length);
    windowNote.textContent = mode === "log" ? host.translate("proxyLogNote")
      : mode === "access" ? host.translate(items.length ? "proxyAccessLimited" : "proxyAccessOpen") : "";
    windowNote.hidden = windowNote.textContent === "";
    sync("window", [mode, serving(), items, settings!.allowed, host.translate("logOk")], () => {
      logList.dataset.mode = mode;
      if (items.length === 0) {
        const empty: Message = mode === "access" ? "proxyAccessOpen"
          : mode === "peers" ? (running ? "proxyPeersNone" : "proxyPeersOff") : serving() ? "proxyLogEmpty" : "proxyLogOff";
        logList.replaceChildren(h("li", { class: "setting-note" }, host.translate(empty)));
        return;
      }
      logList.replaceChildren(...(mode === "log" ? rows.map(logItem)
        : mode === "access" ? settings!.allowed.map(allowedItem) : peers.map(peerItem)));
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
  function deviceRouteUnseen(route: Extract<ClientRoute, { kind: "deviceProvider" }>): Message | undefined {
    if (locked !== undefined) return "routeDeviceHidden";
    if (devicesLoaded && !pairedDevices.some(device => device.id === route.device)) return "routeDeviceGone";
    const cached = sharedCache.get(route.device);
    if (cached && cached !== "failed" && !sharedOf(route)) return "providerNotShared";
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
      return h("label", { class: "tip", "data-tip": hint }, input,
        h("span", { "aria-hidden": "true" }, icon(variantIcons[value]), variantLabels[value]));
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
    const restore = !custom && tipButton("restore", app, "rotate-ccw", "restore");
    const edit = tipButton("edit", app, "pencil", "edit");
    const remove = custom && tipButton("delete", app, "trash-2", "remove", "danger");
    const viewLinks = h("span", { class: "proxy-app-links" }, copyTip, edit, restore, remove);
    const editLinks = h("span", { class: "proxy-app-links", hidden: true },
      tipButton("save", app, "check", "save", "confirm"), tipButton("cancel", app, "x", "cancel"));
    // Deleting asks first, in the same place, because it cannot be undone.
    const confirmLinks = h("span", { class: "proxy-app-links proxy-delete-confirm", hidden: true },
      h("span", { class: "setting-note" }, host.translate("proxyDeleteConfirm")),
      tipButton("confirm-delete", app, "trash-2", "remove", "danger"), tipButton("cancel", app, "x", "cancel"));
    const hint = h("p", { class: "setting-note proxy-command-hint", hidden: true }, host.translate("proxyCommandHint"));
    const t = host.translate;
    const toolKind = kind(app);

    // The server address belongs to a typed Pass-through. It is the same setting as the Server row of Client.
    const addressId = `proxy-server-address-${app.id}`;
    const addressInput = h("input", {
      class: "field", id: addressId, type: "text", autocomplete: "off", spellcheck: "false", placeholder: "studio.local:8899",
      "data-server-address": true, "aria-describedby": `${addressId}-note`,
    });
    const addressState = h("span", { class: "proxy-state", role: "status", "data-tone": "idle" });
    const addressNote = h("p", { class: "setting-note client-address-note", id: `${addressId}-note` });
    const addressNoteWrap = h("div", { class: "collapse", inert: true }, h("div", {}, addressNote));
    const addressLine = h("div", { class: "setting-row client-address" },
      icon("server"),
      h("label", { class: "setting-label", for: addressId }, t("clientAddress")),
      h("div", { class: "proxy-server-entry" }, addressState, addressInput));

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
    type DeviceGroup = {
      signature: string; group: ReturnType<typeof routeGroup>; none: HTMLElement; noneWrap: HTMLElement;
      rows: Map<string, { signature: string; row: PowerRow }>;
    };
    const deviceGroups = new Map<string, DeviceGroup>();
    // Temporary: a typed Pass-through address heads its own group. Step 4 replaces it with paired devices found over SSH.
    const typed = routeGroup("server", "passThrough");
    const typedRow = routeOption(app, "passThrough", appIcon(app));
    typed.options.append(typedRow.root);
    const typedWrap = h("div", { class: "collapse", inert: true }, h("div", {}, typed.root));
    const routeNote = h("p", { class: "setting-note route-note" });
    const routeNoteWrap = h("div", { class: "collapse", inert: true }, h("div", {}, routeNote));
    const routeList = h("div", { class: "route-list", role: "radiogroup", "aria-labelledby": routeTitleId },
      here.root, deviceBox, typedWrap, routeNoteWrap);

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
          group.options.append(noneWrap);
          if (entry) entry.group.root.replaceWith(group.root);
          else if (!first) enter(group.root);
          entry = { signature, group, none, noneWrap, rows: new Map() };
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
        let previous: Element | undefined;
        for (const server of servers) {
          const root = entry.rows.get(server.id)!.row.root;
          if (previous ? previous.nextElementSibling !== root : entry.group.options.firstElementChild !== root) {
            if (previous) previous.after(root);
            else entry.group.options.prepend(root);
          }
          previous = root;
        }
        // Control on that device lets this Mac use its servers and turn them on or off. Without it they show, dimmed.
        const control = cached && cached !== "failed" ? cached.control : false;
        const needsControl = t("routeNeedsControl").replace("{device}", () => device.name);
        for (const server of servers) {
          const route: ClientRoute = { kind: "deviceProvider", device: device.id, server: server.id };
          const reason = online === false || !control ? undefined : sharedOff(current, server);
          const checked = selected === routeKey(route);
          const pending = `${device.id} ${server.id}`;
          const { row } = entry.rows.get(server.id)!;
          // Off means off for everyone: a server that is off there keeps its power button and hides its models.
          const usable = online !== false && control && reason === undefined;
          const powered = server.on;
          const offThere = (key: Message) => t(key).replace("{device}", () => device.name);
          row.update({
            title: server.name,
            hint: online === false ? t("routeNotAvailable") : !control ? needsControl
              : reason ? t(providerOffHints[reason] ?? reason) : powered ? t("routeKeyThere") : offThere("routeOffOn"),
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
        h("span", { class: "proxy-command-actions" }, viewLinks, editLinks, confirmLinks)),
      addressLine,
      addressNoteWrap));
    const panel = h("div", { class: "proxy-modal-panel", "data-app": app.id, hidden: true },
      variant && h("div", { class: "setting-row" },
        icon("layout-grid"), h("span", { class: "setting-label" }, host.translate("proxyForm")),
        h("span", { class: "proxy-app-meta" }, state, variant)),
      routeHead,
      routeList,
      h("div", { class: "setting-row" },
        icon("zap"), h("span", { class: "setting-label" }, host.translate("quickStart")), quick.root),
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
        const routeDevice = route.kind === "deviceProvider" ? deviceName(route.device) : "";
        const summary = [
          custom ? host.translate("proxyCommand") : variantLabels[current.variant],
          route.kind === "provider" ? server?.name ?? host.translate("providerChoose")
            : route.kind === "deviceProvider"
              ? shared ? host.translate("routeOnDevice").replace("{provider}", () => shared.name).replace("{device}", () => routeDevice) : routeDevice
              : host.translate(custom ? "whoToolShort" : "whoPlanShort"),
          route.kind === "passThrough" && host.translate("routeVia").replace("{place}", settings!.server.trim().replace(/:\d+$/, "") || "?"),
          route.kind === "devicePlan" && host.translate("routeVia").replace("{place}", host.translate("routeOtherDevice")),
        ].filter(Boolean).join(" · ");
        const formKey = JSON.stringify([custom ? "custom" : current.variant, summary]);
        if (form.dataset.form !== formKey) {
          form.dataset.form = formKey;
          form.replaceChildren(icon(custom ? "terminal" : variantIcons[current.variant]), summary);
          host.refreshIcons();
        }
        if (document.activeElement !== addressInput && addressDelay === undefined) addressInput.value = settings!.server;
        addressInput.disabled = !enabled || locked !== undefined;
        lock(addressLine);
        // The state shows once the address has a port. Before that, the note under the field says what is missing.
        const status = serverStatus();
        addressState.hidden = !hasServer();
        addressState.textContent = t(status.key);
        addressState.dataset.tone = status.tone;
        const missing = !hasServer() && route.kind === "passThrough";
        if (missing) addressNote.textContent = t(settings!.server.trim() ? "proxyServerNoPort" : "proxyNeedsServer");
        setOpen(addressNoteWrap, missing);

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
        // Temporary: the typed address stands in for the paired devices of step 4.
        const typedShown = hasServer();
        setOpen(typedWrap, typedShown);
        if (typedShown) {
          typed.set({ title: settings!.server.trim(), online: reachable });
          typedRow.update({ title: t(ownPlan), hint: t("routeThroughPassThrough"), checked: selected === "passThrough", disabled: off });
        }
        // A route that no option shows says what is missing.
        // A saved route to a server that is off says so: off means off for everyone.
        const unseen: Message | undefined = route.kind === "passThrough" && !typedShown ? "routeNeedsAddress"
          : route.kind === "devicePlan" ? "routeNotYet"
            : route.kind === "deviceProvider" ? deviceRouteUnseen(route) ?? (shared && !shared.on ? "providerOffOn" : undefined)
              : route.kind === "provider" && !server ? "providerChoose"
                : route.kind === "provider" && server && !server.on ? "providerOff" : undefined;
        if (unseen) routeNote.textContent = reasonText(current, unseen);
        setOpen(routeNoteWrap, unseen !== undefined);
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
        for (const input of variantInputs) input.disabled = locked !== undefined;
        for (const [button, name] of [[edit, "edit"], [restore, "restore"], [remove, "remove"]] as const) {
          if (!button) continue;
          button.disabled = locked !== undefined || (button === restore && current.command === null);
          lock(button, host.translate(name));
        }
        open.update(current);
        cardOpen.update(current);
        copy.disabled = needsServer(current);
        copyTip.dataset.tip = host.translate(needsServer(current) ? "proxyNeedsServer" : "copyCommand");
        if (setIcon(copy, copiedApp === current.id ? "check" : "copy")) host.refreshIcons();
        // The modal keeps the panel it shows while it closes.
        panel.hidden = subject?.kind !== "app" || subject.id !== current.id;
        // A built-in tool with a provider opens through Lazy Worker, so its command is not used then.
        const opensWith = custom ? undefined : route.kind === "provider" ? server : shared;
        const providerOpens = opensWith !== undefined;
        commandNote.hidden = !providerOpens;
        if (opensWith) {
          commandNote.textContent = t("clientProviderLaunch").replace("{tool}", title(current)).replace("{provider}", () => opensWith.name);
        }
        // A provider of another device gets a gateway of its own on this Mac, at a port chosen at launch.
        code.textContent = server && providerOpens && route.kind === "provider" ? providerLaunch(current, server.on ? String(server.port) : "<port>")
          : providerOpens ? providerLaunch(current, "<port>") : resolved(current);
        code.hidden = editing;
        if (!editing) field.value = command(current);
        field.hidden = !editing;
        const deleting = isOpen && deletingApp === current.id;
        const advancedOpen = subject?.kind === "app" && subject.id === current.id && (advancedApp === current.id || editing || deleting);
        advancedButton.setAttribute("aria-expanded", String(advancedOpen));
        advanced.toggleAttribute("data-open", advancedOpen);
        advanced.inert = !advancedOpen;
        viewLinks.hidden = editing || deleting || providerOpens;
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

  /** What the server address fields say about the saved address. Every field shows the same state. */
  function serverStatus(): { key: Message; tone: string } {
    const address = settings!.server.trim();
    const key: Message = !address ? "proxyServerEmpty" : !hasServer() ? "proxyServerNoPort"
      : reachable === undefined ? "proxyServerChecking" : reachable ? "proxyServerAvailable" : "proxyServerUnreachable";
    const tone = !hasServer() ? (serverRequested || address ? "error" : "idle")
      : reachable === undefined ? "idle" : reachable ? "ok" : "error";
    return { key, tone };
  }

  function renderServerState(): void {
    if (hasServer()) serverRequested = false;
    const { key, tone } = serverStatus();
    serverState.textContent = host.translate(key);
    serverState.dataset.tone = tone;
  }

  /** What Lazy Worker runs for a built-in tool with a provider, without the key. */
  function providerLaunch(app: ProxyApp, port: string): string {
    return app.id === "claude"
      ? `ANTHROPIC_BASE_URL=http://127.0.0.1:${port}/anthropic claude`
      : `codex -c model_provider="lazyworker" -c model_providers.lazyworker.base_url="http://127.0.0.1:${port}/openai/v1"`;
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
    passthroughPort.textContent = `:${settings!.port}`;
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
    }
    watchDevices(showsRoute && locked === undefined);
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

  function renderLists(): void {
    if (!settings) return;
    renderAddresses();
    renderAccess();
    renderPeers();
    renderWindow();
    renderApps();
    renderServerState();
    renderModal();
  }

  function checkServer(force = false): void {
    const address = settings?.server.trim() ?? "";
    if (!force && address === checkedAddress) return;
    checkedAddress = address;
    reachable = undefined;
    if (!address) return;
    void desktop.checkProxyServer(address).catch(() => false).then(result => {
      if (checkedAddress !== address) return;
      reachable = result;
      renderLists();
    });
  }

  function refreshPeers(): void {
    if (!running) {
      peers = [];
      log = [];
    }
    if (locked || view.hidden || settings?.role !== "server" || performance.now() - peersRequested < 900) return;
    peersRequested = performance.now();
    void providers.refreshLog().then(renderLists);
    if (!running) return;
    void desktop.getProxyPeers().catch(() => []).then(current => {
      peers = current;
      renderLists();
    });
    void desktop.getProxyLog().catch(() => []).then(current => {
      log = current;
      renderLists();
    });
  }

  function refreshEnvironment(): void {
    void desktop.getProxyNetwork().catch(() => ({ hostname: null, addresses: [] })).then(current => {
      network = current;
      renderLists();
    });
    void desktop.detectProxyApps().catch(() => ({ claudeCode: false, claudeApp: false, codexCode: false, codexApp: false })).then(current => {
      installs = current;
      renderLists();
    });
    checkServer(true);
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
    const saving = ["quick", "variant", "route", "edit", "restore", "delete", "confirm-delete", "save"];
    if (locked && saving.includes(action)) return;
    if (event.type === "change") {
      if (action === "quick") updateApp(app.id, current => ({ ...current, quickStart: control.checked }));
      // The saved command belongs to the variant it was written for. A desktop app answers with its own plan.
      if (action === "variant") {
        const variant = control.value as ProxyApp["variant"];
        updateApp(app.id, current => ({
          ...current, variant, command: null,
          route: variant === "app" && (current.route.kind === "provider" || current.route.kind === "deviceProvider")
            ? { kind: "plan" } : current.route,
        }));
      }
      // Another provider starts from its own models.
      const route = action === "route" ? routeFromKey(control.value) : undefined;
      if (route) updateApp(app.id, current => ({ ...current, route, models: noClientModels }));
      return;
    }
    if (action === "open") void launch(app);
    if (action === "copy") {
      void desktop.copyText(resolved(app)).then(() => {
        copiedApp = app.id;
        renderLists();
        window.setTimeout(() => {
          if (copiedApp === app.id) copiedApp = undefined;
          renderLists();
        }, 1400);
      }).catch(() => {});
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
    if (action === "restore") updateApp(app.id, current => ({ ...current, command: null }));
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
  allowForm.addEventListener("submit", event => {
    event.preventDefault();
    const address = allow.value.trim();
    allowInvalid = !ipv4.test(address);
    if (!allowInvalid) {
      allowAddress(address);
      allow.value = "";
    }
    renderLists();
  });
  // Only digits and dots can form an IPv4 address, so nothing else reaches the field.
  allow.addEventListener("input", () => {
    const clean = allow.value.replace(/[^0-9.]/g, "").slice(0, 15);
    if (clean !== allow.value) allow.value = clean;
    allowInvalid = false;
    renderLists();
  });
  addresses.addEventListener("click", event => {
    const target = (event.target as Element).closest<HTMLElement>("[data-copy]")?.dataset.copy;
    if (!target) return;
    void desktop.copyText(target).then(() => {
      copied = target;
      renderLists();
      window.setTimeout(() => {
        if (copied === target) copied = undefined;
        renderLists();
      }, 1400);
    }).catch(() => {});
  });
  function saveServerAddress(): void {
    if (addressDelay === undefined) return;
    window.clearTimeout(addressDelay);
    addressDelay = undefined;
    const server = (typedAddress ?? "").trim();
    typedAddress = undefined;
    host.update(current => ({ ...current, server }));
  }
  /** The Server row of Client and the field in each client tool's modal hold one value. Typing in one fills the others. */
  function typeAddress(event: Event): void {
    const field = event.target;
    if (!(field instanceof HTMLInputElement) || (field !== serverAddress && !field.hasAttribute("data-server-address"))) return;
    const clean = field.value.replace(addressSigns, "");
    if (clean !== field.value) field.value = clean;
    for (const other of [serverAddress, ...appPanels.querySelectorAll<HTMLInputElement>("[data-server-address]")]) {
      if (other !== field) other.value = clean;
    }
    typedAddress = clean;
    window.clearTimeout(addressDelay);
    addressDelay = window.setTimeout(saveServerAddress, 500);
  }
  for (const container of [serverAddress, appPanels]) {
    container.addEventListener("input", typeAddress);
    container.addEventListener("change", event => {
      const target = event.target as HTMLElement;
      if (target === serverAddress || target.hasAttribute("data-server-address")) saveServerAddress();
    });
  }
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
  function setWindow(mode: WindowMode | undefined, trigger?: HTMLElement): void {
    if (windowMode === mode) return;
    const previous = windowTrigger;
    windowMode = mode;
    windowTrigger = mode ? trigger : undefined;
    logPanel.toggleAttribute("data-open", mode !== undefined);
    logPanel.inert = mode === undefined;
    logToggle.setAttribute("aria-expanded", String(mode === "log"));
    renderLists();
    if (mode) logClose.focus();
    else if (!view.hidden && previous?.isConnected) previous.focus();
  }
  const setLogOpen = (open: boolean) => setWindow(open ? "log" : undefined, logToggle);
  /** Rows and the window share these actions, so a list behaves the same in both places. */
  function listAction(event: Event): void {
    const control = (event.target as Element).closest<HTMLElement>("[data-remove], [data-allow], [data-window]");
    if (!control || (locked && !control.dataset.window)) return;
    const { remove, allow: address, window: mode } = control.dataset;
    if (remove) host.update(current => ({ ...current, allowed: current.allowed.filter(entry => entry !== remove) }));
    if (address) allowAddress(address);
    if (mode) setWindow(mode as WindowMode, control);
  }
  function allowAddress(address: string): void {
    host.update(current => current.allowed.includes(address) || current.allowed.length >= maxAllowed
      ? current : { ...current, allowed: [...current.allowed, address] });
  }
  serverSettings.addEventListener("click", listAction);
  logList.addEventListener("click", listAction);
  logToggle.addEventListener("click", () => setLogOpen(true));
  logClose.addEventListener("click", () => setLogOpen(false));
  logPanel.addEventListener("pointerdown", event => {
    if (event.target === logPanel) setLogOpen(false);
  });
  // Escape closes the top layer only: the list window, then the icon picker, then the modal.
  document.addEventListener("keydown", event => {
    if (event.key !== "Escape") return;
    if (windowMode) setLogOpen(false);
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
      for (const field of [port, allow, serverAddress]) lock(field.closest<HTMLElement>(".setting-row")!);
      lock(addButton);
      serverSettings.toggleAttribute("data-locked", locked !== undefined);
      roleCaption.textContent = host.translate(current.role === "server" ? "roleServerCaption" : "roleClientCaption");
      addName.placeholder = host.translate("proxyName");
      addCommand.placeholder = host.translate("proxyCommand");
      serverPanel.hidden = current.role !== "server";
      clientPanel.hidden = current.role !== "client";
      for (const field of [port, allow, serverAddress, addButton]) field.disabled = !enabled || locked !== undefined;
      if (document.activeElement !== port) port.value = String(current.port);
      if (document.activeElement !== serverAddress && addressDelay === undefined) serverAddress.value = current.server;
      checkServer();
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
