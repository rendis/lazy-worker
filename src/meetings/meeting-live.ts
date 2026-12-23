/**
 * What the live views of a recording share: the floating window (`floating.ts`) and the live view of the panel
 * (`meeting-view.ts`). This file keeps no web storage and writes nothing to the page's history: the text of a meeting
 * lives in memory here and in the vault. A test (`meetings::floating::tests`) scans it for storage APIs.
 *
 * - `speakerColor` and `speakerName` are the one palette and the one naming of speakers, for every view.
 * - `LiveModel` holds the lines, the running summary and the marks, and merges the events by id.
 * - `renderTranscript` and `renderSummary` draw them, keeping the elements they already made.
 * Everything that came from a meeting is set as text.
 */
import type { Message } from "../i18n/messages";
import { collapse, fill, h, icon, setText } from "../ui/dom";
import { durations, easing, fadeText, inTiming, only, outTiming, reducedMotion, still } from "../ui/motion";
import { paragraphsOf, type Paragraph } from "./transcript-paragraphs";
import { actionButton, fillSegments, segmentsGroup } from "../ui/ui";
import { failureKey } from "./summary-words";
import { later, stepOfStage } from "./summary-steps";
import { mountSteps } from "./summary-steps-view";
import type { People, PeopleData } from "./speaker-chips";
import { isVersionTwo } from "./summary-version";
import { chipState, tokenOf } from "./speaker-tokens";
import { decidedOf } from "./summary-blocks";
import { modelChanges, speechModelName } from "./speech-model";
export { appName, meetingTitle } from "../bridge/meeting-title";

export type {
  FloatingSize, FormattedLine, Layer, LiveItem, LivePicture, LiveProposal, LiveRecording, LiveScreen, NoPictures, LiveSegment, LiveState,
  LiveSummary, LiveVoices, Pause, PictureEvent, SummaryEvent, SummaryStage, TranscriptEvent, TranscriptState, VoicesEvent, WindowState,
} from "../bridge/meeting-types";
import type {
  Layer, LivePicture, LiveProposal, LiveRecording, LiveScreen, NoPictures, LiveSegment, LiveState, LiveSummary, LiveVoices, Pause, PictureEvent, PointKind, SummaryEvent, SummaryStage,
  TranscriptEvent, TranscriptState, VoicesEvent,
} from "../bridge/meeting-types";

// --- Speakers: one color and one name per person, the same in every view -----------------------------------------------

/** How many colors the palette has for the voices of "Otros" (`--speaker-1` to `--speaker-8` in `meeting-live.css`). */
const SLOTS = 8;

/**
 * The color of a speaker, as a CSS value. "Tú" (the microphone, `you`) is always `--speaker-you`. Each voice `v<n>`
 * keeps the slot of its number, so a person keeps the color for the whole meeting and in every view. A line without
 * a voice yet is gray.
 */
export function speakerColor(speaker: string | null): string {
  if (speaker === "you") return "var(--speaker-you)";
  const number = /^v(\d+)$/.exec(speaker ?? "")?.[1];
  return number === undefined ? "var(--speaker-none)" : `var(--speaker-${((Number(number) - 1) % SLOTS) + 1})`;
}

/** The names that the person gave voices (S7 fills them). A voice without one is "Persona n". */
export type Names = ReadonlyMap<string, string>;

export function speakerName(speaker: string | null, translate: (key: Message) => string, names: Names = new Map()): string {
  if (speaker === "you") return translate("liveYou");
  const named = speaker === null ? undefined : names.get(speaker);
  if (named) return named;
  const number = /^v(\d+)$/.exec(speaker ?? "")?.[1];
  return number === undefined ? translate("liveSpeaker") : fill(translate("livePerson"), { n: Number(number) });
}

// --- Time -------------------------------------------------------------------------------------------------------------

/** How loud each channel of a recording is now, from 0 to 1 (`Level` in meetings/recorder.rs). */
export type Level = { you: number; others: number };

/** The level of one moment: below this a channel is silence. */
const WAVE_QUIET = 0.04;
/** The bars of each waveform, newest last: a level and who made it. */
const waveHistory = new WeakMap<HTMLElement, { level: number; who: "you" | "others" | "" }[]>();

/**
 * The waveform as a strip of the last moments (`meeting-level`, about ten a second): each level enters at the right and
 * moves left, so a voice reads as a moving shape and never as a few bars that shiver. A bar takes the color of who made
 * it, you or the others. The scale lifts quiet speech, because the level is dBFS from -60 to -10 (`loudness`).
 */
export function drawLevel(wave: HTMLElement, level: Level | null): void {
  const bars = Array.from(wave.children) as HTMLElement[];
  const history = waveHistory.get(wave) ?? bars.map(() => ({ level: 0, who: "" as const }));
  const loud = level ? Math.max(level.you, level.others) : 0;
  const who = loud < WAVE_QUIET ? "" : level!.you >= level!.others ? "you" : "others";
  history.push({ level: loud < WAVE_QUIET ? 0 : Math.min(1, 0.18 + 1.05 * Math.pow(loud, 0.85)), who });
  while (history.length > bars.length) history.shift();
  waveHistory.set(wave, history);
  bars.forEach((bar, index) => {
    const moment = history[index] ?? { level: 0, who: "" };
    bar.style.setProperty("--level", Math.max(0.1, moment.level).toFixed(3));
    if (bar.dataset.who !== moment.who) bar.dataset.who = moment.who;
  });
}

/** `m:ss`, or `h:mm:ss` from one hour, for a clock that counts up. Its longest text is `99:59:59`. */
export function clock(seconds: number): string {
  const total = Math.max(0, Math.floor(seconds));
  const [hours, minutes, rest] = [Math.floor(total / 3600), Math.floor(total / 60) % 60, total % 60];
  const two = (value: number) => String(value).padStart(2, "0");
  return hours > 0 ? `${hours}:${two(minutes)}:${two(rest)}` : `${minutes}:${two(rest)}`;
}

/** How long ago, in a few words: `40 s`, `3 min`, `1 h`. */
export function ago(seconds: number): string {
  if (seconds < 90) return `${Math.max(0, Math.round(seconds))} s`;
  if (seconds < 5400) return `${Math.round(seconds / 60)} min`;
  return `${Math.round(seconds / 3600)} h`;
}

// --- The model -------------------------------------------------------------------------------------------------------

/** A paragraph: consecutive lines of one speaker with no long pause (`transcript-paragraphs.ts`). Its key is the id of its first line. */
export type Turn = Paragraph<LiveSegment>;

/** A wait shorter than this is a slip of the button: it draws no divider. */
const SHORT_PAUSE_MS = 10_000;

/** The waits that a transcript shows, in order. */
export function shownPauses(pauses: readonly Pause[] | undefined): Pause[] {
  return (pauses ?? []).filter(pause => pause.endMs - pause.startMs >= SHORT_PAUSE_MS).sort((a, b) => a.startMs - b.startMs);
}

/** The paragraphs of the lines. A wait of the recording ends a paragraph, so its divider has a place. */
export function turnsOf(segments: Iterable<LiveSegment>, pauses?: readonly Pause[]): Turn[] {
  const waits = shownPauses(pauses);
  if (waits.length === 0) return paragraphsOf(segments);
  const stretches: LiveSegment[][] = [[], ...waits.map(() => [])];
  for (const segment of segments) stretches[waits.filter(pause => segment.startMs > pause.startMs).length].push(segment);
  return stretches.flatMap(stretch => paragraphsOf(stretch));
}

export type Pass = { format: boolean; running: boolean; final: boolean };

/** The provisional text of a channel: the slot is the place that the phrase keeps on screen until its final text takes it. */
type Provisional = { slot: number; speaker: string | null; text: string; sinceMs: number };

