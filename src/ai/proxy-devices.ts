import { desktop, type BridgedShare, type ClientRoute, type HubShare, type HubShareList, type PassThroughCheck, type SharedProviderServer, type TlsIssuer } from "../bridge/desktop";
import { isLinkError } from "../bridge/remote";
import type { Message } from "../i18n/messages";
import { errorKey } from "../ui/model-picker";
import type { ProxyContext } from "./proxy-context";

// The paired devices, the hubs that share with this device, and what each one answers: read from the app, kept in the
// state of the view, and only ever set as text, because the names come from those devices.

/** After this many milliseconds a power change of another device says that it waits for that device. */
const waitNote = 3_000;
/** The key of the Pass-through of a device among its power changes, which a provider id never is. */
export const passThroughKey = "pass-through";

/** Runs the check of a device. The app keeps its answer, so `again` asks for a new one. */
export async function checkTls(ctx: ProxyContext, device: string, again: boolean): Promise<void> {
  const s = ctx.state;
  if (s.tlsChecks.get(device) === "checking") return;
  s.tlsChecks.set(device, "checking");
  const fresh = again || s.tlsStale.has(device);
  let check: PassThroughCheck;
  try {
    // A hub's check is kept under `hub:<id>`.
    check = device.startsWith("hub:") ? await desktop.checkHubPassThrough(device.slice("hub:".length), fresh)
      : await desktop.checkPassThrough(device, fresh);
  } catch {
    check = { hosts: [], checkedAt: 0 };
  }
  // A Pass-through that went off while the check ran keeps no answer.
  if (s.tlsChecks.get(device) === "checking") {
    s.tlsChecks.set(device, check);
    if (fresh) s.tlsStale.delete(device);
  }
  ctx.calls.render();
}

/** Forgets the check of a device, so the next one runs anew. */
export function dropTls(ctx: ProxyContext, device: string): void {
  const s = ctx.state;
  if (!s.tlsChecks.has(device)) return;
  s.tlsChecks.delete(device);
  s.tlsStale.add(device);
}

/** The name of who signed a certificate. It comes from the network of another device, so it is only ever set as text. */
export function issuerText(ctx: ProxyContext, issuer: TlsIssuer): string {
  const { commonName: name, organization } = issuer;
  if (name && organization && name !== organization) return `${name}, ${organization}`;
  return name ?? organization ?? ctx.host.translate("tlsIssuerUnknown");
}

/** What the check of a device says: nothing yet, running, verified, inspected, or not checked. */
export function tlsView(ctx: ProxyContext, device: string): { state: "none" | "checking" | "verified" | "inspected" | "unchecked"; text?: string } {
  const s = ctx.state;
  const check = s.tlsChecks.get(device);
  if (!check) return { state: "none" };
  if (check === "checking") return { state: "checking", text: ctx.host.translate("tlsChecking") };
  const inspected = check.hosts.find(entry => entry.state === "untrustedIssuer");
  if (inspected?.state === "untrustedIssuer") {
    return {
      state: "inspected",
      text: ctx.host.translate("tlsInspected").replace("{device}", () => deviceName(ctx, device.replace(/^hub:/, ""))).replace("{issuer}", () => issuerText(ctx, inspected.issuer)),
    };
  }
  const issuers = [...new Set(check.hosts.flatMap(entry => entry.state === "verified" ? [issuerText(ctx, entry.issuer)] : []))];
  if (issuers.length > 0) return { state: "verified", text: ctx.host.translate("tlsVerified").replace("{issuer}", () => issuers.join("; ")) };
  return { state: "unchecked", text: ctx.host.translate("tlsUnchecked") };
}

export async function readShared(ctx: ProxyContext, id: string): Promise<void> {
  const s = ctx.state;
  try {
    s.sharedCache.set(id, await desktop.remoteSharedProviders(id));
  } catch (error) {
    if (isLinkError(error)) s.deviceOnline.set(id, false);
    else if (!s.sharedCache.has(id) || s.sharedCache.get(id) === "failed") s.sharedCache.set(id, "failed");
  }
  ctx.calls.render();
}

