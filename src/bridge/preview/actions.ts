// The sample actions of a device and their runs.
import { type ActionDraft, type ActionRun, type ActionSchedule, type SavedAction } from "../desktop-types";
import { refusal } from "../remote";
import { previewQuery } from "./base";
import { previewDevices } from "./devices";
import { previewGate, previewPermissions } from "./gate";
import { copyText } from "./system";

/** The next time of a schedule on the clock of this browser, in seconds, as the device would say it. */
function previewNextRun(schedule: ActionSchedule | null): number | null {
  if (!schedule) return null;
  if (schedule.kind === "once") return schedule.at;
  const [hours, minutes] = schedule.time.split(":").map(Number);
  const next = new Date();
  next.setHours(hours, minutes, 0, 0);
  for (let guard = 0; guard < 9; guard++) {
    if (next.getTime() > Date.now() && (schedule.kind === "daily" || next.getDay() === schedule.day)) break;
    next.setDate(next.getDate() + 1);
  }
  return Math.floor(next.getTime() / 1000);
}

/** The actions of the sample devices. A change lasts until the page reloads. `this` is the device of the panel. */
const previewActionLists = new Map<string, SavedAction[]>();
function previewActions(id: string): SavedAction[] {
  let list = previewActionLists.get(id);
  if (!list) {
    const now = Math.floor(Date.now() / 1000);
    const action = (fields: Partial<SavedAction> & Pick<SavedAction, "id" | "name">): SavedAction => ({
      timeoutSeconds: 300, schedule: null, notifyOnFailure: false, scheduledBy: null, scheduledByName: null,
      lastRun: null, nextRun: null, busy: false, ...fields,
    });
    const daily: ActionSchedule = { kind: "daily", time: "02:00" };
    if (id === "this") {
      list = [
        action({
          id: "xcode", name: "Clear the Xcode cache", description: "Frees disk space before a big build", command: "rm -rf ~/Library/Developer/Xcode/DerivedData/*",
          schedule: { kind: "weekly", day: 1, time: "09:00" }, scheduledBy: "studio", scheduledByName: "iMac del estudio",
          notifyOnFailure: true, nextRun: previewNextRun({ kind: "weekly", day: 1, time: "09:00" }),
          lastRun: { start: now - 2 * 86400 - 3, end: now - 2 * 86400, exitCode: 1, timedOut: false, ok: false },
        }),
        action({ id: "downloads", name: "Clean downloads", description: "Deletes files older than 30 days from Downloads", command: "find ~/Downloads -mtime +30 -delete" }),
      ];
    } else {
      list = [
        action({
          id: "backup", name: "Backup", description: "Copies the work folder to the backup disk", schedule: daily, scheduledBy: "you", nextRun: previewNextRun(daily),
          lastRun: { start: now - 8 * 3600 - 12, end: now - 8 * 3600, exitCode: 0, timedOut: false, ok: true },
        }),
        action({ id: "docker", name: "Restart Docker" }),
        action({ id: "fails", name: "Check the disk" }),
      ];
    }
    previewActionLists.set(id, list);
  }
  return list;
}

/** A sample run. `backup` prints for about three seconds, `fails` ends with an error, and any other one is quick. */
type PreviewRun = { device: string; action: SavedAction; started: number; stopped: number | null };
const previewRuns = new Map<string, PreviewRun>();
const previewLines: Record<string, string[]> = {
  backup: ["sending incremental file list", "Documentos/plan.pdf", "Documentos/fotos/", "Documentos/fotos/ana.jpg", "sent 48.2M bytes  received 1.1K bytes", "total size is 3.4G"],
  fails: ["Checking the disk…", "error: the disk is not ready (code 2)"],
};
function previewRunView(run: PreviewRun): ActionRun {
  const duration = run.action.id === "backup" ? 3000 : run.action.id === "fails" ? 1500 : 600;
  const end = run.stopped ?? run.started + duration;
  const elapsed = Math.min(Date.now(), end) - run.started;
  const lines = previewLines[run.action.id] ?? ["Done."];
  const shown = run.stopped === null && Date.now() >= end ? lines.length : Math.min(lines.length, Math.ceil(lines.length * elapsed / duration));
  const running = run.stopped === null && Date.now() < end;
  return {
    state: running ? "running" : run.stopped !== null ? "stopped" : "finished",
    exitCode: running || run.stopped !== null ? null : run.action.id === "fails" ? 2 : 0,
    seconds: Math.floor(elapsed / 1000), output: lines.slice(0, shown).map(line => `${line}\n`).join(""), truncated: false,
  };
}
/** Settles the sample runs that ended, so the action shows its last run. */
function settlePreviewRuns(): void {
  for (const run of previewRuns.values()) {
    const view = previewRunView(run);
    run.action.busy = view.state === "running";
    if (view.state === "running" || run.action.lastRun?.start === Math.floor(run.started / 1000)) continue;
    const start = Math.floor(run.started / 1000);
    run.action.lastRun = {
      start, end: start + view.seconds, exitCode: view.exitCode, timedOut: false, ok: view.state === "finished" && view.exitCode === 0,
    };
  }
}
function previewTarget(target: string | null): string {
  if (target !== null && !previewDevices().devices.some(device => device.id === target)) throw "notPaired";
  return target ?? "this";
}
/** What a device says to a request of the Actions family, with the checks that the device would make. */
function previewActionCall(target: string | null, command: string): SavedAction[] {
  const device = previewTarget(target);
  if (target !== null && refusal(command, undefined, previewPermissions())) throw "notPermitted";
  settlePreviewRuns();
  return previewActions(device);
}
function previewAction(target: string | null, command: string, id: string): SavedAction {
  const found = previewActionCall(target, command).find(action => action.id === id);
  if (!found) throw "actionNotFound";
  return found;
}
function previewActionView(action: SavedAction, remote: boolean): SavedAction {
  const copy: SavedAction = { ...action, nextRun: previewNextRun(action.schedule) };
  if (remote) {
    delete copy.command;
    copy.scheduledByName = null;
    if (copy.scheduledBy && copy.scheduledBy !== "local") copy.scheduledBy = copy.scheduledBy === "you" ? "you" : "other";
  }
  return copy;
}

