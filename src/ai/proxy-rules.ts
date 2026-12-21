import { builtInClient, type LostLaunch, type ProviderServerState, type ProxyApp, type SharedProviderServer } from "../bridge/desktop-types";
import type { Message } from "../i18n/messages";
import { reasonWords } from "./proxy-route-keys";
import type { ProxyContext } from "./proxy-context";
import { bridgedOf, deviceName, hubOf, hubPlace, onlineOf, sharedOf, tlsKeyOf, tlsView } from "./proxy-lookups";

// What a client tool may do now and why not: whether it is installed, whether its route can open, and the words its
// card and its window show for it. Nothing here changes the page.

/** The short words a card's status line shows for a reason that keeps a route from opening. Its tip has the reason in full. */
export const shortReasons: Partial<Record<Message, Message>> = {
  deviceOfflineTip: "statusOffline", passThroughOffOn: "statusPassThroughOff", providerOffOn: "statusServerOff",
  providerOff: "statusServerOffHere", providerChoose: "statusServerGone", routeDeviceGone: "statusDeviceGone",
  routeHubGone: "statusNotShared", hubNotShared: "statusNotShared", providerNotShared: "statusNotShared",
  hubChannelUnavailable: "statusNotReady", passThroughNeedsControl: "routeNeedsControl",
};
/** A note shows when this many connections of one app fail within `troubleWindow` seconds. */
const troubleCount = 3;
const troubleWindow = 60;
/** The short words of a card whose launch from before a restart could not come back. Its tip has the reason in full. */
const lostReasons: Record<string, Message> = {
  restartPortTaken: "statusPortTaken", restartRouteChanged: "statusRouteChanged", restartRouteGone: "statusDeviceGone",
  restartKeyEnded: "statusKeyEnded",
};
/** A link at this share of its connections says so in amber. */
export const nearShare = 0.8;

export function title(app: ProxyApp): string {
  return app.name;
}

export function defaultCommand(app: ProxyApp): string | undefined {
  return builtInClient(app.id)?.command;
}

export function isBuiltIn(app: ProxyApp): boolean {
  return builtInClient(app.id) !== undefined;
}

/** A desktop app: it opens once, cannot read a provider's address, and cannot use a copied line. */
export function isApp(app: ProxyApp): boolean {
  return builtInClient(app.id)?.app === true;
}

export function kind(app: ProxyApp): "claude" | "codex" | "custom" {
  return builtInClient(app.id)?.tool ?? "custom";
}

export function providerOf(ctx: ProxyContext, app: ProxyApp): ProviderServerState | undefined {
  const { route } = app;
  return route.kind === "provider" ? ctx.providers.servers().find(server => server.id === route.server) : undefined;
}

/** Why a provider server of this Mac cannot answer a tool, or nothing when it can. */
export function providerOff(ctx: ProxyContext, app: ProxyApp, server: ProviderServerState): Message | undefined {
  // A desktop app may not read the provider's address, so a provider needs a command-line tool.
  if (isApp(app)) return "providerNeedsCode";
  if (kind(app) === "claude" && !server.anthropicUrl) return "providerNoClaudeCode";
  if (kind(app) === "codex" && !server.responsesUrl) return "providerNoCodex";
  if ((ctx.providers.template(server.template)?.needsKey ?? true) && !server.hasKey) return "openNeedsKey";
}

/** Why a provider server of another device cannot answer a tool, or nothing when it can. */
export function sharedOff(ctx: ProxyContext, app: ProxyApp, server: SharedProviderServer): Message | undefined {
  if (isApp(app)) return "providerNeedsCode";
  if (kind(app) === "claude" && !server.anthropic) return "providerNoClaudeCode";
  if (kind(app) === "codex" && !server.responses) return "providerNoCodex";
  if ((ctx.providers.template(server.template)?.needsKey ?? true) && !server.hasKey) return "openNeedsKey";
}

export function command(app: ProxyApp): string {
  return app.command ?? defaultCommand(app) ?? "";
}


export function installed(ctx: ProxyContext, app: ProxyApp): boolean {
  const s = ctx.state;
  switch (app.id) {
    case "claude-app": return Boolean(s.installs?.claudeApp);
    case "claude-code": return Boolean(s.installs?.claudeCode);
    case "codex-app": return Boolean(s.installs?.codexApp);
    case "codex-code": return Boolean(s.installs?.codexCode);
    default: return true;
  }
}

