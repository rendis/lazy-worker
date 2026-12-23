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
export type LiveSegment = { id: number; startMs: number; endMs: number; speaker: string | null; text: string; slot?: number; layer?: Layer; /** A final line of a chunk whose provisional text another line took over: it fades in instead of writing itself in, as its words were on screen already. */ fade?: boolean; /** The speaker is a first guess that the next diarization may change. Absent when false. */ tentative?: boolean; /** The speech model that wrote the line (`speech-model.ts`). Absent for a meeting from an earlier release. */ model?: string };
/** The text of a line after the formatting: a mask over the real text of the line with the same id. */
export type FormattedLine = { id: number; text: string };
/**
 * One thing the summary says, with the ids of the lines it comes from. The text of a point holds person tokens (`@{v3}` for a
 * voice of the meeting, `@{you}` for the person at the device; see `PersonToken`). A task holds names, never tokens, because
 * the last stable release shows its text as it is: its owner is a voice in `ownerVoice`.
 */
export type LiveItem = {
  text: string; owner: string | null;
  /** The voice of the owner (`v3`, `you`) when the owner is a person of the meeting: the view shows a chip with its live name. `owner` is the name at the time. */
  ownerVoice?: string | null;
  due: string | null; sources: number[]; unsourced: boolean;
};
/** What a point of a topic is (`meetings::summary::prompt::Kind`). */
export type PointKind = "point" | "decision" | "question" | "blocker";
/** One or two sentences of a topic. `text` may hold person tokens. `sources` were checked to be lines of the meeting. */
export type LivePoint = {
  text: string; kind: PointKind; sources: number[]; unsourced: boolean;
  /** Who speaks the lines it cites, as tokens (`@{v3}`) or, once the meeting kept only its summary, names; most lines first. Two or more: a point people share. */
  people?: string[];
  /** Who raised it (a token), when a person did; none on a point of the team. */
  author?: string | null;
  /** The replies of the others to it, each grounded in lines its person speaks. */
  contributions?: LiveContribution[];
  /** What came of it: agreed (an agreement of the meeting) or still open. */
  outcome?: LiveOutcome | null;
};
/** How a person answered a point someone else raised (`meetings::summary::prompt::Contributes`). */
export type ContributionKind = "recommends" | "helps" | "proposes" | "objects" | "informs";
export type LiveContribution = { speaker: string; kind: ContributionKind; text: string; sources: number[] };
/** What came of a point. `owner` is who does it, only when a cited line says so (a token, or a name). */
export type LiveOutcome = { kind: "agreed" | "open"; text: string; owner?: string | null; sources: number[] };
/** A subject of the meeting, in the order of the meeting. The program computes `startMs` / `endMs` and `people` from the lines the points cite. */
export type LiveTopic = { title: string; startMs: number | null; endMs: number | null; points: LivePoint[]; people?: string[] };
/** What a person said of their own work in a daily (`meetings::summary::prompt::Report`). */
export type ReportKind = "done" | "next" | "blocker" | "waiting" | "asks";
export type LiveReport = {
  kind: ReportKind; text: string; sources: number[]; unsourced: boolean; people?: string[];
  /** A blocker that the box of the daily already shows: the section of the person leaves its text out. */
  boxed?: true;
  contributions?: LiveContribution[]; outcome?: LiveOutcome | null;
};
/** The updates of one person: `person` is a token while the meeting keeps its voices, else the name. */
export type LivePerson = { person: string; items: LiveReport[] };
/** Someone the lines say is missing, as they name them, and why when they say it. */
export type LiveAbsent = { name: string; reason: string | null; sources: number[] };
/**
 * A person inside the text of a summary: `@{v3}` is voice 3 of this meeting (a merged voice is resolved to its owner), and
 * `@{you}` is the person at the device. The summary never stores a name: the view shows the live name of the voice (confirmed,
 * proposed, or "Persona n"). Text written before version 2 may still hold "Person n" / "Persona n"; show it as the same chip.
 * `meetings::summary::people::Roster` is the Rust twin of this contract (labels to tokens, tokens to names).
 */