export async function listActions(): Promise<SavedAction[]> {
  return previewActionCall(null, "listActions").map(action => previewActionView(action, false));
}

export async function remoteListActions(id: string): Promise<SavedAction[]> {
  return previewActionCall(id, "listActions").map(action => previewActionView(action, true));
}

export async function createAction(draft: ActionDraft): Promise<void> {
  previewGate("createAction");
  if (previewActions("this").length >= 64) throw "tooManyActions";
  previewActions("this").push({
    id: Math.random().toString(16).slice(2, 10), name: draft.name, description: draft.description.trim() || null, command: draft.command, timeoutSeconds: draft.timeoutSeconds,
    schedule: null, notifyOnFailure: false, scheduledBy: null, scheduledByName: null, lastRun: null, nextRun: null, busy: false,
  });
}

export async function updateAction(id: string, draft: ActionDraft): Promise<void> {
  previewGate("updateAction");
  Object.assign(previewAction(null, "updateAction", id), { ...draft, description: draft.description.trim() || null });
}

export async function deleteAction(id: string): Promise<void> {
  previewGate("deleteAction");
  const list = previewActions("this");
  const index = list.findIndex(action => action.id === id);
  if (index < 0) throw "actionNotFound";
  list.splice(index, 1);
}

export async function runAction(target: string | null, id: string): Promise<{ runId: string }> {
  const action = previewAction(target, "runAction", id);
  if (action.busy) throw "actionBusy";
  const runId = Math.random().toString(16).slice(2, 12);
  previewRuns.set(runId, { device: previewTarget(target), action, started: Date.now(), stopped: null });
  action.busy = true;
  return { runId };
}

export async function getActionRun(target: string | null, runId: string): Promise<ActionRun> {
  previewActionCall(target, "getActionRun");
  const run = previewRuns.get(runId);
  if (!run || run.device !== previewTarget(target)) throw "actionRunNotFound";
  return previewRunView(run);
}

export async function stopActionRun(target: string | null, runId: string): Promise<void> {
  previewActionCall(target, "stopActionRun");
  const run = previewRuns.get(runId);
  if (!run || run.device !== previewTarget(target)) throw "actionRunNotFound";
  if (previewRunView(run).state === "running") run.stopped = Date.now();
}

export async function scheduleAction(target: string | null, id: string, schedule: ActionSchedule, notifyOnFailure: boolean): Promise<void> {
  const action = previewAction(target, "scheduleAction", id);
  if (schedule.kind === "once" && (schedule.at <= Date.now() / 1000 || schedule.at > Date.now() / 1000 + 366 * 86400)) {
    throw "scheduleInvalid";
  }
  Object.assign(action, { schedule, notifyOnFailure, scheduledBy: target === null ? "local" : "you", scheduledByName: null });
}

export async function clearSchedule(target: string | null, id: string): Promise<void> {
  Object.assign(previewAction(target, "clearSchedule", id), { schedule: null, scheduledBy: null, scheduledByName: null, nextRun: null });
}

export async function testActionCommand(command: string): Promise<void> {
  if (previewQuery.has("terminal-fails")) throw "terminalFailed";
  if (command.trim() === "") throw "actionInvalid";
}

export async function copyActionCommandLine(command: string): Promise<void> {
  if (command.trim() === "") throw "actionInvalid";
  await copyText(`'/bin/zsh' -l -c '${command.replace(/'/g, "'\\''")}'`);
}
