// The sample provider servers, the Pass-through, what the hubs share, and the lines that a client runs.
import {
  type CommandLine, type CopiedLine, type HubShare, type HubShareList, type LinkStreams, type LostLaunch, type PassThroughCheck,
  type ProviderLogEntry, type ProviderModelList, type ProviderModels, type ProviderServer, type ProviderServerState, type ProviderStatus,
  type ProviderTemplate, type ProviderTest, type ProxyApp, type ProxyCopy, type ProxyLogEntry, type ProxyNetwork, type ProxyPeer,
  type ProxySettings, type SharedProviders, builtInClient,
} from "../desktop-types";
import { previewSessions } from "./awake";
import { previewQuery, previewSessionOffset } from "./base";
import { previewControllerList, previewDevices, previewHubSharedAt, previewHubShares, previewRemoteStatuses } from "./devices";
import { previewGate } from "./gate";
import { loadPreviewPreferences, savePreview } from "./preferences";

/** The launches a preview shows as lost after a restart, until Reopen. */
let previewLost: LostLaunch[] = previewQuery.get("lost") === "port"
  ? [{ client: "claude-app", reason: "restartPortTaken", reopen: true }]
  : previewQuery.get("lost") === "key" ? [{ client: "claude-code", reason: "restartKeyEnded", reopen: false }] : [];
