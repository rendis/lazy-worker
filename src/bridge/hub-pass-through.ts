import type { HubShareList, MeetingsOutput } from "./desktop-types";

/**
 * Shared Hub Pass-through discovery and availability helpers used across features (AI apps and Meetings) without
 * crossing feature layer boundaries. Everything here operates strictly on the sanitized data from `getHubShares`.
 */
export type HubPassThroughItem = {
  /** Stable key identifying this Hub Pass-through target (`hub:<id>` or `hub:<id>:via:<device>`). */
  key: string;
  hub: string;
  hubName: string;
  via?: string;
  viaName?: string;
  /** Whether Pass-through is currently turned on at the serving device (always true for bridged entries). */
  on: boolean;
  /** Whether the Hub's SSH link for this Pass-through service is currently up. */
  ready: boolean;
  /** True only when the Hub shares it, Pass-through is on, and its link is currently ready. */
  available: boolean;
};

export type HubPassThroughState = "checking" | "available" | "off" | "offline" | "gone";

/** Stable key for a Hub Pass-through target, matching direct and bridged routes. */
export function hubPassThroughKey(hub: string, via?: string): string {
  return via ? `hub:${hub}:via:${via}` : `hub:${hub}`;
}

/** The `ready` map key reported by `getHubShares` for a direct or bridged Pass-through service. */
export function hubPassThroughServiceKey(via?: string): string {
  return via ? `via:${via}:passthrough` : "passthrough";
}

/** Lists every Pass-through option currently shared by hubs (direct Hub first, then each bridged device per hub). */
export function hubPassThroughItems(hubs: readonly HubShareList[]): HubPassThroughItem[] {
  const items: HubPassThroughItem[] = [];
  for (const hub of hubs) {
    if (hub.shares.passThrough) {
      const on = hub.shares.passThroughOn;
      const ready = hub.ready[hubPassThroughServiceKey()] === true;
      items.push({
        key: hubPassThroughKey(hub.hub),
        hub: hub.hub,
        hubName: hub.name,
        on,
        ready,
        available: on && ready,
      });
    }
    for (const bridged of hub.shares.bridged ?? []) {
      if (!bridged.passThrough) continue;
      const ready = hub.ready[hubPassThroughServiceKey(bridged.device)] === true;
      items.push({
        key: hubPassThroughKey(hub.hub, bridged.device),
        hub: hub.hub,
        hubName: hub.name,
        via: bridged.device,
        viaName: bridged.name,
        on: true,
        ready,
        available: ready,
      });
    }
  }
  return items;
}

/** Finds a specific direct or bridged Hub Pass-through entry in the latest `getHubShares` snapshot. */
export function findHubPassThrough(hubs: readonly HubShareList[], hub: string, via?: string): HubPassThroughItem | undefined {
  return hubPassThroughItems(hubs).find(item => item.hub === hub && item.via === via);
}

/** Current availability state of a saved Hub Pass-through target. Never reports `available` until verified. */
export function hubPassThroughState(
  hubs: readonly HubShareList[],
  hubsKnown: boolean,
  hub: string,
  via?: string,
): HubPassThroughState {
  if (!hubsKnown) return "checking";
  const item = findHubPassThrough(hubs, hub, via);
  if (!item) return "gone";
  if (!item.on) return "off";
  if (!item.ready) return "offline";
  return "available";
}

/** Whether two `MeetingsOutput` values name the exact same exit. */
export function sameMeetingsOutput(a: MeetingsOutput, b: MeetingsOutput): boolean {
  if (a.kind !== b.kind) return false;
  if (a.kind === "direct") return true;
  if (a.kind === "device" && b.kind === "device") return a.device === b.device;
  if (a.kind === "hub" && b.kind === "hub") return a.hub === b.hub && (a.via ?? undefined) === (b.via ?? undefined);
  return false;
}
