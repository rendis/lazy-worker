/**
 * How the live views reach the app: the real one sends requests through `dispatch` and listens for the events of the
 * recording, and the preview plays a sample meeting in the browser. Like `meeting-live.ts`, it keeps no web storage.
 */
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { FloatingMode, FloatingSize, LiveRecording, LiveState, SummaryEvent, TranscriptEvent, WindowState } from "./meeting-live";
import { sampleSegments, sampleSummary } from "./meeting-sample";

export type Handlers = {
  transcript(event: TranscriptEvent): void;
  summary(event: SummaryEvent): void;
  window(state: WindowState): void;
};

export type Bridge = {
  /** The recording, its lines and summary so far, the marks, and the notes. */
  live(): Promise<LiveState>;
  /** Only the recording: the page reads it every few seconds. */
  recording(): Promise<LiveRecording | null>;
  /** Listens for the events of the recording. The answer stops listening. */
  subscribe(handlers: Handlers): Promise<() => void>;
  mark(): Promise<void>;
  pause(paused: boolean): Promise<void>;
  stop(): Promise<void>;
  refreshSummary(id: string): Promise<void>;
  /** "Abrir": the panel comes forward on this meeting. */
  openInApp(id: string): Promise<void>;
  hide(): Promise<void>;
  show(): Promise<void>;
  setWindow(change: { mode?: FloatingMode; size?: FloatingSize }): Promise<WindowState>;
  /** Saves the notes of the meeting in the vault. */
  saveNotes(id: string, notes: string): Promise<void>;
  /** Tells the app that the page has painted, so the window shows. */
  ready(): Promise<void>;
  /** Starts moving the window with the pointer. */
  drag(): Promise<void>;
};

const call = <T>(command: string, args?: object): Promise<T> => invoke<T>("dispatch", { request: { command, args } });

function nativeBridge(): Bridge {
  return {
    live: () => call("getMeetingLive"),
    recording: async () => (await call<{ recording: LiveRecording | null }>("getMeetingsState")).recording,
    async subscribe(handlers) {
      const stops = await Promise.all([
        listen<TranscriptEvent>("meeting-transcript", event => handlers.transcript(event.payload)),
        listen<SummaryEvent>("meeting-summary", event => handlers.summary(event.payload)),
        listen<WindowState>("meeting-window", event => handlers.window(event.payload)),
      ]);
      return () => stops.forEach(stop => stop());
    },
    mark: () => call("markMeetingMoment"),
    pause: paused => call("pauseMeetingRecording", { paused }),
    stop: () => call("stopMeetingRecording"),
    refreshSummary: id => call("updateMeetingSummary", { id }),
    openInApp: id => call("openMeetingInApp", { id }),
    hide: () => call("hideMeetingWindow"),
    show: () => call("showMeetingWindow"),
    setWindow: change => call("setMeetingWindow", change),
    saveNotes: (id, notes) => call("updateMeeting", { id, change: { notes } }),
    ready: () => call("windowReady"),
    drag: () => getCurrentWindow().startDragging(),
  };
}

/** What the preview needs from the page that hosts it. */
export type PreviewOptions = {
  /** The recording of the sample, or `null` once it stopped. The panel passes the state that its own preview keeps. */
  recording?: () => Promise<LiveRecording | null>;
  /** The window state to start from (`?mode=` and `?size=` of the floating page). */
  window?: Partial<WindowState>;
  /** A text added to every sample line, for the leak check (`scripts/check-meeting-leak.mjs`) to look for. */
  marker?: string;
};

/** Plays the sample meeting from the moment this was made, so the views show text arriving as it does in a call. */
function previewBridge(options: PreviewOptions): Bridge {
  const started = Date.now();
  let frame: WindowState = { look: "glass", size: "expanded", mode: "both", ...options.window };
  let paused: number | null = null;
  let pausedBefore = 0;
  let ended = false;
  const marks: number[] = [];
  const seconds = () => ((paused ?? Date.now()) - started - pausedBefore) / 1000;
  const meeting = "0000000000000001";
  const recording = async (): Promise<LiveRecording | null> => {
    if (options.recording) {
      const outside = await options.recording();
      if (!outside) return null;
      return { ...outside, id: meeting, paused: paused !== null };
    }
    return ended ? null : { id: meeting, seconds: Math.floor(seconds()), paused: paused !== null, warning: null };
  };
  const sent = new Set<number>();
  let summarySent = 0;
  const timers: ReturnType<typeof setInterval>[] = [];
  return {
    async live() {
      const current = await recording();
      const lines = sampleSegments(seconds(), options.marker);
      lines.forEach(line => sent.add(line.id));
      return { recording: current, window: frame, segments: lines, summary: sampleSummary(seconds()), marks: [...marks], notes: "" };
    },
    recording,
    async subscribe(handlers) {
      timers.push(globalThis.setInterval(() => {
        const fresh = sampleSegments(seconds(), options.marker).filter(line => !sent.has(line.id));
        if (fresh.length > 0 && paused === null) {
          fresh.forEach(line => sent.add(line.id));
          handlers.transcript({ kind: "segments", meeting, segments: fresh });
        }
        const summary = sampleSummary(seconds());
        const size = (summary?.decisions.length ?? 0) + (summary?.tasks.length ?? 0) + (summary?.questions.length ?? 0);
        if (summary && size !== summarySent) {
          summarySent = size;
          handlers.summary({ kind: "summary", meeting, summary });
        }
      }, 700));
      handlers.transcript({ kind: "state", meeting, state: "ready" });
      return () => timers.splice(0).forEach(timer => globalThis.clearInterval(timer));
    },
    async mark() {
      marks.push(Math.round(seconds() * 1000));
    },
    async pause(next) {
      if (next && paused === null) paused = Date.now();
      if (!next && paused !== null) {
        pausedBefore += Date.now() - paused;
        paused = null;
      }
    },
    async stop() {
      ended = true;
    },
    async refreshSummary() {},
    async openInApp() {},
    async hide() {},
    async show() {},
    async setWindow(change) {
      frame = { ...frame, ...change };
      return frame;
    },
    async saveNotes() {},
    async ready() {},
    async drag() {},
  };
}

export const nativeApp = isTauri();

/** The bridge of this page: the app's when there is one, and the sample in a browser. */
export function createBridge(options: PreviewOptions = {}): Bridge {
  return nativeApp ? nativeBridge() : previewBridge(options);
}