/** The templates of `src-tauri/src/providers/templates.rs`, for the browser preview. */
/** A long list in the shape OpenRouter answers on each side, to try the model search in a preview. */
function previewOpenRouter(): { anthropic: string[]; responses: string[] } {
  const makers = ["anthropic", "openai", "google", "meta-llama", "mistralai", "qwen", "deepseek", "x-ai", "upstage", "xiaomi", "moonshotai", "z-ai"];
  const kinds = ["mini", "flash", "pro", "max", "turbo", "coder", "vision", "instruct", "chat", "reasoner"];
  const responses: string[] = [];
  for (const maker of makers) for (const [index, kind] of kinds.entries()) {
    for (const version of ["3", "4.5"]) responses.push(`${maker}/${maker.split("-")[0]}-${version}-${kind}${index % 3 === 0 ? "-preview" : ""}`);
  }
  return { anthropic: responses.map((id, index) => `anthropic/${id}${index % 4 === 0 ? "[1m]" : ""}`), responses };
}
export const previewTemplates: ProviderTemplate[] = (() => {
  const none = { opus: "", sonnet: "", haiku: "", codex: "" };
  const entry = (
    id: string, name: string, icon: string, anthropicUrl: string | null, responsesUrl: string | null,
    rest: Partial<ProviderTemplate> = {},
  ): ProviderTemplate => ({
    id, name, icon, anthropicUrl, responsesUrl, models: none, modelList: [], needsKey: true, workspace: false, keyHeader: "bearer",
    extraEnv: [], family: null, plan: null, ...rest,
  });
  const aliyun = "ap-southeast-1.maas.aliyuncs.com";
  return [
    entry("gemini", "Gemini", "googlegemini", null, "https://generativelanguage.googleapis.com/v1beta/openai", {
      modelList: ["gemini-3.8-flash", "gemini-3.6-flash", "gemini-3.5-flash-lite", "gemini-3.1-pro-preview"],
    }),
    entry("anthropic", "Anthropic", "claude", "https://api.anthropic.com", null, {
      models: { opus: "claude-opus-5-5", sonnet: "claude-sonnet-5-5", haiku: "claude-haiku-5-5", codex: "" },
      modelList: ["claude-fable-5-2", "claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"], keyHeader: "xApiKey",
    }),
    entry("openai", "OpenAI", "openai", null, "https://api.openai.com/v1", {
      models: { ...none, codex: "gpt-6.2-sol" }, modelList: ["gpt-6.2-astra", "gpt-6.2-sol", "gpt-6.1-terra", "gpt-6-luna"],
    }),
    entry("kimi", "Kimi", "kimi", "https://api.moonshot.ai/anthropic", "https://api.moonshot.ai/v1", {
      models: { opus: "kimi-k3[1m]", sonnet: "kimi-k3[1m]", haiku: "kimi-k3[1m]", codex: "kimi-k3.1-pro" },
      modelList: ["kimi-k3", "kimi-k3.1-pro", "kimi-k3.1-pro-highspeed"],
      extraEnv: [
        ["ANTHROPIC_DEFAULT_FABLE_MODEL", "kimi-k3[1m]"], ["CLAUDE_CODE_SUBAGENT_MODEL", "kimi-k3[1m]"],
        ["CLAUDE_CODE_AUTO_COMPACT_WINDOW", "1000000"], ["CLAUDE_CODE_EFFORT_LEVEL", "max"],
      ],
    }),
    entry("glm", "GLM", "bot", "https://api.z.ai/api/anthropic", "https://api.z.ai/api/v1", {
      models: { opus: "glm-5.4[1m]", sonnet: "glm-5.4[1m]", haiku: "glm-5.3-flash[1m]", codex: "glm-5.4" }, modelList: ["glm-5.4", "glm-5.3-flash"],
      extraEnv: [
        ["CLAUDE_CODE_AUTO_COMPACT_WINDOW", "1000000"], ["CLAUDE_CODE_MAX_CONTEXT_TOKENS", "1000000"], ["API_TIMEOUT_MS", "3000000"],
        ["DISABLE_TELEMETRY", "1"], ["CLAUDE_CODE_SIMPLE_SYSTEM_PROMPT", "0"],
      ],
    }),
    entry("deepseek", "DeepSeek", "deepseek", "https://api.deepseek.com/anthropic", "https://api.deepseek.com", {
      models: { opus: "deepseek-flash[1m]", sonnet: "deepseek-flash[1m]", haiku: "deepseek-flash", codex: "deepseek-flash" },
      modelList: ["deepseek-flash", "deepseek-v4-pro"],
      extraEnv: [["CLAUDE_CODE_SUBAGENT_MODEL", "deepseek-flash"], ["CLAUDE_CODE_EFFORT_LEVEL", "max"], ["CLAUDE_CODE_AUTO_COMPACT_WINDOW", "786432"]],
    }),
    entry("qwen-token-plan", "Qwen (Token Plan)", "qwen", `https://token-plan.${aliyun}/apps/anthropic`,
      `https://token-plan.${aliyun}/compatible-mode/v1`, {
        models: { opus: "qwen4-max", sonnet: "qwen3.8-flash", haiku: "qwen3.6-flash", codex: "auto" },
        modelList: [
          "auto", "qwen4-max", "qwen3.8-max", "qwen3.8-flash", "qwen3.7-max", "qwen3.7-plus", "qwen3.6-flash", "glm-5.3", "glm-5.2",
          "deepseek-v4.1-flash", "deepseek-v4.1-flash-1017", "deepseek-v4-pro", "deepseek-v4-pro-0813", "deepseek-v4-flash-0731",
        ],
        extraEnv: [["CLAUDE_CODE_SUBAGENT_MODEL", "auto"], ["CLAUDE_CODE_MAX_CONTEXT_TOKENS", "983616"]],
        family: "Qwen", plan: "Token Plan",
      }),
    entry("qwen-pay-as-you-go", "Qwen (Pay-as-you-go)", "qwen", `https://{workspace}.${aliyun}/apps/anthropic`,
      `https://{workspace}.${aliyun}/compatible-mode/v1`, {
        models: { opus: "qwen3.7-max", sonnet: "qwen3.7-max", haiku: "qwen3.6-flash", codex: "qwen3.7-max" },
        modelList: ["qwen3.8-max", "qwen3.7-max", "qwen3.6-flash", "deepseek-v4-pro", "glm-5.2"],
        extraEnv: [["CLAUDE_CODE_SUBAGENT_MODEL", "qwen3.7-max"]], workspace: true, family: "Qwen", plan: "Pay-as-you-go",
      }),
    entry("qwen-coding-plan", "Qwen (Coding Plan)", "qwen", "https://coding-intl.dashscope.aliyuncs.com/apps/anthropic", null, {
      models: { opus: "qwen3.7-plus", sonnet: "qwen3.7-plus", haiku: "qwen3.7-plus", codex: "" }, modelList: ["qwen3.7-plus"],
      extraEnv: [["CLAUDE_CODE_SUBAGENT_MODEL", "qwen3.7-plus"]], family: "Qwen", plan: "Coding Plan",
    }),
    entry("minimax", "MiniMax", "minimax", "https://api.minimax.io/anthropic", "https://api.minimax.io/v1", {
      models: { opus: "MiniMax-M3.1-Flash[1m]", sonnet: "MiniMax-M3.1-Flash[1m]", haiku: "MiniMax-M3.1-Flash[1m]", codex: "MiniMax-M3.1-Flash" },
      modelList: ["MiniMax-M3.1-Flash", "MiniMax-M3"],
      extraEnv: [["CLAUDE_CODE_AUTO_COMPACT_WINDOW", "524288"], ["CLAUDE_CODE_EFFORT_LEVEL", "max"]],
    }),
    entry("openrouter", "OpenRouter", "openrouter", "https://openrouter.ai/api", "https://openrouter.ai/api/v1", {
      models: {
        opus: "~anthropic/claude-opus-latest[1m]", sonnet: "~anthropic/claude-sonnet-latest[1m]", haiku: "~anthropic/claude-haiku-latest",
        codex: "~openai/gpt-sol-latest",
      },
      extraEnv: [
        ["ANTHROPIC_DEFAULT_FABLE_MODEL", "~anthropic/claude-fable-latest[1m]"],
        ["CLAUDE_CODE_SUBAGENT_MODEL", "~anthropic/claude-opus-latest[1m]"],
      ],
    }),
    entry("ollama", "Ollama", "ollama", "http://127.0.0.1:11434", "http://127.0.0.1:11434/v1", {
      models: { ...none, codex: "gpt-oss:120b" }, needsKey: false,
    }),
    entry("lmstudio", "LM Studio", "lmstudio", "http://127.0.0.1:1234", "http://127.0.0.1:1234/v1", {
      models: { ...none, codex: "openai/gpt-oss-20b" }, needsKey: false, extraEnv: [["CLAUDE_CODE_ATTRIBUTION_HEADER", "0"]],
    }),
    entry("vercel", "Vercel AI Gateway", "bot", "https://ai-gateway.vercel.sh/claude-code", "https://ai-gateway.vercel.sh/codex/v1", {
      models: { ...none, codex: "openai/gpt-6-astra" }, extraEnv: [["CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY", "1"]],
    }),
    entry("other", "Other", "server", null, null),
  ];
})();
/** The servers of a preview with a key, and the ones whose gateway runs. A change lasts until the page reloads. */
const previewProviderKeys = new Set<string>();
/** The provider servers that are on in a preview, with when each one started. */
const previewProvidersOn = new Map<string, number>();
// `?server-samples` gives this Mac an OpenRouter server that runs and an Ollama server that is off.
if (previewQuery.has("server-samples") && loadPreviewPreferences().providers.length === 0) {
  const sample = (id: string, template: string, name: string, base: string, port: number, models: ProviderModels): ProviderServer => ({
    id, template, name, icon: template, anthropicUrl: base, responsesUrl: `${base}/v1`, models, port, quickStart: false,
    keyHeader: "bearer", extraHeaders: [], extraEnv: [],
  });
  savePreview(current => ({
    ...current,
    providers: [
      sample("p-openrouter", "openrouter", "OpenRouter", "https://openrouter.ai/api", 8900, {
        opus: "~anthropic/claude-opus-latest[1m]", sonnet: "~anthropic/claude-sonnet-latest[1m]", haiku: "~anthropic/claude-haiku-latest",
        codex: "~openai/gpt-sol-latest", codexReview: null, codexSubagent: null,
      }),
      sample("p-ollama", "ollama", "Ollama", "http://127.0.0.1:11434", 8901, {
        opus: "", sonnet: "", haiku: "", codex: "gpt-oss:120b", codexReview: null, codexSubagent: null,
      }),
    ],
  }));
}
if (previewQuery.has("server-samples")) {
  previewProviderKeys.add("p-openrouter");
  previewProvidersOn.set("p-openrouter", performance.now());
}
function previewProviderStatuses(): ProviderStatus[] {
  return loadPreviewPreferences().providers.map(server => {
    const started = previewProvidersOn.get(server.id);
    const on = started !== undefined;
    const elapsedSeconds = on ? Math.floor((performance.now() - started) / 1000) + previewSessionOffset : null;
    return { id: server.id, on, port: on ? server.port : null, sessions: 0, error: null, elapsedSeconds };
  });
}

