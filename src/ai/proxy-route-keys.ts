import type { ClientRoute } from "../bridge/desktop-types";
import type { Message } from "../i18n/messages";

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
