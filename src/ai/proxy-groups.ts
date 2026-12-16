import { builtInClient, type ProxyApp } from "../bridge/desktop-types";

// Open my apps lists the apps by provider: Claude and Codex each hold their desktop app and their terminal tool, and an
// app that the user added is a provider of its own. Nothing here is stored: each app keeps its own route.

/** One provider's card: the apps (its ways of opening) in the order they are saved. */
export type ProviderGroup = { key: string; apps: ProxyApp[] };

/** What a provider is called on its card. Built-in tools share one brand, and an added app is named by the user. */
const providerNames = { claude: "Claude", codex: "Codex" } as const;

/** The provider an app belongs to: the vendor of a built-in tool, or the app itself. */
export function providerKey(app: ProxyApp): string {
  return builtInClient(app.id)?.tool ?? app.id;
}

export function providerName(group: ProviderGroup): string {
  const tool = builtInClient(group.apps[0].id)?.tool;
  return tool ? providerNames[tool] : group.apps[0].name;
}

/** Groups the apps by provider, in the order that each provider first appears. */
export function groupApps(apps: ProxyApp[]): ProviderGroup[] {
  const groups = new Map<string, ProviderGroup>();
  for (const app of apps) {
    const key = providerKey(app);
    const group = groups.get(key);
    if (group) group.apps.push(app);
    else groups.set(key, { key, apps: [app] });
  }
  return [...groups.values()];
}

/** How an app reads inside its provider's card: its desktop app, its terminal tool, or (for an added app) the terminal. */
export function wayOf(app: ProxyApp): "app" | "code" | "custom" {
  const client = builtInClient(app.id);
  return client ? client.app ? "app" : "code" : "custom";
}

/** What a collapsed card says of its connections: the one that every way shares, or how many there are when they differ. */
export function connectionSummary(captions: readonly string[], several: (count: number) => string): string {
  const distinct = new Set(captions);
  return distinct.size <= 1 ? captions[0] ?? "" : several(distinct.size);
}

/** The dot beside that summary: amber when any way cannot open, green when a route is set, gray when all open as usual. */
export function summaryState(states: readonly string[]): "warning" | "ok" | "none" {
  return states.includes("warning") ? "warning" : states.includes("ok") ? "ok" : "none";
}
