import "./devices.css";
import { createContext, type DevicesContext, type Host } from "./device-context";
import { mountDeviceUi } from "./device-ui";
import { mountDeviceNav } from "./device-nav";
import { mountDeviceLive } from "./device-live";
import { mountActionRows } from "./device-action-rows";
import { mountDeviceApps } from "./device-apps";
import { mountDeviceShare } from "./device-share";
import { mountRemoteDevice } from "./device-remote";
import { mountControllers } from "./device-controllers";
import { mountThisDevice } from "./device-this";
import { mountDeviceAccess } from "./device-access";
import { mountDeviceLeaving } from "./device-leaving";
import { mountConnectDevice } from "./device-connect";
import { mountAllowControl } from "./device-pairing";
import { mountDeviceCards } from "./device-cards";
import { mountDeviceUpdates } from "./device-updates";
import { mountDevicesView } from "./device-view";

/**
 * The Devices view: one context (`DevicesContext`) holds the state and what each part offers the others, and each part
 * mounts in turn. A part uses at once only what an earlier part gave it, and what a later part gives only inside a function.
 */
export function mountDevices(host: Host) {
  const ctx = createContext(host) as DevicesContext;
  Object.assign(ctx, mountDeviceUi(ctx));
  Object.assign(ctx, mountDeviceNav(ctx));
  Object.assign(ctx, mountDeviceLive(ctx));
  Object.assign(ctx, mountActionRows(ctx));
  Object.assign(ctx, mountDeviceApps(ctx));
  Object.assign(ctx, mountDeviceShare(ctx));
  Object.assign(ctx, mountRemoteDevice(ctx));
  Object.assign(ctx, mountControllers(ctx));
  Object.assign(ctx, mountThisDevice(ctx));
  Object.assign(ctx, mountDeviceAccess(ctx));
  Object.assign(ctx, mountDeviceLeaving(ctx));
  Object.assign(ctx, mountConnectDevice(ctx));
  Object.assign(ctx, mountAllowControl(ctx));
  Object.assign(ctx, mountDeviceCards(ctx));
  Object.assign(ctx, mountDeviceUpdates(ctx));
  const view = mountDevicesView(ctx);
  Object.assign(ctx, view);
  const { refresh, render, reset, readMailboxes } = view;
  /** Opens this device on its Access tab, with the focus on the way to turn on or protect remote access. */
  function showAccess(): void {
    ctx.select("this");
    ctx.revealAccess?.();
  }
  /** Selects a device that this one controls, or this device itself (`this`), where the devices that control it are. */
  function showDevice(id: string): void {
    ctx.select(id === "this" ? "this" : `r:${id}`);
  }
  /** From AI apps, go straight to the chosen device's existing Share tab. */
  function showShare(id: string): void {
    const device = ctx.overview?.devices.find(entry => entry.id === id);
    if (!device || device.refusal != null || ctx.overview?.leaving.some(entry => entry.id === id)) return;
    showDevice(id);
    ctx.detailHost.querySelector<HTMLButtonElement>('.device-pane[data-open] [data-tab="share"]')?.click();
  }
  /** Opens the permissions window of a device that controls this one, on Permissions of this device, lit at `focus`. */
  function showPermissions(peer: string, focus?: "files" | "shell"): void {
    ctx.select("this");
    ctx.detailHost.querySelector<HTMLButtonElement>('.device-pane[data-open] [data-tab="who"]')?.click();
    const open = (): void => ctx.openPermissions(peer, focus);
    if (ctx.overview?.thisDevice.controllers.some(({ id }) => id === peer)) window.setTimeout(open, 280);
    else void ctx.refresh().then(() => window.setTimeout(open, 280));
  }
  return { refresh, render, reset, readMailboxes, showAccess, showDevice, showShare, showPermissions };
}
