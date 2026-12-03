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
import type { Message } from "./messages";
import { collapse, fill, h, icon, setText } from "./dom";
import { durations, inTiming, outTiming, still } from "./motion";
import { paragraphsOf, type Paragraph } from "./transcript-paragraphs";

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
export type LiveVoices = { names: Record<string, string>; known: string[]; proposals: Record<string, LiveProposal> };
/** A picture of a shared screen: when it was shown, in milliseconds on the meeting clock. The view loads it by its id. */
export type LivePicture = { id: number; atMs: number; mime: string; width: number; height: number };
export type LiveRecording = {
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
  marks: number[];
  notes: string;
  voices: LiveVoices;
  pictures: LivePicture[];
  screen?: LiveScreen;
};
export type TranscriptState = "loading" | "ready" | "behind" | "unavailable" | "done";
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

export function turnsOf(segments: Iterable<LiveSegment>): Turn[] {
  return paragraphsOf(segments);
}

export type Pass = { format: boolean; running: boolean; final: boolean };

/** The provisional text of a channel: the slot is the place that the phrase keeps on screen until its final text takes it. */
type Provisional = { slot: number; speaker: string | null; text: string; sinceMs: number };

/** A final line takes the place of the provisional phrase when it starts near it (the phrase starts a little before its first voiced sound). */
const ADOPT_BEFORE_MS = 1500;
const ADOPT_AFTER_MS = 2500;

/** Everything a live view shows, merged from the first read and the events. `changed` runs after each change. */
export class LiveModel {
  meeting: string | null = null;
  recording: LiveRecording | null = null;
  segments = new Map<number, LiveSegment>();
  summary: LiveSummary | null = null;
  marks: number[] = [];
  notes = "";
  names: Names = new Map();
  /** The names that the meeting window showed, which wait for a yes. */
  proposals: ReadonlyMap<string, LiveProposal> = new Map();
  pictures: LivePicture[] = [];
  /** The state of the transcription (`loading`, `behind`, ...) that the view says in words. */
  transcription: TranscriptState | null = null;
  /** The summary passes that work now. */
  working: Pass = { format: false, running: false, final: false };
  /** When the running summary last arrived, in milliseconds on this page's clock. */
  summaryAt: number | null = null;
  /** Where the summary pass that works is now, and whether the last pass failed (the view offers a retry). */
  stage: SummaryStage | null = null;
  /** The part of a long meeting that works, kept while its stages come. */
  private part: { part: number; of: number } | null = null;
  summaryFailed = false;
  screen: LiveScreen = { state: "idle" };
  /** The provisional text of each channel, if it shows. Kept in memory only, like everything here. */
  private partials = new Map<"you" | "others", Provisional>();
  /** The formatted text of each line that has one. */
  private masks = new Map<number, string>();
  /** The place on screen of a final line that took over a provisional phrase. */
  private slots = new Map<number, number>();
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
      this.summary = null;
      this.summaryAt = null;
      this.names = new Map();
      this.proposals = new Map();
      this.pictures = [];
      this.transcription = null;
      this.working = { format: false, running: false, final: false };
      this.stage = null;
      this.part = null;
      this.summaryFailed = false;
      this.screen = { state: "idle" };
    }
    this.meeting = next;
    this.recording = state.recording;
    for (const segment of state.segments) this.segments.set(segment.id, segment);
    for (const line of state.formatted ?? []) this.masks.set(line.id, line.text);
    if (state.summary) {
      this.summary = state.summary;
      this.summaryAt ??= state.summary.updatedAt * 1000;
    }
    this.marks = state.marks;
    this.notes = state.notes;
    this.setVoices(state.voices);
    this.pictures = state.pictures ?? [];
    if (state.screen) this.screen = state.screen;
    this.changed();
  }

  private setVoices(voices: LiveVoices | undefined): void {
    if (!voices) return;
    this.names = new Map(Object.entries(voices.names));
    this.proposals = new Map(Object.entries(voices.proposals));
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
    this.recording = recording;
    if (recording) this.meeting = recording.id;
    this.changed();
  }

  transcript(event: TranscriptEvent): void {
    if (event.meeting !== this.meeting && this.meeting !== null) return;
    this.meeting ??= event.meeting;
    if (event.kind === "segments") {
      this.adopt(event.segments);
      // A line with the same id replaces the one before it (a speaker that changed).
      for (const segment of event.segments) this.segments.set(segment.id, segment);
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

  summaryEvent(event: SummaryEvent): void {
    if (event.meeting !== this.meeting && this.meeting !== null) return;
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
      if (event.pass !== "format") {
        if (event.state === "working") this.summaryFailed = false;
        else {
          this.stage = null;
          this.part = null;
          this.summaryFailed = event.state === "failed";
        }
      }
    }
    this.changed();
  }

  mark(atMs: number): void {
    this.marks = [...this.marks, atMs];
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
      out.push({ ...segment, text: masked ? this.masks.get(segment.id)! : segment.text, slot: this.slots.get(segment.id), layer: masked ? "formatted" : "final" });
    }
    if (!settled) {
      for (const partial of this.partials.values()) {
        out.push({ id: partial.slot, slot: partial.slot, startMs: partial.sinceMs, endMs: partial.sinceMs + 1, speaker: partial.speaker, text: partial.text, layer: "partial" });
      }
    }
    return out;
  }

  /** The paragraphs of the transcript, with the provisional phrases. */
  get turns(): Turn[] {
    return turnsOf(this.lines());
  }

  /** The paragraphs without provisional text: what a quote or a name may cite. */
  get settledTurns(): Turn[] {
    return turnsOf(this.lines(true));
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
  /** A voice was pressed. Without it the names are not buttons (the floating window, a window that only reads). */
  onVoice?: (turn: Turn, head: HTMLElement) => void;
  pictures?: PictureOptions;
};

