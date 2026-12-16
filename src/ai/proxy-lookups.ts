import type { BridgedShare, ClientRoute, HubShareList, SharedProviderServer, TlsIssuer } from "../bridge/desktop-types";
import type { ProxyContext } from "./proxy-context";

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

export function deviceName(ctx: ProxyContext, id: string): string {
  const s = ctx.state;
  return s.pairedDevices.find(device => device.id === id)?.name ?? ctx.host.translate("routeOtherDevice");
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