/** The copied lines of the browser preview. */
const previewCopies: ProxyCopy[] = [];
/** The provider servers of sample devices whose gateway runs, by device and server id. A change lasts until the page reloads. */
const previewRemoteProvidersOn = new Set(["studio p-studio-kimi", "lab p-lab-openrouter"]);

export async function saveProxyRole(role: ProxySettings["role"]): Promise<void> {
  previewGate("setProxyRole");
  savePreview(current => ({ ...current, proxy: { ...current.proxy, role } }));
}

export async function saveProxyPort(port: number): Promise<void> {
  previewGate("setProxyPort");
  savePreview(current => ({ ...current, proxy: { ...current.proxy, port } }));
}

export async function saveRemotePower(remotePower: boolean): Promise<void> {
  previewGate("setRemotePower");
  savePreview(current => ({ ...current, proxy: { ...current.proxy, remotePower } }));
}

export async function openProxyInstallPage(): Promise<void> {
  previewGate("openProxyInstallPage");
}

export async function saveProxyApps(apps: ProxyApp[]): Promise<void> {
  previewGate("saveProxyApps");
  savePreview(current => ({ ...current, proxy: { ...current.proxy, apps } }));
}

export async function getProxyNetwork(): Promise<ProxyNetwork> {
  return { hostname: "studio.local", addresses: ["192.168.1.20"] };
}