type Entry = { kind: "turn"; turn: Turn } | { kind: "picture"; picture: LivePicture };

/** The turns, with each picture before the first turn that began after it was shown. */
function entriesOf(turns: readonly Turn[], pictures: readonly LivePicture[]): Entry[] {
  const later = [...pictures].sort((a, b) => a.atMs - b.atMs || a.id - b.id);
  const entries: Entry[] = [];
  for (const turn of turns) {
    while (later.length > 0 && later[0].atMs <= turn.segments[0].startMs) entries.push({ kind: "picture", picture: later.shift()! });
    entries.push({ kind: "turn", turn });
  }
  for (const picture of later) entries.push({ kind: "picture", picture });
  return entries;
}

/** The name that waits for a yes on a voice that has none: shown at once, marked as pending. */
const pendingName = (speaker: string | null, names: Names, proposals: ReadonlyMap<string, LiveProposal> | undefined): string | undefined =>
  speaker !== null && !names.has(speaker) ? proposals?.get(speaker)?.name : undefined;

/** A voice that has no name yet: the app has a number for it, and the page says "Persona n". */
const unnamed = (speaker: string | null, names: Names): boolean => speaker !== null && speaker !== "you" && /^v\d+$/.test(speaker) && !names.has(speaker);

/** How much of its color a provisional line keeps (the same number is in `meeting-live.css`). */
const PARTIAL_OPACITY = 0.6;

/**
 * Sets the text and the layer of a line in place. The element stays, so the paragraph does not reflow around it and the
 * scroll position stays; a text that changes fades in from a dip of its own opacity (a provisional text that grows only
 * dips a little), and a layer that changes fades through the `opacity` transition of the line. The first text of a line shows at once.
 */
