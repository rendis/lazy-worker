// The settings that a browser preview keeps in local storage.
import {
  type CaffeinateSettings, type ClientRoute, type LauncherShortcut, type MirrorAutoClose, type NotificationSettings, type Preferences, type ProxyApp, type ProxySettings, type RunFor,
  type Theme, type UpdateChannel, builtInClient, builtInClients, defaultLauncherShortcut, defaultWhiteboardShortcut, defaults, noClientModels,
} from "../desktop-types";
import { type Viewer } from "../remote";
import { type ToolId } from "../tools";
import { previewQuery, previewVersion } from "./base";
import { previewGate } from "./gate";

const previewKey = "lazy-worker-preview-preferences";
export function loadPreviewPreferences(): Preferences {
  const stored = localStorage.getItem(previewKey);
  if (!stored) return defaults;
  const saved = JSON.parse(stored) as Omit<Partial<Preferences>, "caffeinate"> & {
    duration?: "minutes15" | "minutes30" | "hour" | "untilStopped";
    caffeinate?: Omit<Partial<CaffeinateSettings>, "mode"> & { mode?: CaffeinateSettings["mode"] | "command" };
  };
  const { mode, flags, seconds, pid } = saved.caffeinate ?? {};
  // A preview saved before the route keeps what it chose, as the native migration does. The typed Pass-through
  // address is gone, so a route through it leaves from this Mac.
  type OldApp = Omit<ProxyApp, "route"> & {
    route?: ClientRoute | { kind: "passThrough" }; connection?: "direct" | "proxy"; provider?: string | null; variant?: "app" | "code";
  };
  const routeOf = ({ route, provider }: OldApp): ClientRoute => route && route.kind !== "passThrough" ? route
    : provider && !route ? { kind: "provider", server: provider } : { kind: "plan" };
  // The address list and the typed server address of before are gone.
  const { allowed: _allowed, server: _server, ...savedProxy } = (saved.proxy ?? {}) as Partial<ProxySettings> & { allowed?: unknown; server?: unknown };
  // A preview saved before Run for moves its duration and schedule as the native migration does.
  const { duration, ...current } = saved;
  const oldSeconds = { minutes15: 900, minutes30: 1800, hour: 3600, untilStopped: 900 };
  const activityRun: RunFor = saved.activityRun ?? (duration
    ? { mode: duration === "untilStopped" ? "untilStopped" : "timer", seconds: oldSeconds[duration], pid: null }
    : defaults.activityRun);
  if (!saved.activityRun && saved.schedule?.enabled) activityRun.mode = "schedule";
  return {
    ...defaults,
    ...current,
    activityRun,
    quickStart: { ...defaults.quickStart, ...saved.quickStart },
    lastUsed: { ...defaults.lastUsed, ...saved.lastUsed },
    notifications: { ...defaults.notifications, ...saved.notifications },
    launcherShortcut: { ...defaultLauncherShortcut, ...saved.launcherShortcut },
    whiteboardShortcut: { ...defaultWhiteboardShortcut, ...saved.whiteboardShortcut },
    meetings: { ...defaults.meetings, ...saved.meetings },
    proxy: {
      ...defaults.proxy,
      ...savedProxy,
      // A built-in Claude or Codex becomes the client of its saved form, as the native migration does, and the other
      // form starts from its defaults.
      apps: arrangeClients(((saved.proxy?.apps ?? defaults.proxy.apps) as OldApp[]).map((old: OldApp): ProxyApp => {
        const { connection, provider, variant, ...app } = old;
        const id = app.id === "claude" || app.id === "codex" ? `${app.id}-${variant ?? "app"}` : app.id;
        return { ...app, id, route: routeOf(old), models: { ...noClientModels, ...app.models } };
      })),
    },
    caffeinate: {
      mode: !mode || mode === "command" ? defaults.caffeinate.mode : mode,
      flags: { ...defaults.caffeinate.flags, ...flags },
      seconds: seconds ?? defaults.caffeinate.seconds,
      pid: pid ?? null,
    },
  };
}