export type PersonToken = `@{${string}}`;
export type LiveSummary = {
  live: boolean;
  /** 2 when `overview` / `topics` are the summary (also true when `topics` is not empty or `overview` is set). Absent or less: a summary from before the redesign, in the four sections only. */
  version?: number;
  title: string | null;
  /** Two or three sentences with what matters most. `null` when the meeting is too small for one. */
  overview?: string | null;
  topics?: LiveTopic[];
  tasks: LiveItem[];
  /**
   * The four sections of version 1. A summary of version 2 fills decisions, questions and keyPoints from its own text (names in
   * place of tokens) only for the last stable release; views of version 2 read `overview` and `topics` and ignore them.
   */
  decisions: LiveItem[];
  questions: LiveItem[];
  keyPoints: LiveItem[];
  /** The people the lines say are missing (added after version 2: older summaries have none). */
  absent?: LiveAbsent[];
  /** What each person said of their own work, when the meeting is a round of updates. A daily with these reads by person. */
  byPerson?: LivePerson[];
  /** In a daily, the problems of the work that nobody raised as their own (points with no author). */
  team?: LivePoint[];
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
/** A time when the recording waited, on the meeting clock. */
export type Pause = { startMs: number; endMs: number };
export type LiveRecording = {
  microphoneOnly?: boolean;
  partial?: boolean;
  /** True until a failed engine is available again. A past loss remains partial. */
  transcriptionInterrupted?: boolean;
  /** The speech model that writes the lines now, or the one it is changing to (`speech-model.ts`). */
  speechModel?: string | null;
  firstLossMs?: number | null;
  /** Only the browser sample supplies this. The native app delivers the corresponding events. */
  sample?: { screens: boolean; names: boolean; resumeMs: number; voices: LiveVoices };
  id: string; seconds: number; paused: boolean; warning: string | null; app?: string | null; browser?: boolean; input?: string | null;
  /** A title that the summary proposed. It waits for the person's yes while the title is the automatic one. */
  suggestedTitle?: string | null;
  /** The title the person accepted or typed, read from the vault: it survives a reload of the view. `null` while the title is the recorder's own. */
  title?: string | null;
  /** Another call paused it: it goes on by itself when its own call does. */
  held?: boolean;
  /** The times when it waited so far. */
  pauses?: Pause[];
};
/** Why a meeting has no pictures of shared screens (`screens::Trace::why`). */
export type NoPictures = "noEngine" | "denied" | "failed" | "noWindow" | "noModels" | "people" | "unclear" | "engine" | "nobody" | "noFrames";
/** What the watcher of the meeting window does (`meetings::screens::Status`): names of programs only, never content. */
export type LiveScreen =
  | { state: "idle" | "off" | "paused" | "unwatched" | "searching" | "denied" | "failed" }
  | { state: "following"; app: "zoom" | "meet" | "teams" | null; /** Why no picture is kept so far. */ why?: NoPictures | null };
export type FloatingSize = "expanded" | "compact" | "minimal";
/** What the page knows about its own window: the material that the system gave it, the size, and the mode. */
export type WindowState = { look: "glass" | "blur" | "plain" | null; size: FloatingSize; /** How much glass the panel shows, in percent (its own slider). */ opacity: number };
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
  /** The summary passes that work now, so a view that opens late shows them right (`meetings::summary::Status`). */
  summaryStatus?: SummaryStatus;
  /** The text is corrected while the meeting runs (the switch of the floating menu). */
  liveFormat?: boolean;
};
/** `failed` is why the last summary failed; `formatFailed` why the live text correction does not work (`meetingsEngineUnset`: no engine chosen yet). */
export type SummaryStatus = { format: boolean; running: boolean; final: boolean; queued: boolean; failed: string | null; formatFailed: string | null; classify?: boolean; classifyFailed?: string | null };
export type TranscriptState = "loading" | "ready" | "behind" | "unavailable" | "improving" | "incomplete" | "done";
export type TranscriptEvent =
  | { kind: "segments"; meeting: string; segments: LiveSegment[] }
  /** Lines that the formatting wrote: a view shows each one in place of the line with the same id. */
  | { kind: "formatted"; meeting: string; lines: FormattedLine[] }
  /** The words of the phrase that a channel is saying now (provisional): each one replaces the last, and an empty `text` clears it. */
  | { kind: "partial"; meeting: string; channel: "you" | "others"; speaker: string | null; text: string; sinceMs: number }
  | { kind: "state"; meeting: string; state: TranscriptState }
  /** The end-of-meeting pass replaced the whole transcript: these are every line now, and a line that is not among them is gone. */
  | { kind: "replaced"; meeting: string; segments: LiveSegment[] };
export type VoicesEvent = { kind: "voices"; meeting: string; voices: LiveVoices };
export type PictureEvent = { kind: "picture"; meeting: string; picture: LivePicture } | { kind: "screen"; meeting: string; status: LiveScreen };
/** Where a pass of the summary is now (`meetings::summary::Event::Stage`): said when the work reaches it, never on a timer. */
export type SummaryStage = { stage: "sending" | "waiting" | "checking" | "part" | "merging"; part: number | null; of: number | null };
export type SummaryEvent =
  | { kind: "state"; meeting: string; pass: "format" | "running" | "final" | "classify"; state: "queued" | "working" | "done" | "current" | "failed"; code: string | null }
  | { kind: "stage"; meeting: string; pass: "format" | "running" | "final" | "classify"; stage: SummaryStage["stage"]; part: number | null; of: number | null }
  | { kind: "summary"; meeting: string; summary: LiveSummary }
  /** The classification is done: what it did by itself (`auto`), or what it proposes. A view reads the meeting and the library again. */
  | { kind: "classified"; meeting: string; auto: boolean; organized: MeetingOrganized | null; suggested: MeetingSuggested | null };

/** A folder that the classification chose: `id` when it exists, else `path` (the names of the folders to make) and the type that its rule holds. */
export type MeetingFolderPick = { id: string | null; path: string[]; kind?: string | null };
export type MeetingSuggested = { kind: string | null; tags: string[]; folder: MeetingFolderPick | null };
export type MeetingOrganized = { at: number; kind: string | null; tags: string[]; folder: string | null; created: string[] };
