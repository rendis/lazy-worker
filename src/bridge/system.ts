// What the system of this device lets Lazy Worker do. The app gives it before any script runs (`system_facts` in main.rs),
// so a view never offers first what the system lacks. A window that controls another device also reads its own system here.
import { useWordsOf } from "../i18n/systems";
import { previewSystem } from "./preview/facts";

export type SystemCapability =
  | "processes" | "jobs" | "terminal" | "applications" | "remoteFiles" | "secrets" | "remoteLogin" | "screenSharing" | "deviceWindows" | "linkPriority"
  | "discovery" | "keepAwake" | "lidSleep" | "notifications" | "clipboard" | "loginItem" | "settings" | "meetings" | "whiteboard"
  | "launcher" | "buttonsOverPage" | "glass" | "captureSignal" | "handwriting";
export type SystemName = "macos" | "linux" | "windows";
export type SystemFacts = {
  name: SystemName | "other";
  can: Record<SystemCapability, boolean>;
  /** What a hold of Keep awake can mean here. */
  awake: { systemIdle: boolean; display: boolean; disk: boolean; systemOnCharger: boolean; userActive: boolean };
};

declare global {
  interface Window { __LAZY_WORKER_SYSTEM__?: SystemFacts }
}

export const system: SystemFacts = (typeof window === "undefined" ? undefined : window.__LAZY_WORKER_SYSTEM__) ?? previewSystem();
useWordsOf(system.name);
if (typeof document !== "undefined") document.documentElement.dataset.system = system.name;

/** Whether this system has what `need` names: a capability, or an option of Keep awake as `awake.disk`. */
function has(need: string): boolean {
  return need.startsWith("awake.") ? system.awake[need.slice("awake.".length) as keyof SystemFacts["awake"]] : system.can[need as SystemCapability];
}

/**
 * Takes out of the page what needs something this system lacks (`data-needs="<capability>"`), and the line that says so
 * where the system has it (`data-lacks="<capability>"`).
 */
export function dropUnsupported(page: ParentNode): void {
  for (const node of page.querySelectorAll<HTMLElement>("[data-needs], [data-lacks]")) {
    const { needs, lacks } = node.dataset;
    if ((!needs || has(needs)) && (!lacks || !has(lacks))) continue;
    node.dataset.missing = "";
    node.inert = true;
  }
}
