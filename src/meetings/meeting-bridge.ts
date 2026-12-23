/**
 * How the live views reach the app: the real one sends requests through `dispatch` and listens for the events of the
 * recording, and the preview plays a sample meeting in the browser. Like `meeting-live.ts`, it keeps no web storage.
 */
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { FloatingSize, Level, LiveSegment, LiveRecording, LiveScreen, NoPictures, LiveVoices, LiveState, PictureEvent, SummaryEvent, TranscriptEvent, VoicesEvent, WindowState } from "./meeting-live";
import type { MeetingsState } from "../bridge/desktop-types";
import { readySpeech } from "../bridge/meeting-asr";
import { SPEECH_MODELS, type SpeechEngine } from "./speech-model";
import type { MenuAction, MenuBridge } from "./float-menu";
import { sampleFormatted, sampleVoices, samplePartial, sampleSegments, sampleSummary } from "../bridge/meeting-sample";

export type Handlers = {
  transcript(event: TranscriptEvent): void;
  summary(event: SummaryEvent): void;
  window(state: WindowState): void;
  /** The names of the voices changed. Optional: a view that does not show names leaves it out. */
  voices?(event: VoicesEvent): void;
  /** A picture of a shared screen was kept. */
  picture?(event: PictureEvent): void;
  /** How loud each channel is now, about ten times a second. */
  level?(level: Level): void;
};

export type Bridge = {
  /** The recording, its lines and summary so far, the marks, and the notes. */
  live(): Promise<LiveState>;
  /** Only the recording: the page reads it every few seconds. */
  recording(): Promise<LiveRecording | null>;
  /** The recording and the ones that wait while another call is recorded, the last one left first. */
  current(): Promise<{ recording: LiveRecording | null; held: LiveRecording[] }>;
  /** Goes back to a recording that waits; the one that runs waits instead. */
  resume(id: string): Promise<void>;
  /** Listens for the events of the recording. The answer stops listening. */
  subscribe(handlers: Handlers): Promise<() => void>;
  /** A line marked as important, or no longer: the summary covers every marked line. */
  markLine(id: string, segment: number, marked: boolean): Promise<void>;
  pause(paused: boolean): Promise<void>;
  stop(): Promise<void>;
  refreshSummary(id: string): Promise<void>;
  /** "Abrir": the panel comes forward on this meeting. */
  openInApp(id: string): Promise<void>;
  hide(): Promise<void>;
  show(): Promise<void>;
  /** Opens System Settings where the person allows Lazy Worker to record system audio. */
  openAudioSettings(): Promise<void>;
  /** Opens System Settings at the microphone or the screen recording permission (two fixed places). */
  openPrivacy(permission: "microphone" | "screenRecording"): Promise<void>;
  /** Gives the meeting this title: the person accepted or typed it. */
  setTitle(id: string, title: string): Promise<void>;
  editNotes(editing: boolean): Promise<void>;
  saveNotes(id: string, base: string, notes: string): Promise<void>;
  /** The glass of the panel, in percent: the app keeps it for the next recording. */
  setOpacity(opacity: number): Promise<void>;
  /** A size of the floating panel. */
  setWindow(change: { size?: FloatingSize }): Promise<WindowState>;
  /** Corrects the text while the meeting runs, or only when it ends. */
  setLiveFormat(on: boolean): Promise<void>;
  /** Changes the speech model of the recording that runs; the audio goes on while the other one loads. */
  setSpeechModel(engine: SpeechEngine): Promise<void>;
  /** The speech models that are on this device. */
  speechModels(): Promise<SpeechEngine[]>;
  /** "Yes" to the name that waits for a voice, or "No" (it is not proposed again). */
  answerName(meeting: string, voice: string, name: string | null): Promise<LiveVoices>;
  /** Tells the app that the page has painted, so the window shows. */
  ready(): Promise<void>;
  /** Starts moving the window with the pointer. */
  drag(): Promise<void>;
  /** The ⋯ menu in a window of its own, in the app. A browser preview has none and shows it in the page. */
  menu?: MenuBridge;
};

const call = <T>(command: string, args?: object): Promise<T> => invoke<T>("dispatch", { request: { command, args } });

