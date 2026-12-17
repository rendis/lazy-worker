import type { FilesUntil } from "../bridge/files";
import { isToday } from "../ui/time";

// How long a sensitive permission (Files, Terminal) lasts. Plain dates only, so the tests run without a page.

/** How long a sensitive permission lasts when it is turned on: an hour, until the end of today, until a full hour today, or no limit. */
export type DurationKind = "hour" | "today" | "at" | "off";

/** The full hour a grant may last until today, at least 90 minutes away: 18:00 in the day, else two hours on, never past 22:00. */
export function sensibleHour(now: Date): Date | undefined {
  const evening = new Date(now);
  evening.setHours(18, 0, 0, 0);
  if (evening.getTime() - now.getTime() >= 90 * 60 * 1000) return evening;
  const later = new Date(now);
  later.setHours(now.getHours() + 2, 0, 0, 0);
  return later.getDate() === now.getDate() && later.getHours() <= 22 ? later : undefined;
}

/** The minutes a duration grants from `now`, `null` for no limit, or `undefined` when it cannot be granted now. */
export function minutesFor(kind: DurationKind, now = new Date()): number | null | undefined {
  if (kind === "off") return null;
  if (kind === "hour") return 60;
  const end = kind === "today" ? new Date(now) : sensibleHour(now);
  if (!end) return undefined;
  if (kind === "today") end.setHours(23, 59, 0, 0);
  return Math.min(24 * 60, Math.max(1, Math.ceil((end.getTime() - now.getTime()) / 60000)));
}

/** The durations offered now, in order. A full hour that has passed for today is left out. */
export function durationKinds(now = new Date()): DurationKind[] {
  return (["hour", "today", "at", "off"] as const).filter(kind => minutesFor(kind, now) !== undefined);
}

/** True for an end that the choice "today" gave: 23:59 of today. */
export function endsToday(until: number, now = new Date()): boolean {
  const end = new Date(until * 1000);
  return isToday(until, now) && end.getHours() === 23 && end.getMinutes() === 59;
}

/** The duration that an end of the app reads as, for the check mark of the menu. */
export function kindOf(until: FilesUntil): DurationKind {
  return until === "untilOff" ? "off" : endsToday(until) ? "today" : "at";
}