/** A final line takes the place of the provisional phrase when it starts near it (the phrase starts a little before its first voiced sound). */
const ADOPT_BEFORE_MS = 1500;
const ADOPT_AFTER_MS = 2500;

/** How long the press shows as waiting without news of the pass, and how long "already up to date" shows. */
const QUEUED_FOR_MS = 10_000;
const UP_TO_DATE_MS = 4_000;

/** Everything a live view shows, merged from the first read and the events. `changed` runs after each change. */
export class LiveModel {
  meeting: string | null = null;
  recording: LiveRecording | null = null;
  segments = new Map<number, LiveSegment>();
  summary: LiveSummary | null = null;
  marks: number[] = [];
  /** The lines that the person marked, by segment id. */
  marked = new Set<number>();
  notes = "";
  private voices: LiveVoices = { names: {}, known: [], proposals: {}, merged: {} };
  get voiceState(): LiveVoices { return this.voices; }
  names: Names = new Map();
  /** The names that the meeting window showed, which wait for a yes. */
  proposals: ReadonlyMap<string, LiveProposal> = new Map();
  pictures: LivePicture[] = [];
  /** What the chips of every view need to say a voice: its name, its proposal, its merge, and whether its speaker is still a guess. */
  get peopleData(): PeopleData {
    const tentative = new Set<string>();
    for (const segment of this.segments.values()) if (segment.tentative && segment.speaker && segment.speaker !== "you") tentative.add(segment.speaker);
    return { names: this.names, proposals: this.proposals, merged: this.voices.merged, tentative, pending: new Set(this.voices.known.filter(id => id in this.voices.names)) };
  }
  /** The state of the transcription (`loading`, `behind`, ...) that the view says in words. */
  transcription: TranscriptState | null = null;

  /** A fresh snapshot also recovers state changes missed while this window was hidden. */
  private readRecording(recording: LiveRecording | null): void {
    this.recording = recording;
    if (recording?.transcriptionInterrupted) this.transcription = "unavailable";
    else if (recording?.transcriptionInterrupted === false && this.transcription === "unavailable") {
      this.transcription = recording.partial ? "incomplete" : "ready";
    }
  }
  /** The summary passes that work now. */
  working: Pass = { format: false, running: false, final: false };
  /** When the running summary last arrived, in milliseconds on this page's clock. */
  summaryAt: number | null = null;
  /** Where the summary pass that works is now, and whether the last pass failed (the view offers a retry). */
  stage: SummaryStage | null = null;
  /** The part of a long meeting that works, kept while its stages come. */
  private part: { part: number; of: number } | null = null;
  summaryFailed = false;
  /** Why the last summary failed (a code with words, see `failureKey`). */
  summaryCode: string | null = null;
  /** The press of "Actualizar resumen" that no pass has started yet: shown at once, and cleared by the next event of the pass. */
  queued = false;
  /** Nothing new came since the summary, so the press changed nothing. Said for a few seconds. */
  upToDate = false;
  /** Why the live text correction does not work, if it does not (`meetingsEngineUnset`: no engine chosen yet). */
  formatCode: string | null = null;
  private queuedTimer: ReturnType<typeof setTimeout> | undefined;
  private upToDateTimer: ReturnType<typeof setTimeout> | undefined;
  screen: LiveScreen = { state: "idle" };
  /** The provisional text of each channel, if it shows. Kept in memory only, like everything here. */
  private partials = new Map<"you" | "others", Provisional>();
  /** The formatted text of each line that has one. */
  private masks = new Map<number, string>();
  /** The place on screen of a final line that took over a provisional phrase. */
  private slots = new Map<number, number>();
  /** The other final lines of a chunk whose provisional text a line took over: their words were on screen, so they fade in. */
  private fades = new Set<number>();
  private nextSlot = 0;
  /** "Ver original": show the real text of the lines that were formatted. */
  private original = false;
  private listeners = new Set<() => void>();