function swapLine(line: HTMLElement, text: string, layer: Layer): void {
  const first = line.dataset.layer === undefined;
  const from = line.dataset.layer;
  line.dataset.layer = layer;
  // A crossfade is on its way: it writes the newest text when the old one is gone.
  const waiting = crossfades.get(line);
  if (waiting) {
    waiting.text = text;
    return;
  }
  if (line.textContent === text) return;
  const base = layer === "partial" ? PARTIAL_OPACITY : 1;
  if (first || still(line)) {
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
  const pressed = new WeakMap<HTMLElement, { turn: Turn; press?: (turn: Turn, head: HTMLElement) => void }>();
  return (all: readonly Turn[], options: TranscriptOptions): void => {
    const turns = options.last === undefined ? all : all.slice(-options.last);
    const entries = options.pictures ? entriesOf(turns, options.pictures.list) : turns.map((turn): Entry => ({ kind: "turn", turn }));
    reconcile(
      container, entries, entry => entry.kind === "turn" ? `t${entry.turn.key}` : `p${entry.picture.id}`,
      entry => {
        if (entry.kind === "picture") {
          const figure = h("figure", { class: "turn-picture" }, h("figcaption", {}), h("button", { type: "button", class: "turn-picture-button" }, h("img", { alt: "", decoding: "async" })));
          return figure;
        }
        const dot = h("span", { class: "turn-dot", "aria-hidden": "true" });
        const name = h("span", { class: "turn-name" });
        // The "?" of a name that waits for a yes: shown only while a proposal stands (`data-proposed` on the head).
        const pending = h("span", { class: "turn-pending", "aria-hidden": "true" }, "?");
        const head = h("div", { class: "turn-head" }, dot, name, pending, h("time", { class: "turn-time" }));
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
          (button as HTMLButtonElement).onclick = () => shown.open(picture);
          element.dataset.picture = String(picture.id);
          element.style.setProperty("--picture-ratio", picture.width > 0 && picture.height > 0 ? `${picture.width} / ${picture.height}` : "16 / 9");
          return;
        }
        const { turn } = entry;
        element.querySelector<HTMLElement>(".turn-dot")!.style.setProperty("--speaker", speakerColor(turn.speaker));
        const name = element.querySelector<HTMLElement>(".turn-name")!;
        const proposed = pendingName(turn.speaker, options.names, options.proposals);
        const label = proposed ?? speakerName(turn.speaker, options.translate, options.names);
        if (name.textContent !== label) name.textContent = label;
        const pendingMark = element.querySelector<HTMLElement>(".turn-pending")!;
        if (pendingMark.dataset.tip !== options.translate("voicePending")) pendingMark.dataset.tip = options.translate("voicePending");
        // A voice that the person can name is a button: it shows dashed until it has a name, with a mark when a name waits.
        const head = element.querySelector<HTMLElement>(".turn-head")!;
        const press = options.onVoice && turn.speaker !== null && turn.speaker !== "you" ? options.onVoice : undefined;
        pressed.set(head, { turn, press });
        const time = clock(turn.startMs / 1000);
        const stamp = element.querySelector<HTMLElement>(".turn-time")!;
        if (stamp.textContent !== time) stamp.textContent = time;
        head.toggleAttribute("data-unnamed", unnamed(turn.speaker, options.names) && proposed === undefined);
        head.toggleAttribute("data-proposed", proposed !== undefined);
        if (press) {
          head.setAttribute("role", "button");
          head.tabIndex = 0;
          head.setAttribute("aria-label", `${proposed ? fill(options.translate("voicePendingName"), { name: proposed }) : label} · ${options.translate("voiceRename")}`);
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
            swapLine(line, text, segment.layer ?? "final");
            // The document of a past meeting finds a cited line by its id.
            line.dataset.segment = String(segment.id);
            line.toggleAttribute("data-marked", options.marked.has(segment.id));
          },
          lines.get(element)!,
        );
      },
      elements,
    );
  };
}

/** The lines that a mark covers: the ones said in the 15 s before it and the 5 s after (`marked` in `summary/prompt.rs`). */
export function markedIds(segments: Iterable<LiveSegment>, marks: readonly number[]): Set<number> {
  const ids = new Set<number>();
  for (const segment of segments) {
    if (marks.some(mark => segment.endMs >= Math.max(0, mark - 15_000) && segment.startMs <= mark + 5_000)) ids.add(segment.id);
  }
  return ids;
}

const SECTIONS = [
  ["decisions", "liveAgreements"],
  ["tasks", "livePending"],
  ["questions", "liveQuestions"],
] as const;

/** The running summary as a document: agreements, pending items, questions. A task shows its owner and date. */
export function summaryDrawer(container: HTMLElement) {
  /** Answers whether it rebuilt the document, so the caller draws the icons of the new nodes. */
  return (summary: LiveSummary | null, translate: (key: Message) => string, note: string): boolean => {
    const sections: HTMLElement[] = [];
    for (const [field, title] of SECTIONS) {
      const items = summary?.[field] ?? [];
      if (items.length === 0) continue;
      sections.push(
        h("section", { class: "summary-section" },
          h("h3", {}, translate(title)),
          h("ul", {}, ...items.map(item => {
            const detail = field === "tasks" ? [item.owner, item.due].filter((part): part is string => !!part).join(" · ") : "";
            return h("li", { class: field === "tasks" ? "summary-task" : undefined }, field === "tasks" ? icon("circle") : false,
              h("span", {}, item.text), detail ? h("span", { class: "summary-detail" }, ` · ${detail}`) : false);
          }))),
      );
    }
    const empty = sections.length === 0;
    const next = empty ? [h("p", { class: "live-empty" }, note)] : sections;
    // Rebuilt only when the text changes: a summary changes every few minutes, not every second.
    const signature = JSON.stringify([empty, note, summary?.decisions, summary?.tasks, summary?.questions]);
    if (container.dataset.signature === signature) return false;
    container.dataset.signature = signature;
    container.replaceChildren(...next);
    return true;
  };
}

// --- Progress of "Actualizar resumen" ----------------------------------------------------------------------------------

/** How far a stage is inside one call to the engine, as a share of that call. A stage is said when the work reaches it. */
const STAGE_SHARE: Record<SummaryStage["stage"], number> = { sending: 0.1, waiting: 0.45, checking: 0.85, part: 0.1, merging: 0.1 };