/** The menu window of the panel (`floating/menu.rs`): it opens at the button, shows what the panel sends, and hands each choice back. */
const menuBridge: MenuBridge = {
  open: (anchor, state) => call("openFloatingMenu", { anchor, state }),
  update: state => call("updateFloatingMenu", { state }),
  close: () => call("closeFloatingMenu", { escape: false }),
  async listen(handlers) {
    const stops = await Promise.all([
      listen<MenuAction>("meeting-menu-action", event => handlers.action(event.payload)),
      listen<{ escape: boolean }>("meeting-menu-closed", event => handlers.closed(event.payload.escape)),
    ]);
    return () => stops.forEach(stop => stop());
  },
};

function nativeBridge(): Bridge {
  return {
    live: () => call("getMeetingLive"),
    saveNotes: (id, base, notes) => call("saveFloatingNotes", { id, base, notes }),
    recording: async () => (await call<{ recording: LiveRecording | null }>("getMeetingsState")).recording,
    current: () => call("getMeetingsState"),
    resume: id => call("resumeMeetingRecording", { id }),
    async subscribe(handlers) {
      const stops = await Promise.all([
        listen<TranscriptEvent>("meeting-transcript", event => handlers.transcript(event.payload)),
        listen<SummaryEvent>("meeting-summary", event => handlers.summary(event.payload)),
        listen<WindowState>("meeting-window", event => handlers.window(event.payload)),
        listen<VoicesEvent>("meeting-voices", event => handlers.voices?.(event.payload)),
        listen<PictureEvent>("meeting-picture", event => handlers.picture?.(event.payload)),
        listen<Level>("meeting-level", event => handlers.level?.(event.payload)),
      ]);
      return () => stops.forEach(stop => stop());
    },
    markLine: (id, segment, marked) => call("updateMeeting", { id, change: { mark: { segment, marked } } }),
    pause: paused => call("pauseMeetingRecording", { paused }),
    stop: () => call("stopMeetingRecording"),
    refreshSummary: id => call("updateMeetingSummary", { id }),
    openInApp: id => call("openMeetingInApp", { id }),
    hide: () => call("hideMeetingWindow"),
    show: () => call("showMeetingWindow"),
    openAudioSettings: () => call("openMeetingAudioSettings"),
    openPrivacy: permission => call("openMeetingPrivacySettings", { permission }),
    setTitle: (id, title) => call("updateMeeting", { id, change: { title } }),
    editNotes: editing => call("editFloatingNotes", { editing }),
    setOpacity: opacity => call("setFloatingOpacity", { opacity }),
    setWindow: change => call("setMeetingWindow", change),
    setLiveFormat: on => call("setMeetingLiveFormat", { on }),
    setSpeechModel: engine => call("setMeetingSpeechModel", { engine }),
    speechModels: () => readySpeechModels(),
    answerName: (meeting, voice, name) => name === null ? call("rejectMeetingName", { meeting, voice }) : call("nameMeetingSpeaker", { meeting, voice, name }),
    ready: () => call("windowReady"),
    drag: () => getCurrentWindow().startDragging(),
    menu: menuBridge,
  };
}

/** The speech models that are downloaded: the menu offers only these. */
async function readySpeechModels(): Promise<SpeechEngine[]> {
  return readySpeech(await call<MeetingsState>("getMeetingsState"));
}

/** What the preview needs from the page that hosts it. */
export type PreviewOptions = {
  /** Enter the sample with speech and a first summary already visible. */
  demo?: boolean;
  /** The recording of the sample, or `null` once it stopped. The panel passes the state that its own preview keeps. */
  recording?: () => Promise<LiveRecording | null>;
  readNotes?: (id: string) => Promise<string>;
  writeTitle?: (id: string, title: string) => Promise<void>;
  pause?: (paused: boolean) => Promise<void>;
  /** The window state to start from (`?size=` of the floating page). */
  window?: Partial<WindowState>;
  /** A text added to every sample line, for the leak check (`scripts/check-meeting-leak.mjs`) to look for. */
  marker?: string;
};