  onChange(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  private changed(): void {
    for (const listener of this.listeners) listener();
  }

  /** Starts over for the meeting that the read describes. */
  load(state: LiveState): void {
    const next = state.recording?.id ?? null;
    if (next !== this.meeting) {
      this.segments.clear();
      this.partials.clear();
      this.masks.clear();
      this.slots.clear();
      this.fades.clear();
      this.summary = null;
      this.summaryAt = null;
      this.setVoices({ names: {}, known: [], proposals: {}, merged: {} });
      this.pictures = [];
      this.transcription = null;
      this.working = { format: false, running: false, final: false };
      this.stage = null;
      this.part = null;
      this.summaryFailed = false;
      this.summaryCode = null;
      this.formatCode = null;
      this.setQueued(false);
      this.upToDate = false;
      this.screen = { state: "idle" };
    }
    this.meeting = next;
    if (state.summaryStatus) {
      const status = state.summaryStatus;
      this.working = { format: status.format, running: status.running, final: status.final };
      this.setQueued(status.queued);
      this.summaryCode = status.failed;
      this.summaryFailed = status.failed !== null;
      this.formatCode = status.formatFailed;
    }
    this.readRecording(state.recording);
    for (const segment of state.segments) this.segments.set(segment.id, segment);
    for (const line of state.formatted ?? []) this.masks.set(line.id, line.text);
    if (state.summary) {
      this.summary = state.summary;
      this.summaryAt ??= state.summary.updatedAt * 1000;
    }
    this.marks = state.marks;
    this.marked = new Set(state.marked ?? []);
    this.notes = state.notes;
    this.setVoices(state.voices);
    this.pictures = state.pictures ?? [];
    if (state.screen) this.screen = state.screen;
    this.changed();
  }

  private setVoices(voices: LiveVoices | undefined): void {
    if (!voices) return;
    this.voices = { ...voices, merged: voices.merged ?? {} };
    this.names = new Map(Object.entries(voices.names));
    this.proposals = new Map(Object.entries(voices.proposals));
    // A voice event may arrive after its lines, before them, or while the speaker is mid-phrase.
    if (Object.keys(this.voices.merged).length) {
      for (const segment of this.segments.values()) this.putSegment(segment);
    }
  }

  private speaker(id: string | null): string | null {
    if (id === null || id === "you") return id;
    // The app flattens merges. Also follow chains from older meetings, bounded as in Voices::resolve.
    const { merged } = this.voices;
    let at = id;
    for (let n = 0; n < 32 && typeof merged[at] === "string"; n++) at = merged[at];
    return at;
  }

  private putSegment(segment: LiveSegment): void {
    const speaker = this.speaker(segment.speaker);
    this.segments.set(segment.id, speaker === segment.speaker ? segment : { ...segment, speaker });
  }

  voicesEvent(event: VoicesEvent): void {
    if (event.meeting !== this.meeting && this.meeting !== null) return;
    this.setVoices(event.voices);
    this.changed();
  }

  pictureEvent(event: PictureEvent): void {
    if (event.meeting !== this.meeting && this.meeting !== null) return;
    if (event.kind === "screen") {
      this.screen = event.status;
    } else {
      const { picture } = event;
      if (!this.pictures.some(known => known.id === picture.id)) this.pictures = [...this.pictures, picture];
    }
    this.changed();
  }

  /** The recording state, read again every few seconds. A recording that ends keeps its lines for "Reunión guardada". */
  setRecording(recording: LiveRecording | null): void {
    this.readRecording(recording);
    if (recording) this.meeting = recording.id;
    this.changed();
  }

  transcript(event: TranscriptEvent): void {
    if (event.meeting !== this.meeting && this.meeting !== null) return;
    this.meeting ??= event.meeting;
    if (event.kind === "segments") {
      this.adopt(event.segments);
      // A line with the same id replaces the one before it (a speaker that changed).
      for (const segment of event.segments) this.putSegment(segment);
    } else if (event.kind === "replaced") {
      // The end-of-meeting pass: every line again. A formatted text belonged to the old words of its line.
      const kept = new Map(event.segments.map(segment => [segment.id, segment]));
      for (const id of [...this.masks.keys()]) if (kept.get(id)?.text !== this.segments.get(id)?.text) this.masks.delete(id);
      this.segments.clear();
      this.slots.clear();
      this.fades.clear();
      this.partials.clear();
      this.marked = new Set([...this.marked].filter(id => kept.has(id)));
      for (const segment of event.segments) this.putSegment(segment);
    } else if (event.kind === "formatted") {
      for (const line of event.lines) this.masks.set(line.id, line.text);
    } else if (event.kind === "partial") {
      if (event.text.trim() === "") this.partials.delete(event.channel);
      else {
        const known = this.partials.get(event.channel);
        this.partials.set(event.channel, { slot: known?.slot ?? --this.nextSlot, speaker: event.channel === "you" ? "you" : event.speaker, text: event.text, sinceMs: event.sinceMs });
      }
    } else {
      this.transcription = event.state;
    }
    this.changed();
  }

  private setQueued(queued: boolean): void {
    this.queued = queued;
    clearTimeout(this.queuedTimer);
    // The press never waits for ever on screen: if no event of the pass comes, the button goes back.
    if (queued) this.queuedTimer = setTimeout(() => { this.queued = false; this.changed(); }, QUEUED_FOR_MS);
  }

  /** The press of the summary button: it shows at once, and the events of the pass take over. */
  queue(): void {
    if (this.working.running || this.working.final) return;
    this.summaryFailed = false;
    this.summaryCode = null;
    this.upToDate = false;
    this.setQueued(true);
    this.changed();
  }

  /** The press did not reach the app. */
  unqueue(): void {
    this.setQueued(false);
    this.changed();
  }

  summaryEvent(event: SummaryEvent): void {
    if (event.meeting !== this.meeting && this.meeting !== null) return;
    // The classification after the final summary is the document's card, not a pass of the summary.
    if (event.kind === "classified") return;
    if (event.kind === "state" && event.pass === "classify") return;
    if (event.kind === "stage" && event.pass === "classify") return;
    if (event.kind === "summary") {
      this.summary = event.summary;
      this.summaryAt = Date.now();
    } else if (event.kind === "stage") {
      if (event.pass === "format") return;
      if (event.stage === "part" && event.part !== null && event.of !== null) this.part = { part: event.part, of: event.of };
      if (event.stage === "merging" && this.part) this.part = { part: this.part.of + 1, of: this.part.of };
      this.stage = { stage: event.stage, part: this.part?.part ?? null, of: this.part?.of ?? null };
      this.changed();
      return;
    } else {
      this.working = { ...this.working, [event.pass]: event.state === "working" };
      if (event.pass === "format") {
        if (event.state === "done") this.formatCode = null;
        else if (event.state === "failed") this.formatCode = event.code ?? "meetingsEngineFailed";
      } else if (event.state === "queued") {
        this.setQueued(true);
      } else {
        this.setQueued(false);
        if (event.state === "working") {
          this.summaryFailed = false;
          this.summaryCode = null;
          this.upToDate = false;
        } else {
          this.stage = null;
          this.part = null;
          this.summaryFailed = event.state === "failed";
          this.summaryCode = event.state === "failed" ? event.code : null;
          this.upToDate = event.state === "current";
          clearTimeout(this.upToDateTimer);
          if (this.upToDate) this.upToDateTimer = setTimeout(() => { this.upToDate = false; this.changed(); }, UP_TO_DATE_MS);
        }
      }
    }
    this.changed();
  }

  /** Marks a line as important, or no longer, at once; the caller saves it. */
  markLine(segment: number, marked: boolean): void {
    const next = new Set(this.marked);
    if (marked) next.add(segment);
    else next.delete(segment);
    this.marked = next;
    this.changed();
  }

  /**
   * Final lines that arrive while a channel shows provisional text: the first new line of that channel that starts near
   * the phrase takes the phrase's place on screen (`slot`), so the text changes layer in place and nothing jumps.
   */
  private adopt(segments: readonly LiveSegment[]): void {
    for (const [channel, partial] of [...this.partials]) {
      const heir = segments.find(segment => !this.segments.has(segment.id) && (segment.speaker === "you") === (channel === "you")
        && segment.startMs >= partial.sinceMs - ADOPT_BEFORE_MS && segment.startMs <= partial.sinceMs + ADOPT_AFTER_MS);
      if (!heir) continue;
      this.slots.set(heir.id, partial.slot);
      this.partials.delete(channel);
      // The rest of the chunk was in the provisional text too.
      for (const sibling of segments) {
        if (sibling !== heir && !this.segments.has(sibling.id) && (sibling.speaker === "you") === (channel === "you") && sibling.startMs >= heir.startMs) this.fades.add(sibling.id);
      }
    }
  }

  /** Whether some line was formatted: then "Ver original" has something to show. */
  get formatted(): boolean {
    return [...this.segments.values()].some(segment => this.isFormatted(segment));
  }

  private isFormatted(segment: LiveSegment): boolean {
    const mask = this.masks.get(segment.id);
    return mask !== undefined && mask.trim() !== "" && mask !== segment.text;
  }

  get showOriginal(): boolean {
    return this.original;
  }

  set showOriginal(value: boolean) {
    if (value === this.original) return;
    this.original = value;
    this.changed();
  }

  /** The lines as the views draw them: the final ones in their layer, and the provisional phrase of each channel after them. */
  lines(settled = false): LiveSegment[] {
    const out: LiveSegment[] = [];
    for (const segment of this.segments.values()) {
      const masked = this.isFormatted(segment) && !this.original;
      out.push({ ...segment, text: masked ? this.masks.get(segment.id)! : segment.text, slot: this.slots.get(segment.id), layer: masked ? "formatted" : "final", fade: this.fades.has(segment.id) || undefined });
    }
    if (!settled) {
      for (const partial of this.partials.values()) {
        out.push({ id: partial.slot, slot: partial.slot, startMs: partial.sinceMs, endMs: partial.sinceMs + 1, speaker: this.speaker(partial.speaker), text: partial.text, layer: "partial" });
      }
    }
    return out;
  }

  /** The paragraphs of the transcript, with the provisional phrases. */
  get turns(): Turn[] {
    return turnsOf(this.lines(), this.recording?.pauses);
  }

  /** The paragraphs without provisional text: what a quote or a name may cite. */
  get settledTurns(): Turn[] {
    return turnsOf(this.lines(true), this.recording?.pauses);
  }
}

// --- Drawing ---------------------------------------------------------------------------------------------------------

/**
 * Keeps `container` showing `items` in order, with one element per key. A new key makes an element, an old key keeps
 * its element (so a scroll position and a selection stay), and a key that is gone loses it.
 */
export function reconcile<T>(
  container: HTMLElement, items: readonly T[], key: (item: T) => string, make: (item: T) => HTMLElement, update: (element: HTMLElement, item: T) => void,
  elements: Map<string, HTMLElement>,
): void {
  const keep = new Set<string>();
  items.forEach((item, index) => {
    const id = key(item);
    keep.add(id);
    let element = elements.get(id);
    if (!element) {
      element = make(item);
      elements.set(id, element);
    }
    update(element, item);
    if (container.children[index] !== element) container.insertBefore(element, container.children[index] ?? null);
  });
  for (const [id, element] of elements) {
    if (!keep.has(id)) {
      element.remove();
      elements.delete(id);
    }
  }
}

/** Where a picture of a shared screen shows in the transcript: its address, its words, and what a press on it does. */
export type PictureOptions = {
  list: readonly LivePicture[];
  url(picture: LivePicture): string;
  caption(picture: LivePicture): string;
  open(picture: LivePicture): void;
};

export type TranscriptOptions = {
  translate: (key: Message) => string;
  names: Names;
  marked: ReadonlySet<number>;
  last?: number;
  /** The names that wait for a yes: the voice shows with a dashed outline and a mark. */
  proposals?: ReadonlyMap<string, LiveProposal>;
  /** The voices that a known voice of an earlier meeting named: their name shows as one that waits for a yes. */
  pending?: ReadonlySet<string>;
  /** A voice was pressed. Without it the names are not buttons (the floating window, a window that only reads). */
  onVoice?: (turn: Turn, head: HTMLElement) => void;
  /** Yes or no to a name that waits: the head of a suggested voice shows the two answers beside it (the floating window, whose names are not buttons). */
  onAnswer?: (turn: Turn, name: string, yes: boolean) => void;
  /** Which turns of a suggested voice show the answers: all of them by default; a document shows them at the voice's first line only. */
  answerAt?: (turn: Turn) => boolean;
  /** The words of a voice that is still being identified, which take the place of its name. */
  identifying?: string;
  pictures?: PictureOptions;
  /** The times when the recording waited: a divider says each one, except the shortest. */
  pauses?: readonly Pause[];
  /** A line was marked or unmarked from its hover button. Without it the lines offer no button (a view that only reads). */
  onMark?: (segment: number, marked: boolean) => void;
};

type Entry = { kind: "turn"; turn: Turn } | { kind: "picture"; picture: LivePicture } | { kind: "pause"; pause: Pause };

/** The turns, with each picture and each wait before the first turn that began after it. */
function entriesOf(turns: readonly Turn[], pictures: readonly LivePicture[], pauses?: readonly Pause[]): Entry[] {
  const later = [...pictures].sort((a, b) => a.atMs - b.atMs || a.id - b.id);
  // A wait before the first turn on screen divides nothing.
  const waits = shownPauses(pauses).filter(pause => turns.length > 0 && pause.startMs >= turns[0].segments[0].startMs);
  const entries: Entry[] = [];
  for (const turn of turns) {
    while (waits.length > 0 && waits[0].startMs < turn.segments[0].startMs) entries.push({ kind: "pause", pause: waits.shift()! });
    while (later.length > 0 && later[0].atMs <= turn.segments[0].startMs) entries.push({ kind: "picture", picture: later.shift()! });
    entries.push({ kind: "turn", turn });
  }
  for (const picture of later) entries.push({ kind: "picture", picture });
  return entries;
}

/**
 * The button that marks a line: one for the whole transcript, placed at the end of the line under the pointer (a line
 * is an inline span inside its paragraph, so it cannot hold a button of its own). A marked line keeps its highlight.
 */
function markButton(container: HTMLElement, translate: () => (key: Message) => string, onMark: () => TranscriptOptions["onMark"]) {
  const button = h("button", { type: "button", class: "turn-mark-button", tabindex: "-1" }, icon("bookmark"));
  let line: HTMLElement | null = null;
  let hideTimer = 0;
  const place = (target: HTMLElement): void => {
    window.clearTimeout(hideTimer);
    line = target;
    const marked = target.hasAttribute("data-marked");
    const words = translate()(marked ? "liveUnmarkLine" : "liveMarkLine");
    button.setAttribute("aria-label", words);
    button.dataset.tip = words;
    button.dataset.marked = String(marked);
    const rects = target.getClientRects();
    const last = rects[rects.length - 1];
    // The button lives in the scroll area, in the coordinates of its content, so it scrolls with its line.
    const area = container.parentElement;
    if (!last || !area) return;
    if (button.parentElement !== area) {
      if (getComputedStyle(area).position === "static") area.style.position = "relative";
      area.append(button);
    }
    const box = area.getBoundingClientRect();
    button.style.setProperty("--x", `${Math.min(last.right - box.left + area.scrollLeft + 4, area.scrollLeft + area.clientWidth - 26)}px`);
    button.style.setProperty("--y", `${last.top - box.top + area.scrollTop + last.height / 2}px`);
    button.dataset.shown = "true";
  };
  const hide = (): void => {
    hideTimer = window.setTimeout(() => {
      button.dataset.shown = "false";
      line = null;
    }, 220);
  };
  container.addEventListener("pointermove", event => {
    if (!onMark()) return;
    const target = event.target instanceof Element ? event.target.closest<HTMLElement>(".turn-line") : null;
    if (target && target.dataset.segment && target.dataset.layer !== "partial") place(target);
    else if (event.target !== button && !button.contains(event.target as Node)) hide();
  });
  container.addEventListener("pointerleave", event => {
    if (event.relatedTarget !== button && !button.contains(event.relatedTarget as Node)) hide();
  });
  button.addEventListener("pointerenter", () => window.clearTimeout(hideTimer));
  button.addEventListener("pointerleave", event => {
    if (!container.contains(event.relatedTarget as Node)) hide();
  });
  button.addEventListener("click", event => {
    event.stopPropagation();
    const run = onMark();
    if (!line || !run) return;
    const marked = !line.hasAttribute("data-marked");
    line.toggleAttribute("data-marked", marked);
    run(Number(line.dataset.segment), marked);
    place(line);
  });
  return button;
}

/** The name that waits for a yes on a voice that has none: shown at once, marked as pending. */
const pendingName = (speaker: string | null, names: Names, proposals: ReadonlyMap<string, LiveProposal> | undefined): string | undefined =>
  speaker !== null && !names.has(speaker) ? proposals?.get(speaker)?.name : undefined;

/** A voice that has no name yet: the app has a number for it, and the page says "Persona n". */
const unnamed = (speaker: string | null, names: Names): boolean => speaker !== null && speaker !== "you" && /^v\d+$/.test(speaker) && !names.has(speaker);

// --- Text that writes itself in ------------------------------------------------------------------------------------

/** New words come in a few at a time, as a chat that streams: one step every this many ms, and all of them within
    `TYPE_MAX_MS`, so a long phrase never lags behind the next one. */
const TYPE_STEP_MS = 30;
const TYPE_MAX_MS = 900;
const typing = new WeakMap<HTMLElement, { target: string; timer: number }>();

/** Stops the words that `typeText` is still writing into `node`. */
function stopTyping(node: HTMLElement): void {
  const running = typing.get(node);
  if (!running) return;
  window.clearTimeout(running.timer);
  typing.delete(node);
}

/**
 * Writes `text` into `node` a few words at a time, from what it shows now, when the new text goes on from it. A text
 * that does not go on from it, a node that cannot animate, and reduced motion write it at once.
 */
export function typeText(node: HTMLElement, text: string): void {
  const running = typing.get(node);
  if (running) {
    running.target = text;
    return;
  }
  const shown = node.textContent ?? "";
  if (shown === text) return;
  if (still(node) || !text.startsWith(shown)) {
    node.textContent = text;
    return;
  }
  const entry = { target: text, timer: 0 };
  typing.set(node, entry);
  const steps = TYPE_MAX_MS / TYPE_STEP_MS;
  const tick = (): void => {
    const now = node.textContent ?? "";
    if (now === entry.target || !entry.target.startsWith(now) || still(node)) {
      node.textContent = entry.target;
      typing.delete(node);
      return;
    }
    const rest = entry.target.slice(now.length).match(/\s*\S+/g) ?? [entry.target.slice(now.length)];
    const take = Math.max(1, Math.ceil(rest.length / steps));
    node.textContent = now + rest.slice(0, take).join("");
    entry.timer = window.setTimeout(tick, TYPE_STEP_MS);
  };
  tick();
}

/** How much of its color a provisional line keeps (the same number is in `meeting-live.css`). */
const PARTIAL_OPACITY = 0.6;

/**
 * Sets the text and the layer of a line in place. The element stays, so the paragraph does not reflow around it and the
 * scroll position stays; a text that changes fades in from a dip of its own opacity (a provisional text that grows only
 * dips a little), and a layer that changes fades through the `opacity` transition of the line. The first text of a line shows at once.
 */
function swapLine(line: HTMLElement, text: string, layer: Layer, stream: boolean, fade = false): void {
  const first = line.dataset.layer === undefined;
  // A final line whose words were already on screen in the provisional text of its chunk fades in where it lands.
  if (first && fade && stream && !still(line)) {
    line.dataset.layer = layer;
    line.textContent = text;
    line.animate([{ opacity: 0.1 }, { opacity: 1 }], inTiming);
    return;
  }
  const from = line.dataset.layer;
  line.dataset.layer = layer;
  // A crossfade is on its way: it writes the newest text when the old one is gone.
  const waiting = crossfades.get(line);
  if (waiting) {
    waiting.text = text;
    return;
  }
  // A new line, and a line whose words go on in the same layer, write themselves in as a chat does. What the view had
  // when it opened shows at once.
  if (first || from === layer) {
    if (!stream || still(line)) {
      stopTyping(line);
      line.textContent = text;
      return;
    }
    if (typing.has(line) || text.startsWith(line.textContent ?? "")) {
      typeText(line, text);
      return;
    }
  }
  stopTyping(line);
  if (line.textContent === text) return;
  const base = layer === "partial" ? PARTIAL_OPACITY : 1;
  if (still(line)) {
    line.textContent = text;
    return;
  }
  if (from !== layer) {
    // The provisional text gives way to the written one, and that one to the formatted one: the old words fade out and the
    // new ones fade in, in place, so the paragraph keeps its place. Reduced motion writes the text at once (above).
    const out = line.animate([{ opacity: from === "partial" ? PARTIAL_OPACITY : 1 }, { opacity: 0.1 }], { ...outTiming, fill: "forwards" });
    const entry = { text, timer: 0 };
    crossfades.set(line, entry);
    entry.timer = window.setTimeout(() => {
      crossfades.delete(line);
      line.textContent = entry.text;
      out.cancel();
      line.animate([{ opacity: 0.1 }, { opacity: line.dataset.layer === "partial" ? PARTIAL_OPACITY : 1 }], inTiming);
    }, durations.fadeOut);
    return;
  }
  line.textContent = text;
  line.animate([{ opacity: base * 0.75 }, { opacity: base }], inTiming);
}
/** The lines that fade between two layers now, with the text that they will show when the old one is gone. */
const crossfades = new WeakMap<HTMLElement, { text: string; timer: number }>();

/** The transcript as turns: the speaker on its own line, a colored dot and the name, the words below. */
export function transcriptDrawer(container: HTMLElement) {
  const elements = new Map<string, HTMLElement>();
  /** The elements of the lines of each turn, so a formatted line replaces its raw one in place. */
  const lines = new WeakMap<HTMLElement, Map<string, HTMLElement>>();
  /** What the press on a head needs: the turn it shows now, and what to do. */
  const pressed = new WeakMap<HTMLElement, { turn: Turn; name?: string; press?: (turn: Turn, head: HTMLElement) => void }>();
  let current: TranscriptOptions | null = null;
  // The hover button sits in the scroll area, beside the lines, and is no entry of the list.
  markButton(container, () => current?.translate ?? (key => key), () => current?.onMark);
  // The first drawing shows what was said before the view opened at once; later words write themselves in.
  let stream = false;
  return (all: readonly Turn[], options: TranscriptOptions): void => {
    current = options;
    const streaming = stream && all.length > 0;
    if (all.length > 0) stream = true;
    const turns = options.last === undefined ? all : all.slice(-options.last);
    const entries = entriesOf(turns, options.pictures?.list ?? [], options.pauses);
    // The lines where the speech model changed mid-meeting: a thin divider before each (and the name on hover, below).
    const changed = modelChanges(turns.flatMap(turn => turn.segments));
    reconcile(
      container, entries, entry => entry.kind === "turn" ? `t${entry.turn.key}` : entry.kind === "picture" ? `p${entry.picture.id}` : `w${entry.pause.startMs}`,
      entry => {
        if (entry.kind === "pause") return h("div", { class: "turn-pause", role: "separator" }, h("span", {}, icon("pause"), h("span", {})));
        if (entry.kind === "picture") {
          const figure = h("figure", { class: "turn-picture" }, h("figcaption", {}), h("button", { type: "button", class: "turn-picture-button" }, h("img", { alt: "", decoding: "async" })));
          return figure;
        }
        const dot = h("span", { class: "turn-dot", "aria-hidden": "true" });
        const name = h("span", { class: "turn-name" });
        // The "?" of a name that waits for a yes: shown only while a proposal stands (`data-proposed` on the head).
        const pending = h("span", { class: "turn-pending", "aria-hidden": "true" }, "?");
        const answers = h("span", { class: "turn-answers" },
          h("button", { type: "button", class: "turn-yes" }, icon("check")), h("button", { type: "button", class: "turn-no" }, icon("x")));
        const head = h("div", { class: "turn-head" }, dot, name, pending, answers, h("time", { class: "turn-time" }));
        for (const [button, yes] of [[answers.firstElementChild!, true], [answers.lastElementChild!, false]] as const) {
          button.addEventListener("click", event => {
            event.stopPropagation();
            const known = pressed.get(head);
            if (known?.turn && known.name && current?.onAnswer) current.onAnswer(known.turn, known.name, yes);
          });
        }
        head.addEventListener("click", () => {
          const known = pressed.get(head);
          if (known?.press) known.press(known.turn, head);
        });
        head.addEventListener("keydown", event => {
          if (event.key !== "Enter" && event.key !== " ") return;
          event.preventDefault();
          const known = pressed.get(head);
          if (known?.press) known.press(known.turn, head);
        });
        const element = h("div", { class: "turn" }, head, h("p", { class: "turn-text" }));
        element.dataset.turn = String(entry.turn.key);
        lines.set(element, new Map());
        return element;
      },
      (element, entry) => {
        if (entry.kind === "pause") {
          setText(element.querySelector<HTMLElement>("span > span")!, fill(options.translate("livePausedFor"), { time: ago((entry.pause.endMs - entry.pause.startMs) / 1000) }));
          return;
        }
        if (entry.kind === "picture") {
          const { picture } = entry;
          const shown = options.pictures!;
          const caption = shown.caption(picture);
          const text = element.querySelector("figcaption")!;
          if (text.textContent !== caption) text.textContent = caption;
          const image = element.querySelector("img")!;
          const url = shown.url(picture);
          if (image.getAttribute("src") !== url) image.setAttribute("src", url);
          image.alt = options.translate("pictureAlt");
          const button = element.querySelector("button")!;
          button.setAttribute("aria-label", options.translate("pictureOpen"));
          button.title = options.translate("pictureOpen");
          (button as HTMLButtonElement).onclick = () => shown.open(picture);
          element.dataset.picture = String(picture.id);
          element.style.setProperty("--picture-ratio", picture.width > 0 && picture.height > 0 ? `${picture.width} / ${picture.height}` : "16 / 9");
          return;
        }
        const { turn } = entry;
        // The color is the turn's, so the dot, the name and a chip made of them share it.
        element.style.setProperty("--speaker", speakerColor(turn.speaker));
        const name = element.querySelector<HTMLElement>(".turn-name")!;
        const proposed = pendingName(turn.speaker, options.names, options.proposals);
        const waiting = turn.speaker !== null && (options.pending?.has(turn.speaker) ?? false) && options.names.has(turn.speaker);
        // The name that waits for an answer: the window's, or the one of a known voice that sounds like this one.
        const asked = proposed ?? (waiting ? options.names.get(turn.speaker!) : undefined);
        const state = turn.speaker === null ? null : chipState({ voice: turn.speaker, named: options.names.has(turn.speaker) && !waiting, proposed: asked !== undefined, tentative: turn.segments.some(segment => segment.tentative) });
        const label = proposed ?? (state === "progress" && options.identifying ? options.identifying : speakerName(turn.speaker, options.translate, options.names));
        if (name.textContent !== label) name.textContent = label;
        const pendingMark = element.querySelector<HTMLElement>(".turn-pending")!;
        if (pendingMark.dataset.tip !== options.translate("voicePending")) pendingMark.dataset.tip = options.translate("voicePending");
        // A voice that the person can name is a button: it shows dashed until it has a name, with a mark when a name waits.
        const head = element.querySelector<HTMLElement>(".turn-head")!;
        const press = options.onVoice && turn.speaker !== null && turn.speaker !== "you" ? options.onVoice : undefined;
        pressed.set(head, { turn, name: asked, press });
        const time = clock(turn.startMs / 1000);
        const stamp = element.querySelector<HTMLElement>(".turn-time")!;
        if (stamp.textContent !== time) stamp.textContent = time;
        head.toggleAttribute("data-unnamed", unnamed(turn.speaker, options.names) && proposed === undefined);
        head.toggleAttribute("data-proposed", asked !== undefined);
        // The same three states as the chips of the summary: confirmed, suggested, and a voice that is still being identified.
        if (state === null) head.removeAttribute("data-state");
        else head.dataset.state = state;
        // The answers of a suggested name: only for a view that takes them, and only while the name waits.
        const answerable = options.onAnswer !== undefined && asked !== undefined && (options.answerAt?.(turn) ?? true);
        head.toggleAttribute("data-answerable", answerable);
        const yes = element.querySelector<HTMLButtonElement>(".turn-yes")!;
        const no = element.querySelector<HTMLButtonElement>(".turn-no")!;
        if (answerable) {
          yes.setAttribute("aria-label", fill(options.translate("voiceYes"), { name: asked.split(" ")[0] }));
          no.setAttribute("aria-label", options.translate("voiceNo"));
          yes.dataset.tip = yes.getAttribute("aria-label")!;
          no.dataset.tip = options.translate("voiceNo");
        }
        yes.inert = no.inert = !answerable;
        if (press) {
          head.setAttribute("role", "button");
          head.tabIndex = 0;
          head.setAttribute("aria-label", `${asked ? fill(options.translate("voicePendingName"), { name: asked }) : label} · ${options.translate("voiceRename")}`);
        } else {
          head.removeAttribute("role");
          head.removeAttribute("tabindex");
          head.removeAttribute("aria-label");
        }
        // The lines of a paragraph are inline spans, so a new line appends to the open paragraph and a formatted one
        // replaces its raw one in place. Each keeps its id for the markers, the quotes and the jumps.
        reconcile(
          element.querySelector<HTMLElement>(".turn-text")!, turn.segments.map((segment, index) => ({ segment, text: turn.texts[index] })), item => String(item.segment.slot ?? item.segment.id),
          () => h("span", { class: "turn-line" }),
          (line, { segment, text }) => {
            swapLine(line, text, segment.layer ?? "final", streaming, segment.fade);
            // The document of a past meeting finds a cited line by its id.
            line.dataset.segment = String(segment.id);
            line.toggleAttribute("data-marked", options.marked.has(segment.id));
            // The model that wrote it shows on hover only, as a tip; the divider says where it changed.
            if (segment.model) line.dataset.model = speechModelName(segment.model);
            else delete line.dataset.model;
            line.toggleAttribute("data-model-changed", changed.has(segment.id));
          },
          lines.get(element)!,
        );
      },
      elements,
    );
  };
}

/**
 * The lines that are marked: each line marked by its id, and the lines that a moment of the old "Marcar" button covers,
 * said in the 15 s before it and the 5 s after (`marked` in `summary/prompt.rs`).
 */
export function markedIds(segments: Iterable<LiveSegment>, marks: readonly number[], lines: ReadonlySet<number> = new Set()): Set<number> {
  const ids = new Set<number>();
  for (const segment of segments) {
    if (lines.has(segment.id) || marks.some(mark => segment.endMs >= Math.max(0, mark - 15_000) && segment.startMs <= mark + 5_000)) ids.add(segment.id);
  }
  return ids;
}

/** Opens `node` from no height while it fades in, so what is under it moves down instead of jumping. */
function grow(node: HTMLElement): void {
  if (still(node)) return;
  const height = node.getBoundingClientRect().height;
  node.animate([{ height: "0px", opacity: 0, overflow: "hidden" }, { height: `${height}px`, opacity: 1, overflow: "hidden" }], { duration: durations.move, easing });
}

/** Fades `node` out and closes its height, then takes it out. A timer ends it too, as a hidden window may not animate. */
function shrink(node: HTMLElement): void {
  if (still(node)) {
    node.remove();
    return;
  }
  const height = node.getBoundingClientRect().height;
  const animation = node.animate([{ height: `${height}px`, opacity: 1, overflow: "hidden" }, { height: "0px", opacity: 0, overflow: "hidden" }], { duration: durations.move, easing, fill: "forwards" });
  const end = (): void => node.remove();
  void animation.finished.then(end, end);
  window.setTimeout(end, durations.move + 80);
}

/** The sections of a summary from before the redesign, in the order they show. */
const OLD_SECTIONS = [
  ["decisions", "liveAgreements"],
  ["tasks", "livePending"],
  ["questions", "liveQuestions"],
] as const;

/** A row of the running summary: a sentence with its people as chips, or a task with its owner and date. */
type SummaryRow = { key: string; text: string; kind?: PointKind; waiting?: boolean; task?: boolean; owner?: string | null; ownerVoice?: string | null; due?: string | null };
/** A section of the running summary: the overview, the tasks of the person or of the others, the box, a topic, or one of the four of version 1. */
type SummaryBlock = { key: string; title: string; paragraph?: boolean; rows: SummaryRow[]; range?: string };

const KIND_ICON: Record<Exclude<PointKind, "point">, string> = { decision: "circle-check", question: "circle-help", blocker: "triangle-alert" };
const KIND_WORDS: Record<Exclude<PointKind, "point">, Message> = { decision: "kindDecision", question: "kindQuestion", blocker: "kindBlocker" };

/** The sections to show, from the summary: version 2 as the parts of the document; version 1 as its sections that have items. */
export function summaryBlocks(summary: LiveSummary | null, translate: (key: Message) => string): SummaryBlock[] {
  if (!summary) return [];
  const tasks = (summary.tasks ?? []).map((item): SummaryRow => ({
    key: `${item.text}\u0000${item.owner ?? ""}\u0000${item.ownerVoice ?? ""}\u0000${item.due ?? ""}`, text: item.text, task: true, owner: item.owner, ownerVoice: item.ownerVoice, due: item.due,
  }));
  if (isVersionTwo(summary)) {
    // The order of the document (`summary-page.ts`): what matters, what is on the person, on everyone else, the box, the topics.
    const blocks: SummaryBlock[] = [];
    const add = (key: string, title: Message, rows: SummaryRow[]) => { if (rows.length > 0) blocks.push({ key, title: translate(title), rows }); };
    if (summary.overview) blocks.push({ key: "overview", title: "", paragraph: true, rows: [{ key: summary.overview, text: summary.overview }] });
    const waits = (summary.byPerson ?? []).filter(person => person.person === tokenOf("you")).flatMap(person => person.items).filter(item => item.kind === "waiting");
    add("you", "docForYou", [...tasks.filter(task => task.ownerVoice === "you").map(task => ({ ...task, ownerVoice: null, owner: null })), ...waits.map(item => ({ key: `waiting\u0000${item.text}`, text: item.text, waiting: true }))]);
    add("others", "docOthers", tasks.filter(task => task.ownerVoice !== "you"));
    add("decided", "docDecided", decidedOf(summary).map(item => ({ key: `${item.kind}\u0000${item.text}`, text: item.text, kind: item.kind })));
    (summary.topics ?? []).forEach(topic => {
      const points = topic.points.filter(point => point.kind === "point");
      if (points.length === 0) return;
      const range = topic.startMs !== null && topic.endMs !== null ? `${clock(topic.startMs / 1000)}–${clock(topic.endMs / 1000)}` : undefined;
      blocks.push({ key: `topic:${topic.title}`, title: topic.title.trim() || translate("docTopic"), range, rows: points.map(point => ({ key: point.text, text: point.text })) });
    });
    return blocks;
  }
  return OLD_SECTIONS.flatMap(([field, title]): SummaryBlock[] => {
    if (field === "tasks") return tasks.length > 0 ? [{ key: field, title: translate(title), rows: tasks }] : [];
    const items = summary[field] ?? [];
    return items.length > 0 ? [{ key: field, title: translate(title), rows: items.map(item => ({ key: item.text, text: item.text })) }] : [];
  });
}

/**
 * The running summary as a document: the overview, the tasks, what was decided and the topics. Version 1 shows its sections
 * instead. A task shows its owner and date. A new summary changes it in place: a row that stays keeps its element, a new
 * one opens and writes itself in, and one that went closes, so nothing in it jumps. The people in it are chips of `people`,
 * which keep their names current when a voice is named or confirmed anywhere.
 */
export function summaryDrawer(container: HTMLElement) {
  const sections = new Map<string, HTMLElement>();
  const items = new WeakMap<HTMLElement, Map<string, HTMLElement>>();
  const empty = h("p", { class: "live-empty" });
  let drawn = false;
  /** Answers whether it added nodes, so the caller draws the icons of the new ones. */
  return (summary: LiveSummary | null, translate: (key: Message) => string, note: string, people: People): boolean => {
    const animate = drawn;
    drawn = true;
    let added = false;
    const blocks = summaryBlocks(summary, translate);
    // The note of an empty summary, in place of the sections.
    if (blocks.length === 0) {
      setText(empty, note);
      if (!empty.isConnected) {
        container.prepend(empty);
        if (animate) grow(empty);
      }
    } else if (empty.isConnected) {
      if (animate) shrink(empty);
      else empty.remove();
    }
    const live = new Set(blocks.map(block => block.key));
    for (const [key, section] of sections) {
      if (live.has(key)) continue;
      sections.delete(key);
      if (animate) shrink(section);
      else section.remove();
    }
    let before: HTMLElement | null = null;
    for (const block of blocks) {
      let section = sections.get(block.key);
      const fresh = !section;
      if (!section) {
        section = h("section", { class: "summary-section" }, block.title ? h("h3", {}, h("span", { class: "summary-title" }), h("span", { class: "summary-range" })) : false, block.paragraph ? h("div", { class: "summary-overview-box" }) : h("ul", {}));
        sections.set(block.key, section);
        items.set(section, new Map());
        added = true;
      }
      // In the order of the blocks, after the section that comes before it.
      if (before ? section.previousElementSibling !== before : section !== container.querySelector(".summary-section")) {
        if (before) before.after(section);
        else if (empty.isConnected) empty.after(section);
        else container.prepend(section);
      }
      before = section;
      // The overview has no title over it, as in the document.
      if (block.title) {
        setText(section.querySelector(".summary-title")!, block.title);
        setText(section.querySelector(".summary-range")!, block.range ?? "");
      }
      const known = items.get(section)!;
      const list = section.querySelector<HTMLElement>("ul, .summary-overview-box")!;
      const keep = new Set<string>();
      block.rows.forEach((row, index) => {
        keep.add(row.key);
        let element = known.get(row.key);
        if (!element) {
          const words = block.paragraph ? h("p", { class: "summary-overview" }) : h("span", { class: "summary-words" });
          const detail = row.task && (row.ownerVoice || row.owner || row.due) ? h("span", { class: "summary-detail", "data-later": animate ? "" : undefined }) : undefined;
          if (detail) {
            if (row.ownerVoice) detail.append(people.chip(row.ownerVoice));
            else if (row.owner) detail.append(row.owner);
            if (row.due) detail.append(`${row.ownerVoice || row.owner ? " · " : ""}${row.due}`);
          }
          const lead = row.kind && row.kind !== "point"
            ? h("span", { class: "summary-kind", "data-kind": row.kind, role: "img", "aria-label": translate(KIND_WORDS[row.kind]) }, icon(KIND_ICON[row.kind]))
            : row.waiting ? h("span", { class: "summary-kind", "data-kind": "waiting", role: "img", "aria-label": translate("docReportWaiting") }, icon("hourglass")) : row.task ? icon("circle") : false;
          element = block.paragraph ? words : h("li", { class: row.task ? "summary-task" : row.waiting || (row.kind && row.kind !== "point") ? "summary-point" : undefined }, lead, words, detail || false);
          known.set(row.key, element);
          list.insertBefore(element, list.children[index] ?? null);
          added = true;
          if (animate && !fresh) grow(element);
          // Its words write themselves in, as the transcript does. A text with people in it opens at once: chips cannot be typed.
          if (animate && !/@\{/.test(row.text)) typeText(words, row.text);
          else people.text(words, row.text, { legacy: !isVersionTwo(summary) });
        } else if (list.children[index] !== element) {
          list.insertBefore(element, list.children[index] ?? null);
        }
      });
      for (const [key, row] of known) {
        if (keep.has(key)) continue;
        known.delete(key);
        if (animate) shrink(row);
        else row.remove();
      }
      if (fresh && animate) grow(section);
    }
    return added;
  };
}

/**
 * Keeps a scroll area at its end while the person reads the newest words, and lets go when they scroll back: then it
 * stays where they are, whatever arrives, and `button` (an "end" button over the area) brings them back. Reaching the end
 * by hand follows again. The scroll glides to the end as the words come in, never jumps. While the person reads back, the
 * line at the top of the area stays where it is when the lines above it change (a final text that replaces a provisional
 * one, the end-of-meeting pass): WebKit has no scroll anchoring (`overflow-anchor`), so this does it for every engine.
 */
export function followEnd(scroll: HTMLElement, content: HTMLElement, button: HTMLElement) {
  let following = true;
  let gliding = 0;
  // The engine's own anchoring would move the scroll a second time where it exists.
  scroll.style.overflowAnchor = "none";
  /** The first lines that show at the top of the area, and how far below the top each was. The end-of-meeting pass may
   * drop the first one (its words joined another line): the next one that stays holds the place then. */
  type Held = { line: HTMLElement; id: string | undefined; top: number };
  const HELD = 4;
  let anchor: Held[] = [];
  const visible = (): HTMLElement[] => {
    const lines = content.querySelectorAll<HTMLElement>("[data-segment]");
    const top = scroll.getBoundingClientRect().top;
    // The lines are in document order: the first whose bottom is below the top of the area.
    let low = 0;
    let high = lines.length;
    while (low < high) {
      const middle = (low + high) >> 1;
      if (lines[middle].getBoundingClientRect().bottom <= top) low = middle + 1;
      else high = middle;
    }
    return Array.from(lines).slice(low, low + HELD);
  };
  const remember = (): void => {
    const top = scroll.getBoundingClientRect().top;
    anchor = following ? [] : visible().map(line => ({ line, id: line.dataset.segment, top: line.getBoundingClientRect().top - top }));
  };
  /** Puts the remembered place back where it was. A line that another took over is found again by its id. */
  const hold = (): void => {
    for (const held of anchor) {
      const line = held.line.isConnected ? held.line : held.id ? content.querySelector<HTMLElement>(`[data-segment="${held.id}"]`) : null;
      if (!line) continue;
      const moved = line.getBoundingClientRect().top - scroll.getBoundingClientRect().top - held.top;
      if (Math.abs(moved) >= 1) scroll.scrollTop += moved;
      break;
    }
    remember();
  };
  const bottom = (): number => scroll.scrollHeight - scroll.clientHeight;
  const atEnd = (): boolean => bottom() - scroll.scrollTop < 24;
  const show = (): void => {
    button.dataset.shown = String(!following);
    button.inert = following;
  };
  /** Moves toward the end, a part of the way each frame, so new lines slide up into view. */
  const glide = (): void => {
    if (gliding) return;
    const step = (): void => {
      const left = bottom() - scroll.scrollTop;
      if (!following || left <= 1) {
        gliding = 0;
        return;
      }
      scroll.scrollTop += reducedMotion.matches ? left : Math.max(1, left * 0.18);
      gliding = window.requestAnimationFrame(step);
    };
    gliding = window.requestAnimationFrame(step);
  };
  // Only the person's own scrolling lets go: a wheel, a drag of the bar, a touch or a key.
  let touched = 0;
  const touch = (): void => {
    touched = Date.now();
  };
  for (const event of ["wheel", "pointerdown", "touchstart", "keydown"] as const) scroll.addEventListener(event, touch, { passive: true });
  scroll.addEventListener("scroll", () => {
    if (Date.now() - touched > 600) return;
    const was = following;
    following = atEnd();
    if (!following && gliding) {
      window.cancelAnimationFrame(gliding);
      gliding = 0;
    }
    if (was !== following) show();
    remember();
  }, { passive: true });
  // New words make the content taller: follow them when following, or keep the person's place when not.
  new ResizeObserver(() => {
    if (following) glide();
    else hold();
  }).observe(content);
  button.addEventListener("click", () => {
    following = true;
    anchor = [];
    show();
    scroll.scrollTo({ top: bottom(), behavior: reducedMotion.matches ? "auto" : "smooth" });
  });
  show();
  return {
    /** Back to the end at once, for a view that opens. */
    reset(): void {
      following = true;
      anchor = [];
      show();
      scroll.scrollTop = bottom();
    },
    get following(): boolean {
      return following;
    },
  };
}

// --- Progress of "Actualizar resumen" ----------------------------------------------------------------------------------

const STAGE_WORDS: Record<SummaryStage["stage"], Message> = {
  sending: "liveStageSending", waiting: "liveStageWaiting", checking: "liveStageChecking", part: "liveStagePart", merging: "liveStageMerging",
};

/** The words of the stage, with the part of a long meeting when there is one. */
export function stageWords(stage: SummaryStage, translate: (key: Message) => string): string {
  if (stage.stage === "part") return fill(translate("liveStagePart"), { part: stage.part ?? 1, of: stage.of ?? 1 });
  const words = translate(STAGE_WORDS[stage.stage]);
  return stage.part !== null && stage.of !== null && stage.stage !== "merging" ? `${fill(translate("liveStagePart"), { part: stage.part, of: stage.of }).replace(/…$/, "")} · ${words}` : words;
}

/**
 * The progress of the summary: its steps while a pass works (`summary-steps-view.ts`, a bar that shimmers between them,
 * never a share nobody measured), and the failure with a retry when it did not. It opens and closes as a `.collapse` and
 * keeps its last state while it closes. Both live views use it.
 */
export function progressDrawer(translate: (key: Message) => string, retry: () => void) {
  const words = h("span", { class: "live-progress-words", role: "status" });
  const steps = mountSteps(translate, false);
  const again = actionButton({ icon: "rotate-ccw", label: translate("liveRetry"), class: "live-progress-retry" });
  again.addEventListener("click", retry);
  const box = collapse(h("div", { class: "live-progress" }, words, steps.root, again));
  let last = "";
  let wasActive = false;
  return {
    root: box.root,
    draw(model: LiveModel, active: boolean): void {
      const failed = model.summaryFailed && !active && !model.queued;
      const queued = model.queued && !active;
      const stage = active ? model.stage : null;
      box.set(active || queued || failed);
      box.root.dataset.failed = String(failed);
      only([again, steps.root, words], failed ? [again, words] : queued ? [words] : [steps.root]);
      // The words stay while the box closes, so it does not empty before it is gone.
      if (failed) last = translate(failureKey(model.summaryCode));
      else if (queued) last = translate("liveQueued");
      fadeText(words, last);
      // A new pass starts at Enviado; inside a pass the steps only move forward.
      if (active) {
        const next = stage ? stepOfStage(stage.stage) : "sent";
        steps.set(wasActive ? later(steps.step, next) : next, stage);
      } else if (wasActive && !failed && !queued) steps.set("done");
      wasActive = active;
    },
  };
}

// --- What the screen watcher does ---------------------------------------------------------------------------------------

const PROGRAM_NAMES = { zoom: "Zoom", meet: "Meet", teams: "Teams" } as const;

const NO_PICTURES: Record<NoPictures, Message> = {
  noEngine: "picturesNoEngine", denied: "picturesDenied", failed: "picturesFailed", noWindow: "picturesNoWindow", noModels: "picturesNoModels",
  people: "picturesPeople", unclear: "picturesUnclear", engine: "picturesEngine", nobody: "picturesNobody", noFrames: "picturesNoFrames",
};

/** How many pictures a meeting has, or why it has none. Empty when neither is known. */
export function picturesWords(count: number, why: string | null | undefined, translate: (key: Message) => string): string {
  if (count > 0) return count === 1 ? translate("picturesOne") : fill(translate("picturesMany"), { n: count });
  return why && why in NO_PICTURES ? translate(NO_PICTURES[why as NoPictures]) : "";
}

/** The status line of the shared screens and names: why something is read, or why nothing is. Names of programs only. */
export function screenWords(screen: LiveScreen, pictures: number, translate: (key: Message) => string): string {
  switch (screen.state) {
    case "following": {
      const window = screen.app ? fill(translate("liveScreenFollowing"), { app: PROGRAM_NAMES[screen.app] }) : translate("liveScreenFollowingOther");
      const about = picturesWords(pictures, screen.why === "noFrames" ? null : screen.why, translate);
      return about ? `${window} · ${about}` : window;
    }
    case "searching": return translate("liveScreenSearching");
    case "denied": return translate("liveScreenDenied");
    case "off": return translate("liveScreenOff");
    case "paused": return translate("liveScreenPaused");
    case "unwatched": return translate("liveScreenUnwatched");
    case "failed": return translate("liveScreenFailed");
    case "idle": return "";
  }
}

// --- "Ver original" ----------------------------------------------------------------------------------------------------

/**
 * "aa | Aa": the words as they were heard, or the text that the formatting corrected, which is what shows at first. It
 * appears once a line has a corrected text (`data-shown`); the floating window keeps its place and says that there is none.
 */
export function formatSwitch(model: LiveModel, translate: (key: Message) => string) {
  const root = segmentsGroup({ name: "format", label: translate("formatLabel"), class: "format-switch", attributes: { "data-shown": "false" } });
  fillSegments(root, { name: "format" }, [
    { value: "raw", label: [h("span", { "aria-hidden": "true" }, "aa")], tip: true },
    { value: "neat", label: [h("span", { "aria-hidden": "true" }, "Aa")], tip: true },
  ]);
  const [raw, neat] = root.querySelectorAll<HTMLElement>("[data-format]");
  root.addEventListener("click", event => {
    const button = (event.target as Element).closest<HTMLElement>("[data-format]");
    if (button && model.formatted) model.showOriginal = button.dataset.format === "raw";
  });
  return {
    root,
    /** `note` takes the place of the tip of the corrected text: why there is none, or what works on it. */
    draw(note?: string): void {
      const shown = model.formatted;
      root.dataset.shown = String(shown);
      root.setAttribute("aria-label", translate("formatLabel"));
      raw.setAttribute("aria-pressed", String(shown && model.showOriginal));
      neat.setAttribute("aria-pressed", String(!shown || !model.showOriginal));
      for (const [button, words] of [[raw, translate("formatRaw")], [neat, note ?? translate("formatNeat")]] as const) {
        button.setAttribute("aria-label", words);
        button.dataset.tip = words;
      }
    },
  };
}