/** The share of the whole pass that is done, from the stage that the work last said. */
export function progressOf(stage: SummaryStage): number {
  const share = STAGE_SHARE[stage.stage];
  if (stage.part === null || stage.of === null) return share;
  // A long meeting: one call for each part, and one to join them.
  return Math.min(1, (stage.part - 1 + share) / (stage.of + 1));
}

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
 * The progress of the summary: a bar with the stage in words while a pass works, and the failure with a retry when it
 * did not. It opens and closes as a `.collapse` and keeps its last words while it closes. Both live views use it.
 */
export function progressDrawer(translate: (key: Message) => string, retry: () => void) {
  const words = h("span", { class: "live-progress-words", role: "status" });
  const fillBar = h("span", { class: "live-progress-fill" });
  const bar = h("span", { class: "live-progress-bar", role: "progressbar", "aria-valuemin": "0", "aria-valuemax": "100" }, fillBar);
  const again = h("button", { type: "button", class: "access-action outline live-progress-retry" }, icon("rotate-ccw"), h("span", {}, translate("liveRetry")));
  again.addEventListener("click", retry);
  const box = collapse(h("div", { class: "live-progress" }, words, bar, again));
  let last = "";
  let lastValue = 5;
  return {
    root: box.root,
    draw(model: LiveModel, active: boolean): void {
      const failed = model.summaryFailed && !active;
      const stage = active ? model.stage : null;
      box.set(active || failed);
      box.root.dataset.failed = String(failed);
      again.hidden = !failed;
      bar.hidden = failed;
      // The words stay while the box closes, so it does not empty before it is gone.
      if (failed) last = translate("liveSummaryFailed");
      else if (stage) last = stageWords(stage, translate);
      else if (active) last = translate("liveStageSending");
      setText(words, last);
      // The bar keeps its last place while the box closes.
      const value = stage ? Math.round(progressOf(stage) * 100) : failed ? 0 : active ? 5 : lastValue;
      lastValue = value;
      bar.setAttribute("aria-valuenow", String(value));
      bar.setAttribute("aria-label", last);
      fillBar.style.setProperty("--progress", `${value}%`);
    },
  };
}

// --- What the screen watcher does ---------------------------------------------------------------------------------------

const PROGRAM_NAMES = { zoom: "Zoom", meet: "Meet", teams: "Teams" } as const;

/** The names of the programs that the recorder knows (`KNOWN` in src-tauri/src/meetings/detect.rs), by their key. */
const APP_NAMES: Record<string, string> = {
  zoom: "Zoom", teams: "Teams", meet: "Google Meet", webex: "Webex", slack: "Slack", discord: "Discord", facetime: "FaceTime", skype: "Skype",
  chrome: "Chrome", safari: "Safari", firefox: "Firefox", edge: "Edge", brave: "Brave", arc: "Arc", opera: "Opera", vivaldi: "Vivaldi",
};

/** The program a recording follows, as a person says it ("Zoom"), or `undefined` for the audio of the whole device. */
export const appName = (app: string | null | undefined): string | undefined => (app ? APP_NAMES[app] : undefined);

/** The name a view gives a meeting: its own title, or "Reunión de Zoom" while the title is still the recorder's (program and time). */
export function meetingTitle(item: { title: string; titleAuto?: boolean; app: string | null }, translate: (key: Message) => string): string {
  if (!item.titleAuto) return item.title || translate("docTitlePlaceholder");
  const app = item.app ? APP_NAMES[item.app] : undefined;
  return app ? fill(translate("meetingOfApp"), { app }) : translate("meetingUntitled");
}

/** The status line of the shared screens and names: why something is read, or why nothing is. Names of programs only. */
export function screenWords(screen: LiveScreen, translate: (key: Message) => string): string {
  switch (screen.state) {
    case "following": return screen.app ? fill(translate("liveScreenFollowing"), { app: PROGRAM_NAMES[screen.app] }) : translate("liveScreenFollowingOther");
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
 * The toggle of the transcript header that swaps the formatted text for the original one. It stays in its place and
 * fades in once some line was formatted (`data-shown`), so the header never moves. Both live views use it.
 */
export function originalToggle(model: LiveModel, translate: (key: Message) => string) {
  const root = h("button", { type: "button", class: "live-original", "aria-pressed": "false", "data-shown": "false", inert: true }, h("span", {}, translate("liveOriginal")));
  root.dataset.tip = translate("liveOriginalTip");
  root.addEventListener("click", () => {
    model.showOriginal = !model.showOriginal;
  });
  return {
    root,
    draw(): void {
      const shown = model.formatted;
      root.dataset.shown = String(shown);
      root.inert = !shown;
      root.setAttribute("aria-pressed", String(model.showOriginal));
      setText(root.querySelector("span")!, translate("liveOriginal"));
      root.dataset.tip = translate("liveOriginalTip");
    },
  };
}
