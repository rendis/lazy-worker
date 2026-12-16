import { builtInClient, type ProviderLogEntry, type ProxyApp, type ProxyLogEntry, type ProxySettings } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { anyIcon } from "../ui/cards";
export { reasonWords, routeFromKey, routeKey } from "./proxy-route-keys";

/** The element of the page with this id. */
export const element = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;

/** The brand mark of each built-in tool. Its commands live in `builtInClients` in `src/desktop.ts`. */
const builtInBrands: Record<string, string> = { claude: "claude", codex: "openai" };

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
  // The brand color that an open app lights up with (`.proxy-provider-card[data-running]`).
  if (tool) mark.dataset.brand = builtInBrands[tool];
  return mark;
}
