import {
  desktop, noClientModels, type ClientModels, type ProviderLogEntry, type ProviderServerState, type ProxyApp, type ProxyInstalls,
  type ProxyLogEntry, type ProxyNetwork, type ProxyPeer, type ProxySettings,
} from "./desktop";
import { formatBytes } from "./files";
import type { Message } from "./messages";
import { mountStatus } from "./modules";
import { errorKey, infoTip, ModelPicker, mountProviders } from "./providers";
import { flowText } from "./motion";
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
// Keep these equal to `src-tauri/src/proxy/apps.rs`.
const builtInCommands: Record<string, Record<ProxyApp["variant"], Record<ProxyApp["connection"], string>>> = {
  claude: {
    app: { proxy: `open -a Claude ${chromiumProxy}`, direct: "open -a Claude" },
    code: { proxy: `${proxyEnvironment} claude`, direct: "claude" },
  },
  codex: {
    app: {
      proxy: `open -b com.openai.codex --env HTTPS_PROXY=http://{server} --env HTTP_PROXY=http://{server} --env NO_PROXY=localhost,127.0.0.1,::1 ${chromiumProxy}`,
      direct: "open -b com.openai.codex",
    },
    code: { proxy: `${proxyEnvironment} codex`, direct: "codex" },
  },
};
const connections = ["direct", "proxy"] as const;
const connectionLabels: Record<ProxyApp["connection"], Message> = { direct: "connectionDirect", proxy: "connectionProxy" };
const connectionIcons: Record<ProxyApp["connection"], string> = { direct: "arrow-right", proxy: "server" };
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
    return builtInCommands[app.id]?.[app.variant][app.connection];
  }

  function isBuiltIn(app: ProxyApp): boolean {
    return app.id in builtInCommands;
  }

  function kind(app: ProxyApp): "claude" | "codex" | "custom" {
    return app.id === "claude" || app.id === "codex" ? app.id : "custom";
  }

  function providerOf(app: ProxyApp): ProviderServerState | undefined {
    return app.provider === null ? undefined : providers.servers().find(server => server.id === app.provider);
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

  /** A command needs the server address only when it goes through the proxy and names it. */
  function needsServer(app: ProxyApp): boolean {
    return app.connection === "proxy" && command(app).includes("{server}") && !hasServer();
  }

  /** Why a tool cannot open now. The Open button shows it as its tooltip. */
  function blocked(app: ProxyApp): Message | undefined {
    if (!installed(app)) return "proxyNotDetected";
    if (app.provider !== null) {
      // Opening with a provider spends this device's key, so only the person here does it.
      if (locked) return "localOnly";
      const server = providerOf(app);
      if (!server) return "providerChoose";
      if (isBuiltIn(app) && app.variant === "app") return "providerNeedsCode";
      if (app.id === "claude" && !server.anthropicUrl) return "providerNoClaudeCode";
      if (app.id === "codex" && !server.responsesUrl) return "providerNoCodex";
      if ((providers.template(server.template)?.needsKey ?? true) && !server.hasKey) return "openNeedsKey";
      if (app.connection === "proxy" && !hasServer()) return "proxyNeedsServer";
    }
    if (app.connection === "direct" && command(app).includes("{server}") && (app.provider === null || !isBuiltIn(app))) {
      return "proxyDirectNamesServer";
    }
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
      host.fail(reason);
      return;
    }
    try {
      if (app.provider !== null) {
        await desktop.launchWithProvider(app.id, app.provider, app.connection === "proxy", app.models.model || null);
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
          root.dataset.tip = host.translate(reason);
          button.setAttribute("aria-description", host.translate(reason));
        } else {
          delete root.dataset.tip;
          button.removeAttribute("aria-description");
        }
        if (setIcon(button, launchedApp === current.id ? "check" : "play")) host.refreshIcons();
      },
    };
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

    // Step 1: how the tool reaches its own service.
    const connectionInputs = connections.map(value =>
      h("input", { type: "radio", name: `proxy-connection-${app.id}`, value, "data-action": "connection", "data-app": app.id }));
    const connection = h("div", {
      class: "segments radio-segments mini-segments segment-icons client-segments", role: "radiogroup",
      "aria-label": t(toolKind === "claude" ? "connectionClaude" : toolKind === "codex" ? "connectionOpenAi" : "connectionTitle"),
    }, ...connectionInputs.map(input => h("label", {}, input,
      h("span", {}, icon(connectionIcons[input.value as ProxyApp["connection"]]), t(connectionLabels[input.value as ProxyApp["connection"]])))),
    h("span", { class: "segment-indicator", "aria-hidden": "true" }));
    const connectionNote = h("span", { class: "setting-note client-step-state" });
    const connectionRow = h("div", { class: "setting-row client-step" },
      h("span", { class: "step-badge", "aria-hidden": "true" }, "1"),
      h("div", { class: "client-step-text" },
        h("span", { class: "setting-label" },
          t(toolKind === "claude" ? "connectionClaude" : toolKind === "codex" ? "connectionOpenAi" : "connectionTitle")),
        h("span", { class: "setting-note" }, t(toolKind === "custom" ? "connectionLeadCommand" : "connectionLead")),
        connectionNote),
      h("span", { class: "client-step-control" }, connection, infoTip(t("connectionTip"))));
    // With Proxy, the server address shows under step 1. It is the same setting as the Server row of Client.
    const addressId = `proxy-server-address-${app.id}`;
    const addressInput = h("input", {
      class: "field", id: addressId, type: "text", autocomplete: "off", spellcheck: "false", placeholder: "studio.local:8899",
      "data-server-address": true, "aria-describedby": `${addressId}-note`,
    });
    const addressState = h("span", { class: "proxy-state", role: "status", "data-tone": "idle" });
    const addressNote = h("p", { class: "setting-note client-address-note", id: `${addressId}-note` });
    const addressNoteWrap = h("div", { class: "collapse", inert: true }, h("div", {}, addressNote));
    const addressLine = h("div", { class: "client-line client-address" },
      h("label", { class: "provider-model-label", for: addressId }, t("clientAddress")),
      h("div", { class: "proxy-server-entry" }, addressState, addressInput));
    const addressDetails = h("div", { class: "collapse client-address-wrap", inert: true },
      h("div", {}, addressLine, addressNoteWrap));

    // Step 2: who answers, the tool's own plan or a provider server.
    const ownPlan: Message = toolKind === "claude" ? "whoClaudePlan" : toolKind === "codex" ? "whoChatGptPlan" : "whoTool";
    const whoInputs = (["plan", "provider"] as const).map(value =>
      h("input", { type: "radio", name: `proxy-who-${app.id}`, value, "data-action": "who", "data-app": app.id }));
    const providerChoice = h("label", { class: "tip" }, whoInputs[1],
      h("span", {}, icon("server"), t("whoProvider")));
    const who = h("div", { class: "segments radio-segments mini-segments segment-icons client-segments", role: "radiogroup", "aria-label": t("whoTitle") },
      h("label", {}, whoInputs[0], h("span", {}, icon(toolKind === "custom" ? "terminal" : "user-round"), t(ownPlan))),
      providerChoice,
      h("span", { class: "segment-indicator", "aria-hidden": "true" }));
    const whoNote = h("span", { class: "setting-note client-step-state" });
    const whoRow = h("div", { class: "setting-row client-step" },
      h("span", { class: "step-badge", "aria-hidden": "true" }, "2"),
      h("div", { class: "client-step-text" },
        h("span", { class: "setting-label" }, t("whoTitle")), h("span", { class: "setting-note" }, t("whoLead")), whoNote),
      h("span", { class: "client-step-control" }, who, infoTip(t("whoTip"))));
    const providerSelect = h("select", { "data-action": "provider", "data-app": app.id, id: `proxy-provider-${app.id}` });
    const providerRow = h("div", { class: "client-line" },
      h("label", { class: "provider-model-label", for: `proxy-provider-${app.id}` }, t("providerLabel")),
      h("span", { class: "select-control" }, providerSelect, icon("chevron-down")));
    const pickers = clientModels[toolKind].map(([field, label, fallback]) => ({
      field, label, fallback,
      picker: new ModelPicker(t, value => updateApp(app.id, current => ({ ...current, models: { ...current.models, [field]: value } }))),
    }));
    const providerNote = h("p", { class: "setting-note client-provider-note" });
    const variables = toolKind === "custom" && h("div", { class: "client-variables" },
      h("span", { class: "setting-label" }, t("variablesTitle")),
      h("ul", {}, ...commandVariables.map(name => h("li", {}, h("code", {}, name)))),
      h("p", { class: "setting-note" }, t("variablesNote")));
    const providerDetails = h("div", { class: "collapse client-provider", inert: true }, h("div", {},
      providerRow,
      ...pickers.map(({ label, picker }) => h("div", { class: "client-line" },
        h("span", { class: "provider-model-label" }, t(label)), picker.root)),
      providerNote,
      variables));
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
      connectionRow,
      addressDetails,
      whoRow,
      providerDetails,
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
        // The card says the choices in words: the form, who answers, and the connection.
        const server = providerOf(current);
        const summary = [
          custom ? host.translate("proxyCommand") : variantLabels[current.variant],
          current.provider !== null ? server?.name ?? host.translate("providerChoose")
            : host.translate(custom ? "whoToolShort" : "whoPlanShort"),
          host.translate(current.connection === "direct" ? "connectionDirectShort" : "connectionProxyShort"),
        ].join(" · ");
        const formKey = JSON.stringify([custom ? "custom" : current.variant, summary]);
        if (form.dataset.form !== formKey) {
          form.dataset.form = formKey;
          form.replaceChildren(icon(custom ? "terminal" : variantIcons[current.variant]), summary);
          host.refreshIcons();
        }
        connection.dataset.selection = current.connection;
        for (const input of connectionInputs) {
          input.checked = input.value === current.connection;
          input.disabled = locked !== undefined;
        }
        lock(connection);
        flowText(connectionNote, t(current.connection === "direct" ? "connectionDirectNote" : "connectionProxyNote"));
        const viaProxy = current.connection === "proxy";
        addressDetails.toggleAttribute("data-open", viaProxy);
        addressDetails.inert = !viaProxy;
        if (document.activeElement !== addressInput && addressDelay === undefined) addressInput.value = settings!.server;
        addressInput.disabled = !enabled || locked !== undefined;
        lock(addressLine);
        // The state shows once the address has a port. Before that, the note under the field says what is missing.
        const status = serverStatus();
        addressState.hidden = !hasServer();
        addressState.textContent = t(status.key);
        addressState.dataset.tone = status.tone;
        const missing = !hasServer();
        if (missing) addressNote.textContent = t(settings!.server.trim() ? "proxyServerNoPort" : "proxyNeedsServer");
        addressNoteWrap.toggleAttribute("data-open", missing);
        addressNoteWrap.inert = !missing;
        const answer = current.provider === null ? "plan" : "provider";
        who.dataset.selection = answer;
        for (const input of whoInputs) input.checked = input.value === answer;
        whoInputs[0].disabled = locked !== undefined;
        // A desktop app may not read the provider's address, so a provider needs the Code form.
        const providerOff: Message | undefined = !custom && current.variant === "app" ? "providerOnlyCode"
          : providers.servers().length === 0 ? "providerNoneYet" : undefined;
        whoInputs[1].disabled = locked !== undefined || (providerOff !== undefined && current.provider === null);
        lock(who);
        if (providerOff && !locked) providerChoice.dataset.tip = t(providerOff);
        else delete providerChoice.dataset.tip;
        flowText(whoNote, t(current.provider === null ? (custom ? "whoToolNote" : "whoPlanNote")
          : toolKind === "claude" ? "whoProviderClaude" : toolKind === "codex" ? "whoProviderChatGpt" : "whoProviderCommand"));
        providerDetails.toggleAttribute("data-open", current.provider !== null);
        providerDetails.inert = current.provider === null;
        const list = providers.servers();
        const optionsKey = JSON.stringify([list.map(entry => [entry.id, entry.name, entry.on, entry.hasKey]), t("providerThisMacGroup"), t("providerChoose")]);
        if (providerSelect.dataset.options !== optionsKey) {
          providerSelect.dataset.options = optionsKey;
          providerSelect.replaceChildren(
            h("option", { value: "", disabled: true }, t("providerChoose")),
            // Other devices join as groups of their own in a later step.
            h("optgroup", { label: t("providerThisMacGroup") }, ...list.map(entry => h("option", { value: entry.id },
              (providers.template(entry.template)?.needsKey ?? true) && !entry.hasKey
                ? `${entry.name} · ${t("providerNoKeyShort")}` : `${entry.name} · ${t(entry.on ? "providerOn" : "off")}`))));
        }
        providerSelect.value = current.provider ?? "";
        providerSelect.disabled = locked !== undefined;
        lock(providerSelect.parentElement!);
        // Claude Code takes the provider's Anthropic ids, Codex its Responses ids, and a command of its own both.
        const listed = server ? providers.models(server.id) : undefined;
        const recommended = providers.recommended(server?.template ?? "");
        const side = toolKind === "claude" ? ["anthropic"] as const : toolKind === "codex" ? ["responses"] as const
          : ["anthropic", "responses"] as const;
        const serverModels = server ? toolKind === "codex" ? [server.models.codex, server.models.codexReview ?? "",
          server.models.codexSubagent ?? ""] : toolKind === "claude" ? [server.models.opus, server.models.sonnet, server.models.haiku]
          : [server.models.opus, server.models.sonnet, server.models.haiku, server.models.codex] : [];
        for (const { field, label, fallback, picker } of pickers) {
          const own = server?.models[fallback] ?? "";
          picker.set({
            label: t(label),
            recommended: [...serverModels, ...side.flatMap(name => recommended[name])],
            options: listed ? side.flatMap(name => listed[name]) : [],
            value: current.models[field],
            empty: own ? t("modelServer").replace("{model}", own) : t("modelServerNone"),
            disabled: locked !== undefined || !server,
          });
        }
        const reason = current.provider === null ? undefined : blocked(current);
        providerNote.textContent = reason && reason !== "proxyNeedsServer" && reason !== "localOnly" ? t(reason) : "";
        providerNote.toggleAttribute("data-warning", Boolean(providerNote.textContent));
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
        const providerOpens = !custom && current.provider !== null && server !== undefined;
        commandNote.hidden = !providerOpens;
        if (providerOpens) {
          commandNote.textContent = t("clientProviderLaunch").replace("{tool}", title(current)).replace("{provider}", server.name);
        }
        code.textContent = providerOpens ? providerLaunch(current, server) : resolved(current);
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
  function providerLaunch(app: ProxyApp, server: ProviderServerState): string {
    const port = server.on ? String(server.port) : "<port>";
    const proxy = app.connection === "proxy" ? `${proxyEnvironment.split("{server}").join(settings!.server.trim() || "{server}")} ` : "";
    return app.id === "claude"
      ? `${proxy}ANTHROPIC_BASE_URL=http://127.0.0.1:${port}/anthropic claude`
      : `${proxy}codex -c model_provider="lazyworker" -c model_providers.lazyworker.base_url="http://127.0.0.1:${port}/openai/v1"`;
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
    modalNote.textContent = builtIn ? host.translate("proxyBuiltIn") : "";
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
    if (event.type === "click" && ["quick", "variant", "connection", "who", "provider"].includes(action)) return;
    // Every one of these saves the list of clients, which only the person at that device may change.
    const saving = ["quick", "variant", "connection", "who", "provider", "edit", "restore", "delete", "confirm-delete", "save"];
    if (locked && saving.includes(action)) return;
    if (event.type === "change") {
      if (action === "quick") updateApp(app.id, current => ({ ...current, quickStart: control.checked }));
      // The saved command belongs to the variant it was written for. A desktop app answers with its own plan.
      if (action === "variant") {
        const variant = control.value as ProxyApp["variant"];
        updateApp(app.id, current => ({ ...current, variant, command: null, provider: variant === "app" ? null : current.provider }));
      }
      if (action === "connection") {
        updateApp(app.id, current => ({ ...current, connection: control.value as ProxyApp["connection"] }));
      }
      if (action === "who") {
        const first = providers.servers()[0]?.id ?? null;
        updateApp(app.id, current => ({
          ...current, provider: control.value === "provider" ? current.provider ?? first : null, models: noClientModels,
        }));
      }
      if (action === "provider" && control.value) {
        updateApp(app.id, current => ({ ...current, provider: control.value, models: noClientModels }));
      }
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
      connection: "proxy",
      provider: null,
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
