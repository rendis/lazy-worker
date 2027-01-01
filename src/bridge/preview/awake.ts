// The sample sessions of the tools, and the sample status of Keep awake and Appear active.
import {
  type ActivityAwake, type CaffeinateFlag, type CaffeinateSettings, type LidStatus, type MeetingsState, type Preferences, type RunFor,
  type Status, type Statuses, offStatus,
} from "../desktop-types";
import { type ToolId } from "../tools";
import { previewQuery, previewSessionOffset } from "./base";
import { previewedSystem, previewGate } from "./gate";
import { loadPreviewPreferences, savePreview, savePreviewPreferences } from "./preferences";

type PreviewSession = {
  started: number;
  duration: number | null;
  caffeinate?: CaffeinateSettings;
};
export const previewSessions = new Map<ToolId, PreviewSession>();
const previewErrors = new Map<ToolId, string>();

export function previewStatus(id: ToolId): Status {
  const session = previewSessions.get(id);
  const error = previewErrors.get(id) ?? null;
  if (session) {
    const elapsed = (performance.now() - session.started) / 1000;
    if (session.duration === null || elapsed < session.duration) {
      return {
        mode: "manual",
        supported: previewSupports(id),
        elapsedSeconds: Math.floor(elapsed) + previewSessionOffset,
        secondsLeft: session.duration === null ? null : Math.ceil(session.duration - elapsed),
        error,
      };
    }
    previewSessions.delete(id);
  }
  return { ...offStatus, supported: previewSupports(id), error };
}

/** `?meetings=processor` or `?meetings=system-version` shows a device that cannot follow meetings. */
export function previewMeetingReason(): MeetingsState["reason"] {
  if (!previewedSystem().can.meetings) return "system";
  const asked = previewQuery.get("meetings");
  return asked === "processor" ? "processor" : asked === "system-version" ? "systemVersion" : null;
}
function previewSupports(id: ToolId): boolean {
  return id !== "meetings" || previewMeetingReason() === null;
}

function previewStatuses(): Statuses {
  return {
    activity: previewStatus("activity"), caffeinate: previewStatus("caffeinate"), proxy: previewStatus("proxy"),
    meetings: previewStatus("meetings"),
  };
}

/** The check of `RunFor::validate`. */
function previewRunError({ mode, seconds, pid }: RunFor): string | null {
  if (mode === "timer" && (!Number.isInteger(seconds) || seconds < 1 || seconds > 4_294_967_295)) {
    return "runForInvalidDuration";
  }
  if (mode === "process" && (pid === null || !Number.isInteger(pid) || pid < 1 || pid > 2_147_483_647)) {
    return "runForInvalidPid";
  }
  return null;
}

function previewCaffeinateError(settings: CaffeinateSettings): string | null {
  if (!Object.values(settings.flags).some(Boolean)) return "caffeinateNoFlags";
  return previewRunError(settings);
}

/** The seconds a session of `run` lasts in a preview. A process runs until stopped there, and a schedule until its next end. */
function previewRunSeconds(run: RunFor, schedule: Preferences["schedule"]): number | null {
  if (run.mode === "timer") return run.seconds;
  if (run.mode !== "schedule") return null;
  const now = new Date();
  return Math.min(...[schedule, ...(schedule.more ?? [])].map(range => {
    const [hours, minutes] = range.end.split(":").map(Number);
    const end = new Date(now);
    end.setHours(hours, minutes, 0, 0);
    if (end <= now) end.setDate(end.getDate() + 1);
    return Math.round((end.getTime() - now.getTime()) / 1000);
  }));
}