export async function getProxyPeers(): Promise<ProxyPeer[]> {
  const session = previewSessions.get("proxy");
  if (!session) return [];
  const seconds = Math.floor((performance.now() - session.started) / 1000);
  return [
    { address: "0123456789abcdef0123456789abcdef", name: "MacBook-work", device: true, connections: 2 + seconds % 3, idleSeconds: seconds % 4 },
    { address: "fedcba9876543210fedcba9876543210", name: "Studio", device: true, connections: 0, idleSeconds: 720 + seconds },
  ];
}

export async function getProxyLog(): Promise<ProxyLogEntry[]> {
  const session = previewSessions.get("proxy");
  if (!session) return [];
  const targets = ["api.anthropic.com:443", "statsig.anthropic.com:443", "api.openai.com:443", "192.168.1.1:443"];
  // A poll adds new requests without changing the timestamps of earlier ones.
  const last = Math.floor((performance.now() - session.started) / 2500);
  return Array.from({ length: Math.min(200, last + 1) }, (_, index): ProxyLogEntry => {
    const id = last - index;
    const target = targets[id % targets.length];
    return {
      id,
      time: Math.floor((performance.timeOrigin + session.started + id * 2500) / 1000),
      peer: "MacBook-work",
      target,
      outcome: target.startsWith("192.168.") ? "blocked" : "ok",
    };
  });
}

export async function checkPassThrough(id: string): Promise<PassThroughCheck> {
  if (!previewDevices().devices.some(device => device.id === id)) throw "notPaired";
  await new Promise(resolve => setTimeout(resolve, 900));
  const inspected = previewQuery.has("inspected");
  const issuer = inspected ? { commonName: "ca.example.goskope.com", organization: "Netskope" } : { commonName: "WE1", organization: "Google Trust Services" };
  const state = inspected ? "untrustedIssuer" as const : "verified" as const;
  return {
    hosts: [
      { host: "api.anthropic.com", state, issuer },
      { host: "chatgpt.com", state, issuer },
    ],
    checkedAt: Math.floor(Date.now() / 1000),
  };
}

