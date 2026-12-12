/** The shapes of what a recording and the vault send to the live views, shared by the bridge and Meetings. Types only. */

/**
 * The layers of a line of the transcript: `partial` is what the model reads while the phrase is still being said
 * (provisional, in memory only), `final` is the phrase as it was written down, and `formatted` is the same phrase after the
 * engine put punctuation and capitals on it (a mask over the final text).
 */
export type Layer = "partial" | "final" | "formatted";

/**
 * A line of the transcript, as `meetings::vault::Segment` sends it: always the real text, which the sources of the summary
 * cite. A new event with the same id replaces it (a speaker that changed). The formatted text of a line comes apart, as
 * `{id, text}` (`FormattedLine`). `slot` and `layer` are set by `LiveModel` for the views, never by the app.
 */
export type LiveSegment = { id: number; startMs: number; endMs: number; speaker: string | null; text: string; slot?: number; layer?: Layer };
/** The text of a line after the formatting: a mask over the real text of the line with the same id. */
export type FormattedLine = { id: number; text: string };
/** One thing the summary says, with the ids of the lines it comes from. */
export type LiveItem = { text: string; owner: string | null; due: string | null; sources: number[]; unsourced: boolean };
export type LiveSummary = {
  live: boolean;
  title: string | null;
  decisions: LiveItem[];
  tasks: LiveItem[];
  questions: LiveItem[];
  keyPoints: LiveItem[];
  droppedSources: number;
  updatedAt: number;
};
/** A name that the meeting window showed for a voice, and how often: the question that the person answers. */
export type LiveProposal = { name: string; votes: number; of: number; program: string };
/** The names of the voices of a meeting, the voices that took their name from an earlier meeting, and the open proposals. */
export type LiveVoices = {
  names: Record<string, string>;
  known: string[];
  proposals: Record<string, LiveProposal>;
  /** Each voice merged into another points to the confirmed speaker that owns its lines. */
  merged: Record<string, string>;
};
/** A picture of a shared screen: when it was shown, in milliseconds on the meeting clock. The view loads it by its id. */
export type LivePicture = { id: number; atMs: number; mime: string; width: number; height: number };
export type MeetingSource = { key: string; name: string; browser: boolean; shares: boolean };
export type MeetingLoss = { startMs: number; endMs: number; reason: "capture" | "queue" | "model" | "storage" | "interrupted" };
export type LiveRecording = {
  microphoneOnly?: boolean;
  partial?: boolean;
  /** True until a failed engine is available again. A past loss remains partial. */
  transcriptionInterrupted?: boolean;
  firstLossMs?: number | null;
  /** Only the browser sample supplies this. The native app delivers the corresponding events. */
  sample?: { screens: boolean; names: boolean; resumeMs: number; voices: LiveVoices };
  id: string; seconds: number; paused: boolean; warning: string | null; app?: string | null; browser?: boolean; input?: string | null;
  /** A title that the summary proposed. It waits for the person's yes while the title is the automatic one. */
  suggestedTitle?: string | null;
  /** The title the person accepted or typed, read from the vault: it survives a reload of the view. `null` while the title is the recorder's own. */
  title?: string | null;
};
/** What the watcher of the meeting window does (`meetings::screens::Status`): names of programs only, never content. */
export type LiveScreen =
  | { state: "idle" | "off" | "paused" | "unwatched" | "searching" | "denied" | "failed" }
  | { state: "following"; app: "zoom" | "meet" | "teams" | null };
export type FloatingMode = "text" | "summary" | "both";
export type FloatingSize = "expanded" | "compact" | "minimal";
/** What the page knows about its own window: the material that the system gave it, the size, and the mode. */
export type WindowState = { look: "glass" | "blur" | "plain" | null; size: FloatingSize; mode: FloatingMode };
/** What a live view opens with (`meetings::floating::live`). */
export type LiveState = {
  recording: LiveRecording | null;
  window: WindowState;
  segments: LiveSegment[];
  /** The formatted text of lines, when the app has some (`meetings::summary::Event::Formatted` says the rest as it comes). */
  formatted?: FormattedLine[];
  summary: LiveSummary | null;
  /** The moments that the old "Marcar" button kept (ms of the meeting). */
  marks: number[];
  /** The lines that the person marked, by segment id. */
  marked: number[];
  notes: string;
  voices: LiveVoices;
  pictures: LivePicture[];
  screen?: LiveScreen;
};
export type TranscriptState = "loading" | "ready" | "behind" | "unavailable" | "incomplete" | "done";
export type TranscriptEvent =
  | { kind: "segments"; meeting: string; segments: LiveSegment[] }
  /** Lines that the formatting wrote: a view shows each one in place of the line with the same id. */
  | { kind: "formatted"; meeting: string; lines: FormattedLine[] }
  /** The words of the phrase that a channel is saying now (provisional): each one replaces the last, and an empty `text` clears it. */
  | { kind: "partial"; meeting: string; channel: "you" | "others"; speaker: string | null; text: string; sinceMs: number }
  | { kind: "state"; meeting: string; state: TranscriptState };
export type VoicesEvent = { kind: "voices"; meeting: string; voices: LiveVoices };
export type PictureEvent = { kind: "picture"; meeting: string; picture: LivePicture } | { kind: "screen"; meeting: string; status: LiveScreen };
/** Where a pass of the summary is now (`meetings::summary::Event::Stage`): said when the work reaches it, never on a timer. */
export type SummaryStage = { stage: "sending" | "waiting" | "checking" | "part" | "merging"; part: number | null; of: number | null };
export type SummaryEvent =
  | { kind: "state"; meeting: string; pass: "format" | "running" | "final"; state: "working" | "done" | "failed"; code: string | null }
  | { kind: "stage"; meeting: string; pass: "format" | "running" | "final"; stage: SummaryStage["stage"]; part: number | null; of: number | null }
  | { kind: "summary"; meeting: string; summary: LiveSummary };