/** Reads what the hubs share with this Mac. A window that controls another device never reads it. */
export async function readHubs(ctx: ProxyContext): Promise<void> {
  const s = ctx.state;
  if (s.locked !== undefined) return;
  try {
    s.hubShares = await desktop.getHubShares();
    s.hubsLoaded = true;
  } catch {
    // The groups keep what they showed.
    return;
  }
  ctx.calls.render();
}

export function hubOf(ctx: ProxyContext, id: string): HubShareList | undefined {
  const s = ctx.state;
  return s.hubShares.find(hub => hub.hub === id);
}

export function hubName(ctx: ProxyContext, id: string): string {
  return hubOf(ctx, id)?.name ?? ctx.host.translate("routeOtherDevice");
}

/** What a hub bridges from the device `via` of a route, while the hub says so. */
export function bridgedOf(ctx: ProxyContext, route: { hub: string; via?: string }): BridgedShare | undefined {
  return route.via === undefined ? undefined : hubOf(ctx, route.hub)?.shares.bridged?.find(device => device.device === route.via);
}

/** Where a route through a hub leaves from: the hub, or the device it bridges, "Office via Studio". Names are text. */
export function hubPlace(ctx: ProxyContext, route: { hub: string; via?: string }): string {
  if (route.via === undefined) return hubName(ctx, route.hub);
  const device = bridgedOf(ctx, route)?.name ?? ctx.host.translate("routeOtherDevice");
  return ctx.host.translate("routeViaHub").replace("{device}", () => device).replace("{hub}", () => hubName(ctx, route.hub));
}

/** The key a route's TLS check is kept under: its device, or `hub:<id>` for what a hub shares. */
export function tlsKeyOf(route: ClientRoute): string | undefined {
  // The hub checks only its own Pass-through, so a bridged one has no check here.
  return route.kind === "devicePlan" ? route.device : route.kind === "hubPassThrough" && !route.via ? `hub:${route.hub}` : undefined;
}

/** Checks one device. It reads what the device shares when it comes online, or always with `reread`. */
export async function checkDevice(ctx: ProxyContext, id: string, reread: boolean): Promise<void> {
  const s = ctx.state;
  const online = await desktop.checkDevice(id).catch(() => undefined);
  if (online === undefined) return;
  const was = s.deviceOnline.get(id);
  s.deviceOnline.set(id, online);
  if (online && (reread || was !== true || !s.sharedCache.has(id))) await readShared(ctx, id);
  else ctx.calls.render();
}

/**
 * Reads the paired devices and checks each one. A window that controls another device never reads them.
 * It ends when every device answered its check, and its list when it was read again.
 */
export async function refreshDevices(ctx: ProxyContext, reread: boolean): Promise<void> {
  const s = ctx.state;
  if (s.locked !== undefined) return;
  s.devicesAsked = true;
  const hubs = readHubs(ctx);
  const overview = await desktop.getDevices().catch(() => undefined);
  if (!overview) {
    await hubs;
    return;
  }
  s.pairedDevices = overview.devices;
  s.shareCounts = overview.shared;
  s.devicesLoaded = true;
  ctx.providers.render(ctx.host.providerLockTip?.());
  for (const id of [...s.sharedCache.keys()]) if (!s.pairedDevices.some(device => device.id === id)) s.sharedCache.delete(id);
  for (const device of s.pairedDevices) {
    if (device.online !== null && !s.deviceOnline.has(device.id)) s.deviceOnline.set(device.id, device.online);
  }
  ctx.calls.render();
  await Promise.all([hubs, ...s.pairedDevices.map(device => checkDevice(ctx, device.id, reread))]);
}

/** "Shared with your 3 Macs": the devices this Mac controls that get a service. Nothing while it controls none. */
export function sharedText(ctx: ProxyContext, count: number): string {
  const s = ctx.state;
  if (!s.devicesLoaded || s.pairedDevices.length === 0) return "";
  if (count === 0) return ctx.host.translate("sharedWithNone");
  return count === 1 ? ctx.host.translate("sharedWithOne") : ctx.host.translate("sharedWithMany").replace("{count}", String(count));
}