export async function setHubShare(id: string, share: HubShare): Promise<void> {
  if (!previewDevices().devices.some(device => device.id === id)) throw "notPaired";
  if (new Set(share.noProviders).size !== (share.noProviders?.length ?? 0)) throw "badRequest";
  previewHubShares.set(id, { ...share, noProviders: [...share.noProviders ?? []] });
  previewHubSharedAt.set(id, Date.now());
}

export async function getHubShares(): Promise<HubShareList[]> {
  const override = (window as unknown as { __lwPreviewHubShares?: HubShareList[] }).__lwPreviewHubShares;
  if (override !== undefined) return override;
  if (!previewQuery.has("hub-samples") && !previewQuery.has("hub-only")) return [];
  const controller = previewControllerList()[0];
  if (!controller) return [];
  const kimi: ProviderModels = { opus: "kimi-k3", sonnet: "kimi-k3", haiku: "kimi-k3", codex: "kimi-k3", codexReview: null, codexSubagent: null };
  const deepseek: ProviderModels = { opus: "deepseek-v4-pro", sonnet: "deepseek-v4-pro", haiku: "deepseek-v4-flash", codex: "", codexReview: null, codexSubagent: null };
  const passThroughOn = !previewQuery.has("hub-off");
  const passThroughReady = !previewQuery.has("hub-offline");
  const bridgedPassThrough = previewQuery.has("hub-bridge");
  const bridgedReady = !previewQuery.has("hub-bridge-offline");
  return [{
    hub: controller.id, name: controller.name,
    shares: {
      passThrough: true, passThroughOn,
      providers: [
        { id: "p-hub-kimi", name: "Kimi team", template: "kimi", icon: "kimi", on: true, hasKey: true, anthropic: true, responses: true, models: kimi },
        { id: "p-hub-deepseek", name: "DeepSeek", template: "deepseek", icon: "deepseek", on: true, hasKey: true, anthropic: true, responses: false, models: deepseek },
      ],
      // A server of another Mac that the hub controls, which the hub bridges.
      bridged: [{
        device: "00000000000000000000000000000b1d", name: "Office iMac", passThrough: bridgedPassThrough,
        providers: [{ id: "p-office-kimi", name: "Kimi", template: "kimi", icon: "kimi", on: true, hasKey: true, anthropic: true, responses: true, models: kimi }],
      }],
    },
    ready: {
      passthrough: passThroughReady, "provider:p-hub-kimi": true, "provider:p-hub-deepseek": false,
      ...(bridgedPassThrough ? { "via:00000000000000000000000000000b1d:passthrough": bridgedReady } : {}),
      "via:00000000000000000000000000000b1d:provider:p-office-kimi": true,
    },
  }];
}

export async function checkHubPassThrough(hub: string): Promise<PassThroughCheck> {
  const shared = (await getHubShares()).find(entry => entry.hub === hub);
  if (!shared?.shares.passThrough) throw "hubNotShared";
  await new Promise(resolve => setTimeout(resolve, 900));
  const issuer = { commonName: "WE1", organization: "Google Trust Services" };
  return {
    hosts: [
      { host: "api.anthropic.com", state: "verified", issuer },
      { host: "chatgpt.com", state: "verified", issuer },
    ],
    checkedAt: Math.floor(Date.now() / 1000),
  };
}

export async function launchProxyApp(id: string): Promise<void> {
  const app = loadPreviewPreferences().proxy.apps.find(candidate => candidate.id === id);
  if (app?.route.kind === "hubPassThrough") {
    const { hub: id, via } = app.route;
    const hub = (await getHubShares()).find(entry => entry.hub === id);
    if (via) {
      if (!hub?.shares.bridged?.some(entry => entry.device === via && entry.passThrough)) throw "hubNotShared";
      if (!hub.ready[`via:${via}:passthrough`]) throw "hubChannelUnavailable";
      return;
    }
    if (!hub?.shares.passThrough) throw "hubNotShared";
    if (!hub.shares.passThroughOn) throw "passThroughOffOn";
    if (!hub.ready.passthrough) throw "hubChannelUnavailable";
  }
  if (app?.route.kind === "devicePlan") {
    const shared = await remoteSharedProviders(app.route.device);
    if (!shared.control) throw "passThroughNeedsControl";
    if (!shared.passThrough) throw "passThroughOffOn";
  }
}

