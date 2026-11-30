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
import { fill, h, icon } from "./dom";

/** A line of the transcript, as `meetings::vault::Segment` sends it. A new event with the same id replaces it. */
export type LiveSegment = { id: number; startMs: number; endMs: number; speaker: string | null; text: string };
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
export type LiveRecording = { id: string; seconds: number; paused: boolean; warning: string | null };
export type FloatingMode = "text" | "summary" | "both";
export type FloatingSize = "expanded" | "compact" | "minimal";
/** What the page knows about its own window: the material that the system gave it, the size, and the mode. */
export type WindowState = { look: "glass" | "blur" | "plain" | null; size: FloatingSize; mode: FloatingMode };
/** What a live view opens with (`meetings::floating::live`). */
export type LiveState = {
  recording: LiveRecording | null;
  window: WindowState;
  segments: LiveSegment[];
  summary: LiveSummary | null;
  marks: number[];
  notes: string;
};
export type TranscriptState = "loading" | "ready" | "behind" | "unavailable" | "done";
export type TranscriptEvent =
  | { kind: "segments"; meeting: string; segments: LiveSegment[] }
  | { kind: "state"; meeting: string; state: TranscriptState };
export type SummaryEvent =
  | { kind: "state"; meeting: string; pass: "format" | "running" | "final"; state: "working" | "done" | "failed"; code: string | null }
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

/** A run of consecutive lines of one speaker. Its key is the id of its first line. */
export type Turn = { key: number; speaker: string | null; segments: LiveSegment[] };

export function turnsOf(segments: Iterable<LiveSegment>): Turn[] {
  const ordered = [...segments].sort((a, b) => a.startMs - b.startMs || a.id - b.id);
  const turns: Turn[] = [];
  for (const segment of ordered) {
    const last = turns[turns.length - 1];
    if (last && last.speaker === segment.speaker) last.segments.push(segment);
    else turns.push({ key: segment.id, speaker: segment.speaker, segments: [segment] });
  }
  return turns;
}

export type Pass = { format: boolean; running: boolean; final: boolean };

/** Everything a live view shows, merged from the first read and the events. `changed` runs after each change. */
export class LiveModel {
  meeting: string | null = null;
  recording: LiveRecording | null = null;
  segments = new Map<number, LiveSegment>();
  summary: LiveSummary | null = null;
  marks: number[] = [];
  notes = "";
  names: Names = new Map();
  /** The state of the transcription (`loading`, `behind`, ...) that the view says in words. */
  transcription: TranscriptState | null = null;
  /** The summary passes that work now. */
  working: Pass = { format: false, running: false, final: false };
  /** When the running summary last arrived, in milliseconds on this page's clock. */
  summaryAt: number | null = null;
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
      this.summary = null;
      this.summaryAt = null;
      this.transcription = null;
      this.working = { format: false, running: false, final: false };
    }
    this.meeting = next;
    this.recording = state.recording;
    for (const segment of state.segments) this.segments.set(segment.id, segment);
    if (state.summary) {
      this.summary = state.summary;
      this.summaryAt ??= state.summary.updatedAt * 1000;
    }
    this.marks = state.marks;
    this.notes = state.notes;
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
      // A line with the same id replaces the raw one (the formatting writes it again).
      for (const segment of event.segments) this.segments.set(segment.id, segment);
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
    } else {
      this.working = { ...this.working, [event.pass]: event.state === "working" };
    }
    this.changed();
  }

  mark(atMs: number): void {
    this.marks = [...this.marks, atMs];
    this.changed();
  }

  get turns(): Turn[] {
    return turnsOf(this.segments.values());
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

export type TranscriptOptions = { translate: (key: Message) => string; names: Names; marked: ReadonlySet<number>; last?: number };

/** The transcript as turns: the speaker on its own line, a colored dot and the name, the words below. */
export function transcriptDrawer(container: HTMLElement) {
  const turns = new Map<string, HTMLElement>();
  /** The elements of the lines of each turn, so a formatted line replaces its raw one in place. */
  const lines = new WeakMap<HTMLElement, Map<string, HTMLElement>>();
  return (all: readonly Turn[], options: TranscriptOptions): void => {
    const shown = options.last === undefined ? all : all.slice(-options.last);
    reconcile(
      container, shown, turn => String(turn.key),
      turn => {
        const dot = h("span", { class: "turn-dot", "aria-hidden": "true" });
        const name = h("span", { class: "turn-name" });
        const element = h("div", { class: "turn" }, h("div", { class: "turn-head" }, dot, name), h("div", { class: "turn-text" }));
        element.dataset.turn = String(turn.key);
        lines.set(element, new Map());
        return element;
      },
      (element, turn) => {
        element.querySelector<HTMLElement>(".turn-dot")!.style.setProperty("--speaker", speakerColor(turn.speaker));
        const name = element.querySelector<HTMLElement>(".turn-name")!;
        const label = speakerName(turn.speaker, options.translate, options.names);
        if (name.textContent !== label) name.textContent = label;
        reconcile(
          element.querySelector<HTMLElement>(".turn-text")!, turn.segments, segment => String(segment.id),
          () => h("p", { class: "turn-line" }),
          (line, segment) => {
            if (line.textContent !== segment.text) line.textContent = segment.text;
            // The document of a past meeting finds a cited line by its id.
            line.dataset.segment = String(segment.id);
            line.toggleAttribute("data-marked", options.marked.has(segment.id));
          },
          lines.get(element)!,
        );
      },
      turns,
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
