import { desktop, type ProxyApp } from "../bridge/desktop";
import { errorKey } from "../ui/model-picker";
import type { ProxyContext } from "./proxy-context";
import { checkDevice, readHubs, refreshDevices } from "./proxy-devices";

// What the view asks the app for: the line each client runs, the copied lines, the requests, the links, and which
// desktop apps run. Each read renders again only when its answer changed.

/** How often the paired devices are checked while a client tool's modal shows, in milliseconds. */
const devicePoll = 10_000;

/** What a client's line depends on. Another value asks the app for the line again. */
export function lineSignature(ctx: ProxyContext, app: ProxyApp): string {
  return JSON.stringify([app.route, app.command, app.models, ctx.providers.servers().map(server => [server.id, server.port, server.models])]);
}

/** Asks the app for the line of a client whose modal shows, once per route. */
export function readLine(ctx: ProxyContext, app: ProxyApp): void {
  const s = ctx.state;
  if (s.locked !== undefined) return;
  const signature = lineSignature(ctx, app);
  if (s.commandLines.get(app.id)?.signature === signature) return;
  s.commandLines.set(app.id, { signature });
  // The app builds the line from the saved clients, so it waits for the change that is saving now.
  void ctx.host.saved().then(() => desktop.previewProxyCommand(app.id)).then(line => ({ line }), error => ({ error: errorKey(error, "proxyLaunchFailed") }))
    .then(result => {
      if (s.commandLines.get(app.id)?.signature !== signature) return;
      s.commandLines.set(app.id, { signature, ...result });
      ctx.calls.render();
    });
}

export async function readCopies(ctx: ProxyContext): Promise<void> {
  const s = ctx.state;
  if (s.locked !== undefined) return;
  try {
    const next = await desktop.getProxyCopies();
    if (JSON.stringify(next) === JSON.stringify(s.copies)) return;
    s.copies = next;
  } catch {
    return;
  }
  ctx.calls.render();
}

/** Checks the devices again while a client tool's modal shows, so one that comes online offers its providers. */
export function watchDevices(ctx: ProxyContext, on: boolean): void {
  const s = ctx.state;
  window.clearInterval(s.deviceTicker);
  s.deviceTicker = on ? window.setInterval(() => {
    for (const device of s.pairedDevices) void checkDevice(ctx, device.id, false);
    void readHubs(ctx);
    void readCopies(ctx);
    // A desktop app that quit lets its Open work again.
    refreshInstalls(ctx);
  }, devicePoll) : undefined;
}

export function refreshPeers(ctx: ProxyContext): void {
  const s = ctx.state;
  if (!s.running) s.peers = [];
  if (s.locked || ctx.view.hidden || performance.now() - s.peersRequested < 900) return;
  s.peersRequested = performance.now();
  // A desktop app that leaves through another device's Pass-through logs here too, while it runs, in
  // either role: its failures show as a note on its route.
  void desktop.getProxyLog().catch(() => []).then(current => {
    s.log = current;
    ctx.calls.render();
  });
  if (s.locked === undefined) {
    void desktop.getLinkStreams().catch(() => undefined).then(current => {
      if (!current || JSON.stringify(current) === JSON.stringify(s.linkStreams)) return;
      s.linkStreams = current;
      ctx.calls.render();
    });
  }
  if (s.settings?.role !== "server") return;
  void ctx.providers.refreshLog().then(() => ctx.calls.render());
  if (!s.running) return;
  void desktop.getProxyPeers().catch(() => []).then(current => {
    s.peers = current;
    ctx.calls.render();
  });
}

/** Reads which tools are on this Mac and which desktop apps run now. */
export function refreshInstalls(ctx: ProxyContext): void {
  const s = ctx.state;
  void desktop.detectProxyApps().catch(() => undefined).then(current => {
    if (!current || JSON.stringify(current) === JSON.stringify(s.installs)) return;
    s.installs = current;
    ctx.calls.render();
  });
  // The apps that run here are the person's own, so a window that controls another device reads none.
  if (s.locked !== undefined) return;
  void desktop.getLostLaunches().catch(() => undefined).then(current => {
    if (!current || JSON.stringify(current) === JSON.stringify(s.lost)) return;
    s.lost = current;
    if (s.reopening && !s.lost.some(entry => entry.client === s.reopening && entry.reopen)) s.reopening = undefined;
    ctx.calls.render();
  });
}

export function refreshEnvironment(ctx: ProxyContext): void {
  const s = ctx.state;
  refreshInstalls(ctx);
  if (s.devicesAsked && (s.settings?.role === "client" || (!desktop.remote && !ctx.view.hidden))) void refreshDevices(ctx, false);
}
