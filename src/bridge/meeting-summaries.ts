import type { MeetingsSettings } from "./desktop";

/** Whether the person chose who writes the summaries. Until then meetings are recorded and transcribed, and summaries wait. */
export function summariesChosen(settings: MeetingsSettings): boolean {
  return settings.summary.engine.kind !== "unset";
}