export async function getProviderServers(): Promise<ProviderServerState[]> {
  const statuses = previewProviderStatuses();
  return loadPreviewPreferences().providers.map((server, index) => ({
    ...server, on: statuses[index].on, hasKey: previewProviderKeys.has(server.id), sessions: 0, error: null,
    elapsedSeconds: statuses[index].elapsedSeconds,
  }));
}

export async function suggestProviderPort(): Promise<number | null> {
  previewGate("suggestProviderPort");
  const { providers, proxy } = loadPreviewPreferences();
  for (let port = 8900; port <= 9100; port++) {
    if (port !== proxy.port && providers.every(server => server.port !== port)) return port;
  }
  return null;
}

export async function saveProviderServer(server: ProviderServer): Promise<ProviderServer> {
  previewGate("saveProviderServer");
  const current = loadPreviewPreferences();
  if (server.port === current.proxy.port || current.providers.some(other => other.id !== server.id && other.port === server.port)) {
    throw "providerPortTaken";
  }
  const saved = { ...server, id: server.id || `p-${Math.random().toString(16).slice(2, 14).padEnd(12, "0")}` };
  savePreview(preferences => ({
    ...preferences,
    providers: preferences.providers.some(other => other.id === saved.id)
      ? preferences.providers.map(other => (other.id === saved.id ? saved : other))
      : [...preferences.providers, saved],
  }));
  return saved;
}

export async function deleteProviderServer(id: string): Promise<void> {
  previewGate("deleteProviderServer");
  previewProviderKeys.delete(id);
  previewProvidersOn.delete(id);
  savePreview(preferences => ({ ...preferences, providers: preferences.providers.filter(server => server.id !== id) }));
}

export async function setProviderKey(id: string, key: string): Promise<void> {
  previewGate("setProviderKey");
  if (!key.trim() || /\s/.test(key.trim())) throw "providerKeyInvalid";
  previewProviderKeys.add(id);
}

export async function hasProviderKey(id: string): Promise<boolean> {
  previewGate("hasProviderKey");
  return previewProviderKeys.has(id);
}

export async function deleteProviderKey(id: string): Promise<void> {
  previewGate("deleteProviderKey");
  previewProviderKeys.delete(id);
}

export async function testProvider(server: ProviderServer): Promise<ProviderTest> {
  previewGate("testProvider");
  await new Promise(resolve => setTimeout(resolve, 600));
  const fallback = previewTemplates.find(template => template.id === server.template)?.modelList ?? [];
  const side = (url: string | null, models: string[]) => url ? models : [];
  const error = previewQuery.get("provider-test") as ProviderTest["error"];
  if (error) return { ok: false, anthropicModels: side(server.anthropicUrl, fallback), responsesModels: side(server.responsesUrl, fallback), error };
  // OpenRouter names its models differently on each side, and lists hundreds of them.
  const listed = server.template === "openrouter" ? previewOpenRouter() : { anthropic: [...fallback, "preview-model"], responses: [...fallback, "preview-model"] };
  return { ok: true, anthropicModels: side(server.anthropicUrl, listed.anthropic), responsesModels: side(server.responsesUrl, listed.responses), error: null };
}

export async function setProviderActive(id: string, active: boolean): Promise<ProviderStatus[]> {
  previewGate("setProviderActive");
  if (!active) previewProvidersOn.delete(id);
  else if (!previewProvidersOn.has(id)) previewProvidersOn.set(id, performance.now());
  return previewProviderStatuses();
}

export async function getProviderLog(): Promise<ProviderLogEntry[]> {
  previewGate("getProviderLog");
  return [...previewProvidersOn].map(([server, started], index): ProviderLogEntry => ({
    id: index, time: Math.floor((performance.timeOrigin + started) / 1000), server, launch: "preview", method: "POST", path: "/anthropic/v1/messages",
    status: 200, bytesIn: 2048, bytesOut: 18_432,
  }));
}