/** A desktop app that runs now. It opens once, so Open waits until it quits. A command-line tool opens many times. */
export function runningApp(ctx: ProxyContext, app: ProxyApp): boolean {
  const s = ctx.state;
  if (app.id === "claude-app") return Boolean(s.installs?.claudeAppRunning);
  if (app.id === "codex-app") return Boolean(s.installs?.codexAppRunning);
  return false;
}

/** Whether a running desktop app was opened by Lazy Worker on its current saved route. */
export function managedApp(ctx: ProxyContext, app: ProxyApp): boolean {
  const s = ctx.state;
  if (app.id === "claude-app") return Boolean(s.installs?.claudeAppManaged || s.installs?.claudeAppRouted);
  if (app.id === "codex-app") return Boolean(s.installs?.codexAppManaged || s.installs?.codexAppRouted);
  return false;
}

/** Whether "Force launch via Lazy Worker" applies to this client: desktop apps using another device's Pass-through. */
export function enforceEligible(app: ProxyApp): boolean {
  return isApp(app) && (app.route.kind === "devicePlan" || app.route.kind === "hubPassThrough");
}

/**
 * A desktop app that runs without the connection its card has now. It takes a connection only when it opens, so it has
 * to close and open again. One that runs through that connection, or one whose connection is this device, does not.
 */
export function needsRestart(ctx: ProxyContext, app: ProxyApp): boolean {
  if (!isApp(app) || !runningApp(ctx, app) || blocked(ctx, app) !== undefined) return false;
  if (app.route.kind !== "devicePlan" && app.route.kind !== "hubPassThrough") return false;
  const installs = ctx.state.installs;
  return !(app.id === "claude-app" ? installs?.claudeAppRouted : installs?.codexAppRouted);
}

/** Whether Close and reopen is the way to open the app: its launch lost its port, or it runs without its connection. */
export function reopenable(ctx: ProxyContext, app: ProxyApp): boolean {
  return lostOf(ctx, app)?.reopen === true || needsRestart(ctx, app);
}

/** Why a tool cannot open now. The Open button shows it as its tooltip. */
export function blocked(ctx: ProxyContext, app: ProxyApp): Message | undefined {
  const s = ctx.state;
  if (!installed(ctx, app)) return "proxyNotDetected";
  const { route } = app;
  // `{server}` stood for a typed Pass-through address, which no longer exists.
  if (!isBuiltIn(app) && command(app).includes("{server}")) return "proxyNamesServer";
  if (route.kind === "devicePlan") {
    // Leaving through another device uses this Mac's Control there, so only the person here does it.
    if (s.locked) return "localOnly";
    if (s.devicesLoaded && !s.pairedDevices.some(device => device.id === route.device)) return "routeDeviceGone";
    if (onlineOf(ctx, route.device) === false) return "deviceOfflineTip";
    const shared = s.sharedCache.get(route.device);
    if (shared && shared !== "failed") {
      if (!shared.control) return "passThroughNeedsControl";
      // Off means off for everyone: a Pass-through that is off there opens nothing here.
      if (!shared.passThrough) return "passThroughOffOn";
    }
    return;
  }
  if (route.kind === "hubPassThrough") {
    // Leaving through what a hub shares uses the connections that the hub opened, so only the person here does it.
    if (s.locked) return "localOnly";
    const hub = hubOf(ctx, route.hub);
    if (s.hubsLoaded && route.via !== undefined) return bridgedOf(ctx, route)?.passThrough ? undefined : "hubNotShared";
    if (s.hubsLoaded) {
      if (!hub?.shares.passThrough) return "hubNotShared";
      if (!hub.shares.passThroughOn) return "passThroughOffOn";
    }
    return;
  }
  if (route.kind === "hubProvider") {
    if (s.locked) return "localOnly";
    if (isApp(app)) return "providerNeedsCode";
    if (s.hubsLoaded) {
      const hub = hubOf(ctx, route.hub);
      const server = sharedOf(ctx, route);
      if (!hub || !server) return "hubNotShared";
      const off = sharedOff(ctx, app, server);
      if (off) return off;
      if (!server.on) return "providerOffOn";
    }
    return;
  }
  if (route.kind === "deviceProvider") {
    // Opening with a provider of another device spends the key of that device, so only the person here does it.
    if (s.locked) return "localOnly";
    if (isApp(app)) return "providerNeedsCode";
    if (s.devicesLoaded && !s.pairedDevices.some(device => device.id === route.device)) return "routeDeviceGone";
    if (onlineOf(ctx, route.device) === false) return "deviceOfflineTip";
    const shared = s.sharedCache.get(route.device);
    if (shared && shared !== "failed") {
      const server = sharedOf(ctx, route);
      // Control on that device lets this Mac use its servers.
      if (!server || !shared.control) return "providerNotShared";
      // Off means off for everyone: a server that is off there opens nothing here.
      return sharedOff(ctx, app, server) ?? (server.on ? undefined : "providerOffOn");
    }
    return;
  }
  if (route.kind === "provider") {
    // Opening with a provider spends this device's key, so only the person here does it.
    if (s.locked) return "localOnly";
    const server = providerOf(ctx, app);
    if (!server) return "providerChoose";
    const off = providerOff(ctx, app, server);
    if (off) return off;
    if (!server.on) return "providerOff";
  }
}

