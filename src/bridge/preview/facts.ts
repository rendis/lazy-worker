import type { SystemCapability, SystemFacts } from "../system";

const every: readonly SystemCapability[] = [
  "processes", "jobs", "terminal", "applications", "remoteFiles", "secrets", "controlled", "remoteLogin", "screenSharing", "deviceWindows", "discovery",
  "keepAwake", "lidSleep", "notifications", "clipboard", "loginItem", "settings", "meetings", "whiteboard", "launcher", "buttonsOverPage", "glass", "captureSignal", "handwriting",
];
/** What `platform/windows/mod.rs` declares. */
const windows: readonly SystemCapability[] = [
  "processes", "jobs", "terminal", "secrets", "keepAwake", "notifications", "clipboard", "controlled", "loginItem", "settings", "discovery", "launcher", "whiteboard",
];

/** The system that a browser preview shows: macOS, or Windows with `?system=windows`. */
export function previewSystem(name: "macos" | "windows" = asked()): SystemFacts {
  const has = name === "windows" ? windows : every;
  return {
    name,
    can: Object.fromEntries(every.map(capability => [capability, has.includes(capability)])) as SystemFacts["can"],
    awake: { systemIdle: true, display: true, disk: name === "macos", systemOnCharger: true, userActive: name === "macos" },
  };
}

function asked(): "macos" | "windows" {
  return typeof location !== "undefined" && new URLSearchParams(location.search).get("system") === "windows" ? "windows" : "macos";
}