/** The built-in tools first, in their order, then the tools of the user's own, as `arrange_built_ins` keeps them. */
function arrangeClients(apps: ProxyApp[]): ProxyApp[] {
  const own = builtInClients.map(({ id, name, icon }) => {
    const saved = apps.find(app => app.id === id);
    return saved ? { ...saved, name, icon } : { ...defaults.proxy.apps.find(app => app.id === id)! };
  });
  return [...own, ...apps.filter(app => !builtInClient(app.id))];
}

export function savePreviewPreferences(preferences: Preferences): void {
  localStorage.setItem(previewKey, JSON.stringify(preferences));
}

/** A preview keeps a saved setting in local storage. Caffeinate and the lid choice have their own calls. */
export function savePreview(change: (current: Preferences) => Preferences): void {
  savePreviewPreferences(change(loadPreviewPreferences()));
}

export async function getViewer(): Promise<Viewer> {
  const { language, theme } = loadPreviewPreferences();
  return { language, theme };
}

export async function getPreferences(): Promise<Preferences> {
  // A preview shows What’s new with `?whatsnew`.
  return { ...loadPreviewPreferences(), seenVersion: previewQuery.has("whatsnew") ? null : previewVersion };
}

export async function saveLanguage(language: Preferences["language"]): Promise<void> {
  savePreview(current => ({ ...current, language }));
}

export async function saveTheme(theme: Theme): Promise<void> {
  savePreview(current => ({ ...current, theme }));
}

export async function saveQuickStart(tool: ToolId, include: boolean): Promise<void> {
  if (tool === "meetings") previewGate("setQuickStart", { tool, include });
  savePreview(current => ({ ...current, quickStart: { ...current.quickStart, [tool]: include } }));
}

export async function saveStartToolsOnLaunch(enabled: boolean): Promise<void> {
  previewGate("setStartToolsOnLaunch", { enabled });
  savePreview(current => ({ ...current, startToolsOnLaunch: enabled }));
}

export async function saveHideWhileSharing(enabled: boolean): Promise<void> {
  savePreview(current => ({ ...current, hideWhileSharing: enabled }));
}

export async function saveSharingException(what: "launcher" | "boards", enabled: boolean): Promise<void> {
  savePreview(current => ({ ...current, [`${what}WhileSharing`]: enabled }));
}

export async function saveNotifications(settings: NotificationSettings): Promise<void> {
  savePreview(current => ({ ...current, notifications: { ...settings } }));
}

export async function saveSeenVersion(version: string | null): Promise<void> {
  savePreview(current => ({ ...current, seenVersion: version }));
}

export async function saveUpdateChannel(channel: UpdateChannel): Promise<void> {
  savePreview(current => ({ ...current, updateChannel: channel }));
}

export async function saveAutoUpdate(enabled: boolean): Promise<void> {
  savePreview(current => ({ ...current, autoUpdate: enabled }));
}

export async function saveMirrorAutoClose(mode: MirrorAutoClose): Promise<void> {
  savePreview(current => ({ ...current, mirrorAutoClose: mode }));
}

export async function saveShortcut(field: "launcherShortcut" | "whiteboardShortcut", shortcut: LauncherShortcut): Promise<LauncherShortcut> {
  const normalized = { ...shortcut, key: shortcut.key.trim().toLowerCase() };
  savePreview(current => {
    const other = field === "launcherShortcut" ? current.whiteboardShortcut : current.launcherShortcut;
    if (normalized.enabled && shortcutsMatch(normalized, other)) throw new Error("shortcutInUse");
    return { ...current, [field]: normalized };
  });
  return normalized;
}

export function shortcutsMatch(a: LauncherShortcut, b: LauncherShortcut): boolean {
  return b.enabled && !!a.key && a.key === b.key && a.ctrl === b.ctrl && a.alt === b.alt && a.cmd === b.cmd && a.shift === b.shift;
}