export async function remoteSharedProviders(id: string): Promise<SharedProviders> {
  if (!previewDevices().devices.some(device => device.id === id)) throw "notPaired";
  const passThrough = previewRemoteStatuses(id).proxy.mode !== "off";
  // `?no-remote-power`: the person at `studio` keeps turning its servers on and off to themselves.
  const remotePower = !(id === "studio" && previewQuery.has("no-remote-power"));
  await new Promise(resolve => setTimeout(resolve, 400));
  const on = (server: string) => previewRemoteProvidersOn.has(`${id} ${server}`);
  const kimi: ProviderModels = { opus: "kimi-k3", sonnet: "kimi-k3", haiku: "kimi-k3", codex: "kimi-k3", codexReview: null, codexSubagent: null };
  const deepseek: ProviderModels = { opus: "deepseek-v4-pro", sonnet: "deepseek-v4-pro", haiku: "deepseek-v4-flash", codex: "", codexReview: null, codexSubagent: null };
  if (id === "lab") {
    return {
      servers: [{ id: "p-lab-openrouter", name: "OpenRouter", template: "openrouter", icon: "openrouter", on: on("p-lab-openrouter"), hasKey: true, anthropic: true, responses: true, models: null }],
      passThrough, control: false, remotePower,
    };
  }
  if (id === "old") {
    return {
      servers: [{ id: "p-old-kimi", name: "Kimi", template: "kimi", icon: "kimi", on: on("p-old-kimi"), hasKey: true, anthropic: true, responses: true, models: kimi }],
      passThrough, control: true, remotePower,
    };
  }
  if (id !== "studio" || previewQuery.has("providers-off")) return { servers: [], passThrough, control: true, remotePower };
  return {
    servers: [
      { id: "p-studio-kimi", name: "Kimi team", template: "kimi", icon: "kimi", on: on("p-studio-kimi"), hasKey: true, anthropic: true, responses: true, models: kimi },
      { id: "p-studio-deepseek", name: "DeepSeek", template: "deepseek", icon: "deepseek", on: on("p-studio-deepseek"), hasKey: true, anthropic: true, responses: false, models: deepseek },
    ],
    passThrough, control: true, remotePower,
  };
}

export async function remoteSetProviderActive(id: string, server: string, active: boolean): Promise<void> {
  await new Promise(resolve => setTimeout(resolve, previewQuery.has("remote-wait") ? 5000 : 600));
  if (id === "lab") throw "notPermitted";
  if (id === "studio" && previewQuery.has("no-remote-power")) throw "remotePowerOff";
  const failure = previewQuery.get("remote-power");
  if (failure) throw failure;
  if (active) previewRemoteProvidersOn.add(`${id} ${server}`);
  else previewRemoteProvidersOn.delete(`${id} ${server}`);
}

export async function remoteListProviderModels(id: string, server: string): Promise<ProviderModelList> {
  await new Promise(resolve => setTimeout(resolve, 1200));
  if (!previewRemoteProvidersOn.has(`${id} ${server}`)) throw "providerOff";
  const failure = previewQuery.get("remote-models");
  if (failure) throw failure;
  const listed = Array.from({ length: 40 }, (_, index) => `preview-${id}-model-${index + 1}`);
  return { anthropic: ["kimi-k3", "deepseek-v4-pro", ...listed], responses: ["kimi-k3", ...listed] };
}

export async function previewProxyCommand(id: string): Promise<CommandLine> {
  const app = loadPreviewPreferences().proxy.apps.find(candidate => candidate.id === id);
  if (!app) throw "proxyLaunchFailed";
  const tool = app.command ?? builtInClient(app.id)?.command ?? "open -b com.example.app";
  const proxy = "http://lw:•••@127.0.0.1:<port>";
  const unlock = "security show-keychain-info login.keychain-db >/dev/null 2>&1 || security unlock-keychain login.keychain-db; ";
  switch (app.route.kind) {
    case "plan": return { line: tool, keyed: false };
    case "devicePlan":
    case "hubPassThrough": return { line: `${app.id === "claude-code" ? unlock : ""}HTTPS_PROXY=${proxy} HTTP_PROXY=${proxy} NO_PROXY=localhost,127.0.0.1,::1 ${tool}`, keyed: true };
    default:
      return app.id === "codex-code"
        ? { line: "LAZY_WORKER_TOKEN=••• codex -c 'model_provider=\"lazyworker\"' -c 'model_providers.lazyworker.base_url=\"http://127.0.0.1:<port>/openai/v1\"'", keyed: true }
        : { line: "ANTHROPIC_BASE_URL=http://127.0.0.1:<port>/anthropic ANTHROPIC_AUTH_TOKEN=••• ANTHROPIC_API_KEY= CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 claude", keyed: true };
  }
}