/** Changes what this Mac, as the hub, keeps back from every device it controls, then reads the devices again. */
export async function shareWithAll(ctx: ProxyContext, change: (share: HubShare) => HubShare): Promise<void> {
  const s = ctx.state;
  try {
    for (const device of s.pairedDevices) await desktop.setHubShare(device.id, change(device.share));
  } catch (error) {
    ctx.host.fail(errorKey(error, "saveFailed"));
  }
  await refreshDevices(ctx, false);
}

export function deviceName(ctx: ProxyContext, id: string): string {
  const s = ctx.state;
  return s.pairedDevices.find(device => device.id === id)?.name ?? ctx.host.translate("routeOtherDevice");
}

/**
 * Turns the gateway of a provider server of another device on or off there. It needs Control on that device. The
 * device may wait for its person, whose Keychain may ask first, so after a moment the row says so. A failure says
 * why under the row, and the button comes back.
 */
export async function setRemotePower(ctx: ProxyContext, device: string, server: SharedProviderServer): Promise<void> {
  await changeRemote(ctx, device, server.id, "providerStartFailed", () => desktop.remoteSetProviderActive(device, server.id, !server.on));
}

/**
 * Turns the Pass-through of another device on or off there. It needs Control on that device, and the change is a
 * security event there.
 */
export async function setRemotePassThrough(ctx: ProxyContext, device: string, on: boolean): Promise<void> {
  await changeRemote(ctx, device, passThroughKey, "proxyStartFailed", async () => {
    await desktop.remoteSetToolActive(device, "proxy", !on);
  });
}

/** Runs one power change of another device. After a moment its row says that it waits, and a failure says why. */
export async function changeRemote(ctx: ProxyContext, device: string, item: string, fallback: Message, change: () => Promise<void>): Promise<void> {
  const s = ctx.state;
  const key = `${device} ${item}`;
  if (s.remotePending.has(key)) return;
  s.remotePending.add(key);
  s.remoteNotes.delete(key);
  ctx.calls.render();
  const waiting = window.setTimeout(() => {
    s.remoteNotes.set(key, ctx.host.translate("routePowerWaiting").replace("{device}", () => deviceName(ctx, device)));
    ctx.calls.render();
  }, waitNote);
  try {
    await change();
    window.clearTimeout(waiting);
    s.remoteNotes.delete(key);
  } catch (error) {
    window.clearTimeout(waiting);
    // A long wait is no sign that the device went away: it answered its checks.
    if (isLinkError(error) && error !== "sshTimeout") s.deviceOnline.set(device, false);
    s.remoteNotes.set(key, ctx.host.translate(errorKey(error, fallback)));
  }
  await readShared(ctx, device);
  s.remotePending.delete(key);
  ctx.calls.render();
}

/** Reads the full model list of a provider server of another device once while the modal shows. */
export async function readRemoteModels(ctx: ProxyContext, device: string, server: string): Promise<void> {
  const s = ctx.state;
  const key = `${device} ${server}`;
  if (s.remoteModels.has(key)) return;
  s.remoteModels.set(key, "loading");
  ctx.calls.render();
  try {
    s.remoteModels.set(key, await desktop.remoteListProviderModels(device, server));
  } catch {
    s.remoteModels.set(key, "failed");
  }
  ctx.calls.render();
}

export function onlineOf(ctx: ProxyContext, id: string): boolean | undefined {
  const s = ctx.state;
  return s.deviceOnline.get(id);
}

/** The provider server of a device that a route names, while this Mac knows what that device shares. */
export function sharedOf(ctx: ProxyContext, route: ClientRoute): SharedProviderServer | undefined {
  const s = ctx.state;
  // A provider server that a hub shares with this Mac: the hub's own list says what it is.
  if (route.kind === "hubProvider") {
    const servers = route.via === undefined ? hubOf(ctx, route.hub)?.shares.providers : bridgedOf(ctx, route)?.providers;
    return servers?.find(server => server.id === route.server);
  }
  if (route.kind !== "deviceProvider") return undefined;
  const shared = s.sharedCache.get(route.device);
  return shared && shared !== "failed" ? shared.servers.find(server => server.id === route.server) : undefined;
}
