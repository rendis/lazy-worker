import { builtInClient, type ProviderLogEntry, type ProxyApp, type ProxyLogEntry, type ProxySettings, type ClientRoute } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { anyIcon } from "../ui/cards";

/** The element of the page with this id. */
export const element = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;

/** The brand mark of each built-in tool. Its commands live in `builtInClients` in `src/desktop.ts`. */
const builtInBrands: Record<string, string> = { claude: "claude", codex: "openai" };

/** One radio value per route. */
export function routeKey(route: ClientRoute): string {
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
export function routeFromKey(key: string): ClientRoute | undefined {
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

/** The plain words of a reason code that a failed connection carries. */
export function reasonWords(reason: string): Message {
  if (reason === "streamsFull" || reason === "hubStreamsFull" || reason === "tooManyConnections" || reason === "busy") return "logReasonFull";
  if (reason === "notPermitted" || reason === "notPaired") return "logReasonControl";
  if (reason === "passThroughOff") return "logReasonOff";
  if (reason === "appNotRunning") return "logReasonApp";
  return "logReasonLink";
}

/** The modal shows one card's settings: the built-in server, a client tool, or the form that adds one. */
export type Subject = { kind: "server" } | { kind: "app"; id: string } | { kind: "add" } | { kind: "provider" };
export type LogRow = { kind: "proxy"; entry: ProxyLogEntry } | { kind: "provider"; entry: ProviderLogEntry };

export type Host = {
  translate(key: Message): string;
  quickStartHint(): string;
  openDeviceShare(id: string): void;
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
export function appIcon(app: ProxyApp): HTMLElement {
  const tool = builtInClient(app.id)?.tool;
  const mark = anyIcon(tool ? builtInBrands[tool] : app.icon);
  // The brand color that an open app lights up with (`.proxy-app-card[data-running]`).
  if (tool) mark.dataset.brand = builtInBrands[tool];
  return mark;
}
