/**
 * What the document says about the audio or text that is missing. Pure, so `npm run test:web` runs it. A span of zero
 * length marks nothing: only a model or storage failure leaves such a mark, and its extent is unknown.
 */
import type { MeetingLoss } from "../bridge/meeting-types";

/** The note shows only for a loss the person would notice: more than this much, or more than this share of the meeting. */
export const NOTE_MS = 30_000;
export const NOTE_SHARE = 0.05;

/** The spans that are a gap of the meeting, in order: they have a length. */
export const gapsOf = (losses: readonly MeetingLoss[]): MeetingLoss[] =>
  losses.filter(loss => loss.endMs > loss.startMs).sort((a, b) => a.startMs - b.startMs);

/** The time that the spans cover, each moment once. */
export function lostMs(losses: readonly MeetingLoss[]): number {
  let total = 0;
  let end = 0;
  for (const loss of gapsOf(losses)) {
    total += Math.max(0, loss.endMs - Math.max(loss.startMs, end));
    end = Math.max(end, loss.endMs);
  }
  return total;
}

/** Whether the note about missing audio or text shows: enough is lost, or something failed whose extent is unknown. */
export function worthNote(losses: readonly MeetingLoss[], seconds: number): boolean {
  const lost = lostMs(losses);
  const unknown = losses.some(loss => loss.endMs <= loss.startMs && (loss.reason as string) !== "capture");
  return unknown || lost > NOTE_MS || lost > NOTE_SHARE * seconds * 1000;
}
