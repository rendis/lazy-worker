import type { SystemCapability, SystemFacts, SystemName } from "../system";

const every: readonly SystemCapability[] = [
  "processes", "jobs", "terminal", "applications", "remoteFiles", "secrets", "controlled", "remoteLogin", "screenSharing", "deviceWindows", "linkPriority", "discovery",
  "keepAwake", "lidSleep", "notifications", "clipboard", "loginItem", "settings", "meetings", "whiteboard", "launcher", "buttonsOverPage", "glass", "captureSignal", "handwriting",
];
/** What `platform/windows/mod.rs` declares. */
const windows: readonly SystemCapability[] = [
  "processes", "jobs", "terminal", "secrets", "keepAwake", "notifications", "clipboard", "controlled", "loginItem", "settings", "discovery", "launcher", "whiteboard",
];

/** What `platform/linux/mod.rs` declares. */
const linux: readonly SystemCapability[] = [
  "processes", "jobs", "terminal", "applications", "secrets", "keepAwake", "lidSleep", "notifications", "clipboard", "loginItem", "settings", "launcher", "discovery", "controlled", "remoteLogin", "remoteFiles", "whiteboard", "meetings", "screenSharing",
  "deviceWindows", "captureSignal", "handwriting",
];
const lists: Record<SystemName, readonly SystemCapability[]> = { macos: every, windows, linux };

/** The system that a browser preview shows: macOS, or another one with `?system=<name>`. */
export function previewSystem(name: SystemName = asked()): SystemFacts {
  const has = lists[name];
  return {
    name,
    can: Object.fromEntries(every.map(capability => [capability, has.includes(capability)])) as SystemFacts["can"],
    awake: { systemIdle: true, display: true, disk: name === "macos", systemOnCharger: true, userActive: name !== "windows" },
  };
}

function asked(): SystemName {
  const name = typeof location === "undefined" ? null : new URLSearchParams(location.search).get("system");
  return name && name in lists ? name as SystemName : "macos";
}