/** Plays the sample meeting from the moment this was made, so the views show text arriving as it does in a call. */
function previewBridge(options: PreviewOptions): Bridge {
  // `?at=24` starts the sample 24 s into the meeting.
  const started = Date.now() - (Number(new URLSearchParams(location.search).get("at")) * 1000 || (options.demo ? 12000 : 0));
  // `?screen=denied|searching|off` plays the state of the screen watcher, `?summary=fail` a summary that fails, and `?warning=` a warning key.
  const query = new URLSearchParams(location.search);
  let sampleNotes: string | undefined;
  let frame: WindowState = { look: "glass", size: "expanded", opacity: 40, ...options.window };
  let liveFormat = query.has("fix");
  const pass = query.get("pass");
  // `?speech=chunks`: provisional text over whole chunks, replaced by their final lines (see `meeting-sample.ts`).
  const chunked = query.get("speech") === "chunks";
  let speech: SpeechEngine = "whisper";
  // `?paused` starts the sample paused.
  let paused: number | null = query.has("paused") ? Date.now() : null;
  let pausedBefore = 0;
  let ended = false;
  let outsidePaused = false;
  let outsideSeconds = 0;
  const marked = new Set<number>();
  const seconds = () => ((paused ?? Date.now()) - started - pausedBefore) / 1000;
  let meeting = "0000000000000001";
  // `?held` plays a call answered during another meeting, which waits; `?held=2` leaves two of them waiting.
  const waiting = (id: string, title: string, seconds: number, app: string): LiveRecording => ({ id, title, seconds, app, paused: true, held: true, warning: null });
  let held = query.has("held") ? [waiting("0000000000000002", "Daily Norte", 754, "teams"), ...(query.get("held") === "2" ? [waiting("0000000000000003", "Plan de enero con diseño y ventas", 1890, "zoom")] : [])] : [];
  const recording = async (): Promise<LiveRecording | null> => {
    const outside = await options.recording?.();
    if (options.recording) {
      outsidePaused = outside?.paused ?? true;
      outsideSeconds = outside?.seconds ?? 0;
      if (!outside) return null;
    }
    if (outside && outside.id !== meeting) {
      transcription = null;
      meeting = outside.id;
      titleSettled = false;
      ownTitle = null;
      partialText = "";
      summarySent = 0;
      slideSent = false;
      sent.clear();
      sentFormatted.clear();
      marked.clear();
    }
    // The summary proposes a title after 20 s of the sample, until the person accepts it.
    const suggestedTitle = !options.demo && (outside?.seconds ?? seconds()) >= 20 && !titleSettled && !outside?.title ? "Plan de lanzamiento de enero" : null;
    if (outside) return { ...outside, suggestedTitle: outside.suggestedTitle ?? suggestedTitle, title: outside.title ?? null, warning: outside.warning ?? query.get("warning") };
    const interrupted = query.has("interrupted");
    const partial = interrupted || query.has("partial");
    return ended ? null : {
      id: meeting, seconds: Math.floor(seconds()), paused: paused !== null, warning: query.get("warning"), suggestedTitle, title: ownTitle, app: "teams",
      // `?pauses` plays a wait of six minutes after the second line.
      pauses: query.has("pauses") ? [{ startMs: 6000, endMs: 366_000 }] : [], speechModel: SPEECH_MODELS[speech],
      transcriptionInterrupted: interrupted, partial, firstLossMs: partial ? 0 : null,
    };
  };
  // `?chips` plays the three states of a name: Carlos is named, Laura waits for a yes, and Pedro is still being identified.
  const sampleNamed: Record<string, string> = query.has("chips") ? { v1: "Carlos Vega" } : {};
  const rejected = new Set<string>();
  const guess = (lines: LiveSegment[]): LiveSegment[] => query.has("chips") ? lines.map(line => line.speaker === "v3" ? { ...line, tentative: true } : line) : lines;
  const voicesNow = (named: boolean): LiveVoices => {
    const base = query.has("chips") ? { names: {}, proposals: { v2: { name: "Laura Méndez", votes: 7, of: 8, program: "zoom" as const } }, known: [], merged: {} } : sampleVoices(named, true);
    const proposals = Object.fromEntries(Object.entries(base.proposals).filter(([voice]) => !rejected.has(voice) && !sampleNamed[voice]));
    return { ...base, names: { ...base.names, ...sampleNamed }, proposals };
  };
  const sent = new Set<number>();
  const sentFormatted = new Set<number>();
  let partialText = "";
  let summarySent = 0;
  let sink: Parameters<Bridge["subscribe"]>[0] | undefined;
  const screenState = query.get("screen");
  const screen: LiveScreen = screenState === "denied" || screenState === "searching" || screenState === "off" ? { state: screenState } : { state: "following", app: "teams", why: query.get("why") as NoPictures | null };
  let titleSettled = false;
  /** The title that was accepted: the app reads it from the vault, so it outlives a reload of the view. */
  let ownTitle: string | null = query.has("held") ? "Llamada con Carlos" : null;
  /** Someone shares a slide at 12 s of the sample. */
  const slide = { id: 1, atMs: 12_000, mime: "image/webp", width: 640, height: 360 };
  let slideSent = false;
  let transcription: "ready" | "unavailable" | null = null;
  const timers: ReturnType<typeof setInterval>[] = [];
  return {
    async live() {
      const current = await recording();
      const time = current?.seconds ?? 0;
      const resume = current?.sample?.resumeMs ?? 0;
      const lines = current?.warning === "meetingIncomplete" ? [] : guess(sampleSegments(time, options.marker, chunked).filter(line => line.startMs >= resume));
      lines.forEach(line => sent.add(line.id));
      const formatted = sampleFormatted(time, options.marker, chunked).filter(line => lines.some(s => s.id === line.id));
      formatted.forEach(line => sentFormatted.add(line.id));
      // The browser's main window can leave the call and return after confirming or merging voices.
      const voices: LiveVoices = current?.sample?.voices ?? voicesNow(!!options.demo || query.has("names"));
      const watching = !current?.sample || current.sample.screens || current.sample.names;
      return {
        recording: current, window: frame, liveFormat, segments: lines, formatted, summary: current?.partial ? null : sampleSummary(time),
        // `?pass=work|fix|queue|fail` shows a state of the summary work without an engine.
        summaryStatus: pass ? { format: pass === "fix", running: pass === "work", final: false, queued: pass === "queue", failed: pass === "fail" ? "meetingsSummaryFailed" : null, formatFailed: null } : undefined,
        marks: [], marked: [...marked], notes: sampleNotes ?? (current && options.readNotes ? await options.readNotes(current.id).catch(() => "") : ""), voices,
        pictures: current?.sample?.screens !== false && time >= 14 ? (slideSent = true, [slide]) : [],
        screen: watching ? screen : { state: "off" },
      };
    },
    recording,
    async current() {
      return { recording: await recording(), held: options.recording ? [] : held };
    },
    async resume(id) {
      const back = held.find(other => other.id === id);
      if (!back) return;
      held = [waiting(meeting, ownTitle ?? "", Math.floor(seconds()), "teams"), ...held.filter(other => other !== back)];
      meeting = back.id;
      ownTitle = back.title ?? null;
    },
    async subscribe(handlers) {
      sink = handlers;
      // `?pass=work` also says where the pass is, so the share of the button can be seen.
      if (pass === "work") handlers.summary({ kind: "stage", meeting, pass: "running", stage: "waiting", part: null, of: null });
      timers.push(globalThis.setInterval(async () => {
        const current = await recording();
        if (!current) return;
        const { seconds: time, paused } = current;
        const next = current.transcriptionInterrupted || current.warning === "meetingIncomplete" ? "unavailable" : "ready";
        if (next !== transcription) {
          transcription = next;
          handlers.transcript({ kind: "state", meeting, state: next });
        }
        if (next === "unavailable") {
          sampleSegments(time, options.marker, chunked).forEach(line => sent.add(line.id));
          sampleFormatted(time, options.marker, chunked).forEach(line => sentFormatted.add(line.id));
          return;
        }
        const resume = current.sample?.resumeMs ?? 0;
        const valid = sampleSegments(time, options.marker, chunked).filter(line => line.startMs >= resume);
        const fresh = guess(valid.filter(line => !sent.has(line.id)));
        if (fresh.length > 0 && !paused) {
          fresh.forEach(line => sent.add(line.id));
          handlers.transcript({ kind: "segments", meeting, segments: fresh });
        }
        // The formatting comes later, apart from the lines, and a view shows it in place.
        const masks = sampleFormatted(time, options.marker, chunked).filter(line => valid.some(s => s.id === line.id) && !sentFormatted.has(line.id));
        if (masks.length > 0 && !paused) {
          masks.forEach(line => sentFormatted.add(line.id));
          handlers.transcript({ kind: "formatted", meeting, lines: masks });
        }
        // The phrase that is being said shows as provisional text, and the final line takes its place.
        const candidate = !paused ? samplePartial(time, options.marker, chunked) : null;
        const partial = candidate && candidate.sinceMs >= resume ? candidate : null;
        const text = partial?.text ?? "";
        if (text !== partialText) {
          partialText = text;
          handlers.transcript({ kind: "partial", meeting, channel: partial?.channel ?? "others", speaker: partial?.speaker ?? null, text, sinceMs: partial?.sinceMs ?? 0 });
        }
        if (current.sample?.screens !== false && !slideSent && time >= 14 && !paused) {
          slideSent = true;
          handlers.picture?.({ kind: "picture", meeting, picture: slide });
        }
        const summary = current.partial ? null : sampleSummary(time);
        const size = (summary?.decisions.length ?? 0) + (summary?.tasks.length ?? 0) + (summary?.questions.length ?? 0);
        if (summary && size !== summarySent) {
          summarySent = size;
          handlers.summary({ kind: "summary", meeting, summary });
        }
      }, 700));
      // A voice that rises and falls, with pauses, so the waveform of the preview moves as the real one does.
      timers.push(globalThis.setInterval(() => {
        if ((options.recording ? outsidePaused : paused !== null) || !handlers.level) return;
        const t = options.recording ? outsideSeconds : seconds();
        const talking = Math.sin(t * 0.9) > -0.3;
        const voice = talking ? 0.35 + 0.4 * Math.abs(Math.sin(t * 7.3)) * Math.random() : 0.02 * Math.random();
        handlers.level(t % 20 < 10 ? { you: voice, others: 0 } : { you: 0, others: voice });
      }, 90));
      return () => timers.splice(0).forEach(timer => globalThis.clearInterval(timer));
    },
    async markLine(_id, segment, mark) {
      if (mark) marked.add(segment);
      else marked.delete(segment);
    },
    async pause(next) {
      if (options.pause) return options.pause(next);
      if (next && paused === null) paused = Date.now();
      if (!next && paused !== null) {
        pausedBefore += Date.now() - paused;
        paused = null;
      }
    },
    async stop() {
      ended = true;
    },
    async refreshSummary() {
      // The stages that the engine would report, one after the other, so the progress can be seen without an engine.
      const say = (after: number, event: SummaryEvent) => globalThis.setTimeout(() => sink?.summary(event), after);
      const stage = (after: number, name: "sending" | "waiting" | "checking") => say(after, { kind: "stage", meeting, pass: "running", stage: name, part: null, of: null });
      sink?.summary({ kind: "state", meeting, pass: "running", state: "working", code: null });
      stage(0, "sending");
      stage(900, "waiting");
      stage(2400, "checking");
      say(3200, query.get("summary") === "fail"
        ? { kind: "state", meeting, pass: "running", state: "failed", code: "meetingsSummaryFailed" }
        : { kind: "state", meeting, pass: "running", state: "done", code: null });
    },
    async openInApp() {},
    async hide() {},
    async show() {},
    async openAudioSettings() {},
    async openPrivacy() {},
    async setTitle(id, title) {
      if (options.writeTitle) return options.writeTitle(id, title);
      titleSettled = true;
      ownTitle = title;
    },
    async editNotes() {},
    async saveNotes(_id, _base, value) { sampleNotes = value; },
    async setOpacity(opacity) { frame = { ...frame, opacity }; },
    async setWindow(change) {
      frame = { ...frame, ...change };
      return frame;
    },
    async setLiveFormat(on) { liveFormat = on; },
    async setSpeechModel(engine) { speech = engine; },
    async speechModels() { return ["whisper", "cohereNano"]; },
    async answerName(_meeting, voice, name) {
      if (name !== null) sampleNamed[voice] = name;
      else rejected.add(voice);
      const voices = voicesNow(!!options.demo || query.has("names"));
      sink?.voices?.({ kind: "voices", meeting, voices });
      return voices;
    },
    async ready() {},
    async drag() {},
  };
}

export const nativeApp = isTauri();

/** The bridge of this page: the app's when there is one, and the sample in a browser. */
export function createBridge(options: PreviewOptions = {}): Bridge {
  if (!options.demo) return nativeApp ? nativeBridge() : previewBridge(options);

  // Only window operations reach the app. All meeting state and events come from the sample.
  const sample = previewBridge(options);
  if (!nativeApp) return { ...sample, stop: async () => window.close() };
  return {
    ...sample,
    async live() {
      const state = await sample.live();
      state.window = await call<WindowState>("setMeetingWindow", {});
      return state;
    },
    async subscribe(handlers) {
      const stop = await sample.subscribe(handlers);
      const unlisten = await listen<WindowState>("meeting-window", event => handlers.window(event.payload));
      return () => { stop(); unlisten(); };
    },
    ready: () => call("windowReady"),
    stop: () => call("hideMeetingWindow"),
    editNotes: editing => call("editFloatingNotes", { editing }),
    setOpacity: opacity => call("setFloatingOpacity", { opacity }),
    setWindow: change => call("setMeetingWindow", change),
    drag: () => getCurrentWindow().startDragging(),
    menu: menuBridge,
  };
}