/** The words of a reason, with the name of the device of the route in it. */
export function reasonText(ctx: ProxyContext, app: ProxyApp, reason: Message): string {
  const { route } = app;
  const text = ctx.host.translate(reason);
  if (route.kind === "hubProvider" || route.kind === "hubPassThrough") return text.replace("{device}", () => hubPlace(ctx, route));
  return route.kind === "deviceProvider" || route.kind === "devicePlan" ? text.replace("{device}", () => deviceName(ctx, route.device)) : text;
}

/** A status line with the computer and the server of the client's route in it. */
export function fill(ctx: ProxyContext, app: ProxyApp, text: string): string {
  const { route } = app;
  const place = route.kind === "hubProvider" || route.kind === "hubPassThrough" ? hubPlace(ctx, route)
    : route.kind === "deviceProvider" || route.kind === "devicePlan" ? deviceName(ctx, route.device) : "";
  const server = route.kind === "provider" ? providerOf(ctx, app)?.name : sharedOf(ctx, route)?.name;
  return text.replace("{device}", () => place).replace("{server}", () => server ?? ctx.host.translate("providerChoose"));
}

/**
 * A note when connections of an app through another device keep failing, or nothing. A connection that gets through
 * after them clears it at once. While the link to that device is down, it says that it reconnects, not a count.
 */
export function troubleText(ctx: ProxyContext, app: ProxyApp): string | undefined {
  const s = ctx.state;
  if (app.route.kind !== "devicePlan" && app.route.kind !== "hubPassThrough") return;
  const since = Date.now() / 1000 - troubleWindow;
  const recent = s.log.filter(entry => entry.peer === app.name && entry.time >= since);
  const failed = recent.filter(entry => entry.reason);
  if (failed.length < troubleCount) return;
  const lastFailed = Math.max(...failed.map(entry => entry.time));
  if (recent.some(entry => !entry.reason && entry.outcome === "ok" && entry.time > lastFailed)) return;
  const newest = failed.reduce((latest, entry) => (entry.time > latest.time ? entry : latest));
  if (reasonWords(newest.reason!) === "logReasonLink") return fill(ctx, app, ctx.host.translate("passThroughReconnecting"));
  return ctx.host.translate("passThroughTrouble")
    .replace("{tool}", () => title(app))
    .replace("{count}", String(failed.length))
    .replace("{reason}", () => ctx.host.translate(reasonWords(failed[0].reason!)).toLowerCase())
    .replace("{device}", () => fill(ctx, app, "{device}"));
}

/** The launch of a client from before a restart that could not come back, while its process runs. */
export function lostOf(ctx: ProxyContext, app: ProxyApp): LostLaunch | undefined {
  const s = ctx.state;
  return s.lost.find(entry => entry.client === app.id);
}

/** The connections in use now on the link that a client's hub route takes, or nothing for any other route. */
export function hubStreams(ctx: ProxyContext, app: ProxyApp): number | undefined {
  const s = ctx.state;
  // The count is of the hub's own Pass-through link.
  return app.route.kind === "hubPassThrough" && !app.route.via ? s.linkStreams.hubs[app.route.hub] ?? 0 : undefined;
}

