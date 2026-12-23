import { desktop, type HubShare, type PassThroughCheck, type SharedProviderServer } from "../bridge/desktop";
import { isLinkError } from "../bridge/remote";
import type { Message } from "../i18n/messages";
import { errorKey } from "../ui/model-picker";
import type { ProxyContext } from "./proxy-context";
import { deviceName } from "./proxy-lookups";
export { bridgedOf, deviceName, hubName, hubOf, hubPlace, issuerText, onlineOf, sharedOf, tlsKeyOf, tlsView } from "./proxy-lookups";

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
    s.remoteNotes.set(key, ctx.host.translate(errorKey(error, fallback)).replace("{name}", () => deviceName(ctx, device)));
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
