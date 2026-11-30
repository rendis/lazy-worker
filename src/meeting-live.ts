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
import { paragraphsOf, type Paragraph } from "./transcript-paragraphs";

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
/** A name that the meeting window showed for a voice, and how often: the question that the person answers. */
export type LiveProposal = { name: string; votes: number; of: number; program: string };
/** The names of the voices of a meeting, the voices that took their name from an earlier meeting, and the open proposals. */
export type LiveVoices = { names: Record<string, string>; known: string[]; proposals: Record<string, LiveProposal> };
/** A picture of a shared screen: when it was shown, in milliseconds on the meeting clock. The view loads it by its id. */
export type LivePicture = { id: number; atMs: number; mime: string; width: number; height: number };
export type LiveRecording = { id: string; seconds: number; paused: boolean; warning: string | null; app?: string | null; browser?: boolean; input?: string | null };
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
  voices: LiveVoices;
  pictures: LivePicture[];
};
export type TranscriptState = "loading" | "ready" | "behind" | "unavailable" | "done";
export type TranscriptEvent =
  | { kind: "segments"; meeting: string; segments: LiveSegment[] }
  | { kind: "state"; meeting: string; state: TranscriptState };
export type VoicesEvent = { kind: "voices"; meeting: string; voices: LiveVoices };
export type PictureEvent = { kind: "picture"; meeting: string; picture: LivePicture };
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

/** A paragraph: consecutive lines of one speaker with no long pause (`transcript-paragraphs.ts`). Its key is the id of its first line. */
export type Turn = Paragraph<LiveSegment>;

export function turnsOf(segments: Iterable<LiveSegment>): Turn[] {
  return paragraphsOf(segments);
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
  /** The names that the meeting window showed, which wait for a yes. */
  proposals: ReadonlyMap<string, LiveProposal> = new Map();
  pictures: LivePicture[] = [];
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
      this.names = new Map();
      this.proposals = new Map();
      this.pictures = [];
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
    this.setVoices(state.voices);
    this.pictures = state.pictures ?? [];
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
    if (!this.pictures.some(known => known.id === event.picture.id)) this.pictures = [...this.pictures, event.picture];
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

/** A voice that has no name yet: the app has a number for it, and the page says "Persona n". */
const unnamed = (speaker: string | null, names: Names): boolean => speaker !== null && speaker !== "you" && /^v\d+$/.test(speaker) && !names.has(speaker);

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
        const head = h("div", { class: "turn-head" }, dot, name, h("time", { class: "turn-time" }));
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
        const label = speakerName(turn.speaker, options.translate, options.names);
        if (name.textContent !== label) name.textContent = label;
        // A voice that the person can name is a button: it shows dashed until it has a name, with a mark when a name waits.
        const head = element.querySelector<HTMLElement>(".turn-head")!;
        const press = options.onVoice && turn.speaker !== null && turn.speaker !== "you" ? options.onVoice : undefined;
        pressed.set(head, { turn, press });
        const time = clock(turn.startMs / 1000);
        const stamp = element.querySelector<HTMLElement>(".turn-time")!;
        if (stamp.textContent !== time) stamp.textContent = time;
        head.toggleAttribute("data-unnamed", unnamed(turn.speaker, options.names));
        head.toggleAttribute("data-proposed", turn.speaker !== null && !!options.proposals?.has(turn.speaker) && !options.names.has(turn.speaker));
        if (press) {
          head.setAttribute("role", "button");
          head.tabIndex = 0;
          head.setAttribute("aria-label", `${label} · ${options.translate("voiceRename")}`);
        } else {
          head.removeAttribute("role");
          head.removeAttribute("tabindex");
          head.removeAttribute("aria-label");
        }
        // The lines of a paragraph are inline spans, so a new line appends to the open paragraph and a formatted one
        // replaces its raw one in place. Each keeps its id for the markers, the quotes and the jumps.
        reconcile(
          element.querySelector<HTMLElement>(".turn-text")!, turn.segments.map((segment, index) => ({ segment, text: turn.texts[index] })), item => String(item.segment.id),
          () => h("span", { class: "turn-line" }),
          (line, { segment, text }) => {
            if (line.textContent !== text) line.textContent = text;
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