export async function copyProxyCommand(id: string): Promise<CopiedLine> {
  const { line, keyed } = await previewProxyCommand(id);
  if (!keyed) return { line, session: null };
  const session = `preview-${previewCopies.length + 1}`;
  const masked = line.replace("<port>", "52044");
  previewCopies.push({ id: session, app: id, at: Math.floor(Date.now() / 1000), line: masked });
  return { line: masked, session };
}

export async function getLostLaunches(): Promise<LostLaunch[]> {
  return [...previewLost];
}

/** The desktop apps that Close and reopen opened again through their connection, in this preview. */
const previewReopened = new Set<string>();
export const reopened = (id: string): boolean => previewReopened.has(id);

export async function reopenProxyApp(id: string): Promise<void> {
  const lost = previewLost.some(entry => entry.client === id && entry.reopen);
  // An app that runs without its connection quits and opens again through it, as the app does with a confirmed Reopen.
  if (!lost && !(id === "claude-app" && previewQuery.has("app-running") && !previewQuery.has("app-routed"))) throw "reopenNothing";
  await new Promise(resolve => window.setTimeout(resolve, 900));
  previewLost = previewLost.filter(entry => entry.client !== id);
  previewReopened.add(id);
}

export async function getLinkStreams(): Promise<LinkStreams> {
  const limit = 512;
  const level = previewQuery.get("streams");
  const busy = level === "full" ? limit : level === "near" ? 431 : 37;
  const devices: Record<string, number> = !previewSessions.has("proxy") ? {}
    : level === "many" ? { studio: 41, old: 12, lab: 8, "0123456789abcdef0123456789abcdef": 3, fedcba9876543210fedcba9876543210: 1 }
    : { "0123456789abcdef0123456789abcdef": busy, fedcba9876543210fedcba9876543210: 3 };
  const hub = previewQuery.has("hub-samples") ? previewControllerList()[0]?.id : undefined;
  return { limit, devices, hubs: hub ? { [hub]: busy } : {} };
}

export async function getProxyCopies(): Promise<ProxyCopy[]> {
  return [...previewCopies];
}

export async function revokeProxyCopy(id: string): Promise<void> {
  const at = previewCopies.findIndex(copy => copy.id === id);
  if (at < 0) throw "copyEnded";
  previewCopies.splice(at, 1);
}

export async function launchWithProvider(id: string): Promise<void> {
  previewGate("launchWithProvider");
  const app = loadPreviewPreferences().proxy.apps.find(candidate => candidate.id === id);
  if (app && builtInClient(app.id)?.app) throw "providerNeedsCode";
  if (app?.route.kind === "deviceProvider") {
    const shared = await remoteSharedProviders(app.route.device);
    const { server } = app.route;
    const entry = shared.servers.find(candidate => candidate.id === server);
    if (!shared.control || !entry) throw "providerNotShared";
    if (!entry.on) throw "providerOff";
  }
  if (app?.route.kind === "hubProvider") {
    const { hub: id, server, via } = app.route;
    const hub = (await getHubShares()).find(entry => entry.hub === id);
    const servers = via ? hub?.shares.bridged?.find(entry => entry.device === via)?.providers : hub?.shares.providers;
    if (!servers?.some(entry => entry.id === server)) throw "hubNotShared";
    if (!hub?.ready[`${via ? `via:${via}:` : ""}provider:${server}`]) throw "hubChannelUnavailable";
  }
  if (app?.route.kind === "provider" && !previewProvidersOn.has(app.route.server)) throw "providerOff";
}