/** Words with a count and the limit of a link in them. */
export function countText(ctx: ProxyContext, key: Message, count: number, device = ""): string {
  const s = ctx.state;
  return ctx.host.translate(key).split("{count}").join(String(count)).split("{limit}").join(String(s.linkStreams.limit))
    .replace("{device}", () => device);
}

/** A status line about the link of a hub route near or at its limit, or nothing. */
export function streamsStatus(ctx: ProxyContext, app: ProxyApp): { text: string; warning: boolean; tip?: string } | undefined {
  const s = ctx.state;
  const count = hubStreams(ctx, app);
  if (count === undefined) return;
  const since = Date.now() / 1000 - troubleWindow;
  const refused = s.log.some(entry => entry.reason === "hubStreamsFull" && entry.peer === app.name && entry.time >= since);
  if (count >= s.linkStreams.limit || refused) {
    return { text: countText(ctx, "streamsFull", s.linkStreams.limit), warning: true, tip: ctx.host.translate("hubStreamsFull") };
  }
  if (count >= s.linkStreams.limit * nearShare) {
    return { text: countText(ctx, "streamsNear", count), warning: true, tip: countText(ctx, "streamsNearTip", count, fill(ctx, app, "{device}")) };
  }
}

/** The line under the chip: where it leaves from in gray, or what keeps it from opening in amber. */
export function cardStatus(ctx: ProxyContext, current: ProxyApp): { text: string; warning: boolean; running?: boolean; managed?: boolean; external?: boolean; tip?: string } {
  const s = ctx.state;
  const t = ctx.host.translate;
  if (s.installs && !installed(ctx, current)) {
    return { text: t("proxyMissing"), warning: false, tip: t("proxyMissingTip").replace("{tool}", () => title(current)) };
  }
  // Reopen asks here, beside its buttons.
  if (s.reopening === current.id) {
    return { text: t("reopenAsk"), warning: true, tip: t("reopenQuestion").replace("{tool}", () => title(current)) };
  }
  const gone = lostOf(ctx, current);
  if (gone) {
    const full = fill(ctx, current, t((gone.reason in lostReasons ? gone.reason : "restartRouteChanged") as Message)).replace("{tool}", () => title(current));
    return { text: t(lostReasons[gone.reason] ?? "statusRouteChanged"), warning: true, tip: full };
  }
  const reason = blocked(ctx, current);
  if (reason) {
    const short = shortReasons[reason];
    return { text: short ? fill(ctx, current, t(short)) : reasonText(ctx, current, reason), warning: true, tip: reasonText(ctx, current, reason) };
  }
  // A link near or at its limit says so before new connections fail.
  const full = streamsStatus(ctx, current);
  if (full) return full;
  // Connections that keep failing on their way to the device say so, so a failure is never silent.
  const trouble = troubleText(ctx, current);
  if (trouble) return { text: trouble, warning: true, tip: trouble };
  const tlsKey = tlsKeyOf(current.route);
  const tls = tlsKey ? tlsView(ctx, tlsKey) : undefined;
  if (tls?.state === "inspected") return { text: tls.text!, warning: true, tip: tls.text };
  // A desktop app that is open without its connection says what to do; one that is open says whether Lazy Worker opened it.
  if (needsRestart(ctx, current)) {
    return { text: t("statusExternalNoRoute"), warning: true, external: true, tip: t("clientAppRestartTip").replace("{tool}", () => title(current)) };
  }
  if (runningApp(ctx, current)) {
    if (managedApp(ctx, current)) {
      return { text: t("statusManagedByApp"), warning: false, running: true, managed: true };
    }
    return {
      text: t("statusOpenedOutside"),
      warning: false,
      running: true,
      external: true,
      tip: t("statusOpenedOutsideTip").replace("{tool}", () => title(current)),
    };
  }
  const { route } = current;
  if (route.kind === "plan") return { text: t("statusOpensAsUsual"), warning: false };
  if (route.kind === "provider") return { text: t("routeFromHere"), warning: false };
  return { text: fill(ctx, current, t("statusLeavesFrom")), warning: false };
}
