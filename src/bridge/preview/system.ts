// The sample bell, update, permissions, and clipboard of a browser preview.
import { type AppNotification, type NotificationPermission, type UpdateStatus } from "../desktop-types";
import { previewQuery } from "./base";
import { previewGate } from "./gate";

let previewUpdate: UpdateStatus = { version: null, back: false, checked: null };
/** The bell of a browser preview: a sample of each kind, some read. `?bell-empty` starts it empty. */
const previewNow = Math.floor(Date.now() / 1000);
let previewNotifications: AppNotification[] = previewQuery.has("bell-empty") ? [] : [
  { id: "p1", at: previewNow - 10, kind: "update", key: "notifyUpdate", params: { version: "0.9.2", detail: "restartToUpdate" }, route: "settings", live: true },
  { id: "p2", at: previewNow - 480, kind: "error", key: "caffeinate", params: { detail: "workerUnavailable" }, route: "caffeinate", live: true },
  { id: "p4", at: previewNow - 3 * 3600, kind: "info", key: "peerLeft", params: { name: "MacBook Air" }, route: "devices" },
  // The live entry of the downloads of Meetings, while the preview has them running.
  ...(previewQuery.get("meetings") === "models-missing"
    ? [{ id: "p5", at: previewNow - 180, kind: "info" as const, key: "meetingsDownloadsLive", params: { percent: "46%", detail: "meetingsDownloadsLiveDetail" }, route: "meetings:downloads", live: true }]
    : []),
];
const notificationListeners = new Set<() => void>();
function previewNotificationsChanged(): void {
  for (const listener of notificationListeners) listener();
}

export async function getNotificationPermission(): Promise<NotificationPermission> {
  return previewQuery.has("notify-denied") ? "denied" : previewQuery.has("notify-ask") ? "notDetermined" : "authorized";
}

export async function listNotifications(): Promise<AppNotification[]> {
  return previewNotifications.map(entry => ({ ...entry, params: { ...entry.params } }));
}

export async function dismissNotifications(ids: string[]): Promise<void> {
  previewNotifications = previewNotifications.filter(entry => !ids.includes(entry.id));
  previewNotificationsChanged();
}

export async function dismissNotificationRoute(route: string, kind: AppNotification["kind"] | null = null): Promise<void> {
  const before = previewNotifications.length;
  previewNotifications = previewNotifications.filter(entry => entry.route !== route || (kind !== null && entry.kind !== kind));
  if (previewNotifications.length !== before) previewNotificationsChanged();
}

export async function clearNotifications(): Promise<void> {
  previewNotifications = [];
  previewNotificationsChanged();
}

export async function recordNotification(kind: "error" | "info", key: string, params: Record<string, string>, route: string | null): Promise<void> {
  const at = Math.floor(Date.now() / 1000);
  previewNotifications = [{ id: `p${at}-${previewNotifications.length}`, at, kind, key, params, route }, ...previewNotifications].slice(0, 100);
  previewNotificationsChanged();
}

export async function onNotificationsChanged(refresh: () => void): Promise<void> {
  notificationListeners.add(refresh);
}

export async function copyMeetingText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    throw "copyFailed";
  }
}

export async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    throw "copyFailed";
  }
}

export async function requestActivityAccessibility(): Promise<void> {
  previewGate("requestActivityAccessibility");
}

export async function getUpdateStatus(): Promise<UpdateStatus> {
  return previewUpdate;
}

export async function checkForUpdate(): Promise<UpdateStatus> {
  await new Promise(resolve => setTimeout(resolve, 700));
  // A preview finds an update with `?update=<version>`, and the way back from a beta with `?update=<version>&back`.
  previewUpdate = { version: previewQuery.get("update"), back: previewQuery.has("back"), checked: Math.floor(Date.now() / 1000) };
  return previewUpdate;
}