function setPreviewActive(id: ToolId, active: boolean, preferences: Preferences): void {
  previewErrors.delete(id);
  if (!active) {
    previewSessions.delete(id);
    return;
  }
  if (previewStatus(id).mode !== "off" || !previewSupports(id)) return;

  const settings = id === "caffeinate" ? preferences.caffeinate : undefined;
  const error = settings ? previewCaffeinateError(settings) : id === "activity" ? previewRunError(preferences.activityRun) : null;
  if (error) {
    previewErrors.set(id, error);
    return;
  }
  const duration = settings
    ? previewRunSeconds(settings, preferences.schedule)
    : id === "activity" ? previewRunSeconds(preferences.activityRun, preferences.schedule) : null;
  previewSessions.set(id, { started: performance.now(), duration, caffeinate: settings });
  // The app records when a tool starts, as the native side does.
  savePreview(current => ({ ...current, lastUsed: { ...current.lastUsed, [id]: Date.now() } }));
}

function updatePreviewCaffeinateSession(settings: CaffeinateSettings): void {
  if (previewStatus("caffeinate").mode === "off") return;
  const session = previewSessions.get("caffeinate");
  if (!session?.caffeinate) return;

  const current = session.caffeinate;
  const flagsChanged = (Object.keys(settings.flags) as CaffeinateFlag[])
    .some(flag => current.flags[flag] !== settings.flags[flag]);
  const restart = current.mode !== settings.mode
    || (settings.mode === "process" && current.pid !== settings.pid)
    || (settings.mode === "timer" && (current.seconds !== settings.seconds || flagsChanged));
  previewSessions.set("caffeinate", {
    started: restart ? performance.now() : session.started,
    duration: settings.mode === "timer" ? settings.seconds : null,
    caffeinate: settings,
  });
}

export async function saveActivityRun(run: RunFor): Promise<void> {
  const error = previewRunError(run);
  if (error) throw error;
  savePreview(current => ({ ...current, activityRun: run, schedule: { ...current.schedule, enabled: run.mode === "schedule" } }));
  const session = previewSessions.get("activity");
  if (session) previewSessions.set("activity", { started: performance.now(), duration: previewRunSeconds(run, loadPreviewPreferences().schedule) });
}

export async function saveActivityAwake(awake: ActivityAwake): Promise<void> {
  savePreview(current => ({ ...current, activityAwake: awake }));
}

export async function saveSchedule(schedule: Preferences["schedule"]): Promise<void> {
  savePreview(current => ({ ...current, schedule: { ...schedule, enabled: current.activityRun.mode === "schedule" } }));
}

export function startPreviewTools(preferences: Preferences): void {
  if (!preferences.startToolsOnLaunch) return;
  for (const id of ["activity", "caffeinate", "proxy", "meetings"] as const) {
    if (preferences.quickStart[id]) setPreviewActive(id, true, preferences);
  }
}

export async function saveCaffeinateSettings(settings: CaffeinateSettings): Promise<Statuses> {
  const error = previewCaffeinateError(settings);
  if (error) throw error;
  savePreviewPreferences({ ...loadPreviewPreferences(), caffeinate: settings });
  updatePreviewCaffeinateSession(settings);
  return previewStatuses();
}

export async function getStatuses(): Promise<Statuses> {
  previewGate("getStatuses");
  return previewStatuses();
}

export async function setLidMode(): Promise<LidStatus> {
  await new Promise(resolve => setTimeout(resolve, 500));
  return { supported: true, external: false, authorized: true };
}

export async function setToolActive(tool: ToolId, active: boolean): Promise<Statuses> {
  previewGate("setToolActive", { tool, active });
  setPreviewActive(tool, active, loadPreviewPreferences());
  return previewStatuses();
}

/** Keep awake for this long, as the native side does: the saved settings are not changed. */
export async function startCaffeinateFor(seconds: number): Promise<Statuses> {
  previewGate("startCaffeinateFor");
  const saved = loadPreviewPreferences().caffeinate;
  const settings: CaffeinateSettings = { ...saved, mode: "timer", seconds, pid: null };
  previewSessions.set("caffeinate", { started: performance.now(), duration: seconds, caffeinate: settings });
  previewErrors.delete("caffeinate");
  savePreview(current => ({ ...current, lastUsed: { ...current.lastUsed, caffeinate: Date.now() } }));
  return previewStatuses();
}
