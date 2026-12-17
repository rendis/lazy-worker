/**
 * Where the audio or text of a meeting is missing. Pure, so `npm run test:web` runs it. A span of zero length marks
 * nothing: only a model or storage failure leaves such a mark, and its extent is unknown. Whether the note shows is the
 * app's rule (`capture::losses::worth_note`), read as `MeetingDocument.lossNote`, so the document and the export agree.
 */
import type { MeetingLoss } from "../bridge/meeting-types";

/** The spans that are a gap of the meeting, in order: they have a length. */
export const gapsOf = (losses: readonly MeetingLoss[]): MeetingLoss[] =>
  losses.filter(loss => loss.endMs > loss.startMs).sort((a, b) => a.startMs - b.startMs);
