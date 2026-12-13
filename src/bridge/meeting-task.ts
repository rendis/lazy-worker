import { desktop, type MeetingTask } from "./desktop";

/** A meeting saves its tasks together. Refresh first so a checkbox cannot undo edits to another row. */
export async function saveMeetingTask(
  id: string, index: number, original: MeetingTask, patch: Partial<MeetingTask>, current: () => boolean,
): Promise<"saved" | "stale" | "conflict"> {
  const { tasks } = await desktop.getMeeting(id);
  if (!current()) return "stale";
  const latest = tasks[index];
  if (!latest || latest.text !== original.text || latest.owner !== original.owner || latest.due !== original.due) return "conflict";
  tasks[index] = { ...latest, ...patch };
  await desktop.updateMeeting(id, { tasks });
  return "saved";
}
