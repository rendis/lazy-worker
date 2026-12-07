import "../ui/palette.css";
import "./meeting-live.css";
import "./floating.css";
import {
  AlignLeft, ArrowDown, Bookmark, Check, Circle, Columns2, ExternalLink, EyeOff, ListChecks, Maximize2, Minimize2, Minus, Monitor, Pause, Pencil, Play, Sparkles, Square, Type, createIcons,
} from "lucide";
import { createBridge, type Bridge } from "./meeting-bridge";
import { fill, h, icon, setText } from "../ui/dom";
import {
  ago, clock, followEnd, LiveModel, markedIds, originalToggle, progressDrawer, screenWords, summaryDrawer, transcriptDrawer, type FloatingMode, type FloatingSize, type TranscriptState, type WindowState, drawLevel
} from "./meeting-live";
import { messages, type Language, type Message } from "../i18n/messages";
import { durations, reducedMotion, setHidden } from "../ui/motion";

/**
 * The floating window of a recording (`meetings::floating`): the live transcript, the running summary, or both, in
 * three sizes, with the controls of the recording. It takes no keyboard focus, so everything here works with the
 * pointer. It keeps nothing in web storage: the text lives in `LiveModel` and in the vault, and the window shows from
 * an incognito web view. A browser opens it with `floating.html?preview` and plays a sample meeting.
 */

const ICONS = { AlignLeft, ArrowDown, Bookmark, Check, Circle, Columns2, ExternalLink, EyeOff, ListChecks, Maximize2, Minimize2, Minus, Monitor, Pause, Pencil, Play, Sparkles, Square, Type };
const ICON_ATTRS = { "aria-hidden": "true", "stroke-width": 1.75 };
/** Draws the icons that are new. A drawn icon drops `data-lucide`, so the next call leaves it (and a press on it) alone. */
function drawIcons(): void {
  createIcons({ icons: ICONS, attrs: ICON_ATTRS });
  for (const drawn of document.querySelectorAll("svg[data-lucide]")) drawn.removeAttribute("data-lucide");
}

/** How long the window glides to a new shape: `RESHAPE_SECONDS` of `platform/macos/meeting_window.rs`, a fixed time
 * whatever the distance. The new columns fade in after it and one more frame, so they never show while it moves. */
const RESHAPE_MS = 220;
const SETTLE_MS = 34;
const wait = (ms: number): Promise<void> => new Promise(done => setTimeout(done, ms));

const MODES: readonly (readonly [FloatingMode, Message, string])[] = [
  ["text", "meetingsModeText", "align-left"],
  ["summary", "meetingsModeSummary", "list-checks"],
  ["both", "meetingsModeBoth", "columns-2"],
];
const SIZES: readonly FloatingSize[] = ["expanded", "compact", "minimal"];
const SIZE_LABEL: Record<FloatingSize, Message> = { expanded: "liveSizeExpanded", compact: "liveSizeCompact", minimal: "liveSizeMinimal" };
/** The controls show for this long when the window opens, in case the system sends no hover to a window with no focus. */
const INTRO_MS = 6000;
/** How often the recording is read again, and the summary age is redrawn. */
const POLL_MS = 2000;

export function mountFloating(root: HTMLElement, bridge: Bridge, language: Language, preview = false) {
  const t = (key: Message): string => messages[language][key] ?? messages.en[key];
  const model = new LiveModel();

  let layout: WindowState = { look: null, size: "expanded", mode: "both" };
  let lastSize: Exclude<FloatingSize, "minimal"> = "expanded";
  /** When this page read the recording, to tick the clock between reads. */
  let readAt = Date.now();
  let pausedSince: number | null = null;
  let ended = false;
  let lastMeeting: string | null = null;

  // --- Pieces ------------------------------------------------------------------------------------------------------

  /** An icon button with its tip, which also names it for a screen reader. */
  function control(glyph: string, label: Message, run: () => void | Promise<void>, ...more: string[]): HTMLButtonElement {
    const button = h("button", { type: "button", class: "float-button" }, icon(glyph), ...more.map(extra => icon(extra)));
    button.dataset.tipKey = label;
    button.addEventListener("click", () => {
      Promise.resolve(run()).catch(() => {});
    });
    return button;
  }

  /** A primary action keeps its word beside its icon; the tip says more. */
  function withWord(button: HTMLButtonElement, key: Message): HTMLElement {
    const word = h("span", { class: "float-button-word" }, t(key));
    button.classList.add("float-button-with-word");
    button.append(word);
    return word;
  }

  const dot = h("span", { class: "float-dot", "aria-hidden": "true" });
  const timer = h("time", { class: "float-time" });
  const waveform = h("span", { class: "float-wave", "aria-hidden": "true" }, ...Array.from({ length: 12 }, () => h("span")));
  // A paused recording says so in words beside the timer, in the bar and in the pill.
  const pausedWord = h("span", {}, t("livePausedListening"));
  const pausedBadge = h("span", { class: "float-paused-badge", hidden: true }, icon("pause"), pausedWord);
  const rec = h("span", { class: "float-rec", role: "status" }, dot, timer, pausedBadge);

  const modeButtons = MODES.map(([mode, label, glyph]) => {
    const button = control(glyph, label, () => choose({ mode }));
    button.dataset.mode = mode;
    return button;
  });
  // One pill under the chosen mode, which slides to the next one: the buttons themselves never change their background.
  const modePill = h("span", { class: "float-mode-pill", "aria-hidden": "true" });
  const modes = h("div", { class: "float-modes", role: "group" }, modePill, ...modeButtons);

  const refresh = () => model.meeting ? bridge.refreshSummary(model.meeting) : undefined;
  // (the press shows at once: the stage events of the engine work move the bar, and the button spins while it works)
  const barRefresh = control("sparkles", "liveRefresh", refresh);
  const pauseButton = control("pause", "livePause", () => pause(), "play");
  const stopButton = control("square", "liveStopTip", async () => {
    // The press shows at once: the button dims while the recording ends and saves.
    stopButton.dataset.busy = "true";
    stopButton.disabled = true;
    try {
      await bridge.stop();
    } finally {
      delete stopButton.dataset.busy;
      await poll();
    }
  });
  withWord(stopButton, "liveStop");
  stopButton.classList.add("float-stop");
  const openButton = control("external-link", "liveOpen", () => open());
  const hideButton = control("eye-off", "liveHide", () => bridge.hide());
  const sizeButton = control("minimize-2", "liveSizeCompact", () => choose({ size: next(layout.size) }), "maximize-2", "minus");
  const actions = h("div", { class: "float-actions" }, barRefresh, pauseButton, stopButton, openButton, hideButton, sizeButton);
  const bar = h("header", { class: "float-bar" }, rec, waveform, modes, actions);

  // The pill of the minimal size: the dot, the time and a small waveform, and the controls that matter on hover.
  const expandButton = control("maximize-2", "liveSizeExpanded", () => choose({ size: lastSize }));
  const pillActions = h("div", { class: "float-pill-actions" }, pauseButtonClone(), expandButton);
  function pauseButtonClone(): HTMLButtonElement {
    const button = control("pause", "livePause", () => pause(), "play");
    button.dataset.role = "pause";
    return button;
  }

  const transcript = h("div", { class: "float-transcript", role: "log", "aria-live": "off" });
  // "Ver original": the formatted text or the words as written, for the lines that the formatting changed.
  const original = originalToggle(model, t);
  const transcriptScroll = h("div", { class: "float-scroll" }, transcript);
  // "To the newest": shown while the person reads back, so new lines never pull them down.
  const endButton = h("button", { type: "button", class: "live-end", "aria-label": t("liveToEnd") }, icon("arrow-down"));
  endButton.dataset.tipKey = "liveToEnd";
  const status = h("p", { class: "float-status", role: "status" });
  const audioSettings = h("button", { type: "button", class: "float-view float-audio-settings", hidden: true }, h("span", {}, t("meetingsAudioSettings")));
  let audioPane: "audio" | "microphone" = "audio";
  audioSettings.addEventListener("click", () => {
    (audioPane === "microphone" ? bridge.openPrivacy("microphone") : bridge.openAudioSettings()).catch(() => undefined);
  });
  const transcriptColumn = h("section", { class: "float-column", "data-column": "text", "aria-label": t("liveTranscript") },
    h("div", { class: "float-heading-row" }, h("h2", { class: "float-heading" }, t("liveTranscript")), original.root), h("div", { class: "float-scroll-wrap" }, transcriptScroll, endButton), status, audioSettings);

  const summaryBody = h("div", { class: "float-summary" });
  // One button in the summary column and one in the bar for every mode: sparkles, the summary written again now.
  const refreshButton = control("sparkles", "liveRefresh", refresh);
  refreshButton.classList.add("float-refresh");
  const age = h("span", { class: "float-age" });
  // The progress of "Actualizar resumen": the stage that the work reached, and a retry when it failed.
  const progress = progressDrawer(t, () => void refresh());
  const summaryColumn = h("section", { class: "float-column", "data-column": "summary", "aria-label": t("liveSummary") },
    h("div", { class: "float-heading-row" }, h("h2", { class: "float-heading" }, t("liveSummary")), age, refreshButton),
    progress.root,
    h("div", { class: "float-scroll" }, summaryBody));

  const body = h("div", { class: "float-body" }, transcriptColumn, summaryColumn);

  // The title that the summary proposes, from its first pass a minute or so in: accepted here with one press. The window
  // takes no keyboard focus, so a title of the person's own is typed in the app, which Edit opens on this meeting.
  const suggestText = h("span", { class: "float-suggest-text" });
  /** The proposal that the person answered, so it does not show again while the next read still carries it. */
  let settledTitle: string | null = null;
  const suggestAccept = control("check", "liveTitleAccept", async () => {
    const meeting = model.meeting;
    const title = model.recording?.suggestedTitle;
    if (!meeting || !title) return;
    settledTitle = title;
    render();
    await bridge.setTitle(meeting, title).catch(() => {
      settledTitle = null;
      render();
    });
  });
  const suggestEdit = control("pencil", "liveTitleEditInApp", () => open());
  const suggest = h("div", { class: "float-suggest", role: "status" },
    h("div", { class: "float-suggest-inner" }, icon("sparkles"), suggestText, suggestAccept, suggestEdit));

  // Why the shared screen and the names are not read, while the person can do something about it or should know: no
  // call window found, the permission missing, or a watcher that failed. The same words as the panel; nothing while
  // the window is followed, or when the person turned the settings off.
  const screenText = h("span", { class: "float-suggest-text" });
  const screenNote = h("div", { class: "float-suggest float-screen", role: "status" },
    h("div", { class: "float-suggest-inner" }, icon("monitor"), screenText));
  const notes = h("div", { class: "float-notes" }, suggest, screenNote);

  // After the recording: one line and a way into the app.
  const savedText = h("span", {});
  const viewButton = h("button", { type: "button", class: "float-view" }, icon("external-link"), h("span", {}, t("liveView")));
  viewButton.addEventListener("click", () => open().catch(() => {}));
  const saved = h("div", { class: "float-saved", role: "status", hidden: true }, savedText, viewButton);

  const grip = h("span", { class: "float-grip", "aria-hidden": "true" });
  const frame = h("div", { class: "float", "data-mode": "both", "data-size": "expanded", "data-look": "plain" }, bar, notes, body, saved, pillActions, grip);
  frame.setAttribute("aria-label", t("liveWindow"));
  frame.dataset.rec = "on";
  root.replaceChildren(frame);
  drawIcons();
  if (preview) document.documentElement.dataset.preview = "";

  const drawTranscript = transcriptDrawer(transcript);
  const drawSummary = summaryDrawer(summaryBody);

  // --- The list follows the newest turn unless the person scrolls back -------------------------------------------------

  const follow = followEnd(transcriptScroll, transcript, endButton);

  // --- Drawing -----------------------------------------------------------------------------------------------------

  function seconds(): number {
    const recording = model.recording;
    if (!recording) return 0;
    return recording.seconds + (recording.paused ? 0 : (Date.now() - readAt) / 1000);
  }

  function warning(): string {
    const recording = model.recording;
    if (ended) return "";
    if (recording?.paused) {
      return pausedSince === null ? t("livePausedListening") : fill(t("livePaused"), { time: ago((Date.now() - pausedSince) / 1000) });
    }
    const states: Partial<Record<TranscriptState, Message>> = { loading: "liveStateLoading", behind: "liveStateBehind", unavailable: "liveStateUnavailable" };
    const state = model.transcription ? states[model.transcription] : undefined;
    if (state) return t(state);
    const code = recording?.warning;
    return code && code in messages.en ? t(code as Message) : "";
  }

  function render(): void {
    const recording = model.recording;
    const paused = !!recording?.paused;
    frame.dataset.mode = layout.mode;
    frame.dataset.size = layout.size;
    frame.dataset.look = layout.look ?? "plain";
    frame.dataset.paused = String(paused);
    frame.dataset.ended = String(ended);
    setText(timer, clock(seconds()));
    const suggestion = !ended && recording?.suggestedTitle && recording.suggestedTitle !== settledTitle ? recording.suggestedTitle : null;
    if (suggestion) {
      setText(suggestText, fill(t("liveTitleSuggested"), { title: suggestion }));
      suggestText.title = suggestText.textContent ?? "";
    }
    suggest.dataset.open = String(suggestion !== null);
    const screenState = model.screen.state;
    const screenShown = !ended && !paused && (screenState === "searching" || screenState === "denied" || screenState === "failed");
    if (screenShown) {
      setText(screenText, screenWords(model.screen, t));
      screenText.title = screenText.textContent ?? "";
    }
    screenNote.dataset.open = String(screenShown);
    setHidden(pausedBadge, !paused || ended);
    // The marked lines keep their highlight; a line is marked from the button that its hover shows.
    const marked = markedIds(model.segments.values(), model.marks, model.marked);
    drawTranscript(model.turns, { translate: t, names: model.names, marked, onMark: ended ? undefined : markLine });
    original.draw();
    const note = warning();
    setText(status, note);
    setHidden(status, note === "");
    audioPane = recording?.warning === "meetingsMicrophoneDenied" ? "microphone" : "audio";
    setHidden(audioSettings, (recording?.warning !== "meetingsAudioSilent" && recording?.warning !== "meetingsMicrophoneDenied") || paused);
    if (drawSummary(model.summary, t, t("liveEmptySummary"))) drawIcons();
    // The refresh button and the age of the summary.
    const working = model.working.running || model.working.final;
    for (const button of [refreshButton, barRefresh]) {
      button.disabled = working || ended || !model.meeting;
      button.dataset.busy = String(working);
    }
    progress.draw(model, working);
    setText(age, working ? t("liveUpdating") : model.summaryAt === null ? "" : fill(t("liveUpdated"), { age: ago((Date.now() - model.summaryAt) / 1000) }));
    // The mode and size buttons.
    for (const button of modeButtons) {
      const pressed = button.dataset.mode === layout.mode;
      button.setAttribute("aria-pressed", String(pressed));
    }
    modes.style.setProperty("--mode-index", String(Math.max(0, MODES.findIndex(([mode]) => mode === layout.mode))));
    const upcoming = next(layout.size);
    sizeButton.dataset.tipKey = SIZE_LABEL[upcoming];
    sizeButton.dataset.next = upcoming;
    pauseButton.dataset.tipKey = paused ? "liveResume" : "livePause";
    pauseButton.dataset.paused = String(paused);
    const pillPause = pillActions.querySelector<HTMLButtonElement>("[data-role=pause]")!;
    pillPause.dataset.tipKey = pauseButton.dataset.tipKey;
    pillPause.dataset.paused = String(paused);
    for (const button of [pauseButton, stopButton, pillPause]) button.disabled = ended || !recording;
    setHidden(saved, !ended);
    // The window closes a few seconds after the end: it fades during the last of them (`float-leave`).
    if (ended && frame.dataset.leaving === undefined) frame.dataset.leaving = "";
    else if (!ended) delete frame.dataset.leaving;
    setText(savedText, model.summary && !model.summary.live ? t("liveSavedDone") : t("liveSaved"));
    // Every tip and name follows the language.
    for (const button of frame.querySelectorAll<HTMLElement>("[data-tip-key]")) {
      const label = t(button.dataset.tipKey as Message);
      if (button.getAttribute("aria-label") !== label) button.setAttribute("aria-label", label);
      if (button.dataset.tip !== label) button.dataset.tip = label;
    }
  }

  // --- Controls ----------------------------------------------------------------------------------------------------

  function next(size: FloatingSize): FloatingSize {
    return SIZES[(SIZES.indexOf(size) + 1) % SIZES.length];
  }

  async function choose(change: { mode?: FloatingMode; size?: FloatingSize }): Promise<void> {
    if (change.size && change.size !== "minimal") lastSize = change.size;
    // Both columns need the expanded size: a smaller size shows the transcript.
    if (change.size && change.size !== "expanded" && layout.mode === "both" && !change.mode) change = { ...change, mode: "text" };
    // Both columns need the room of the expanded size: choosing them from a smaller size grows the window.
    if (change.mode === "both" && layout.size !== "expanded" && !change.size) change = { ...change, size: "expanded" };
    // A new shape never jumps: the columns fade out, the window glides to its new size (the system's animation, about
    // a fifth of a second), and the columns of the new shape fade in.
    const reshapes = (change.mode !== undefined && change.mode !== layout.mode) || (change.size !== undefined && change.size !== layout.size);
    const glide = reshapes && !reducedMotion.matches;
    if (glide) {
      body.dataset.swapping = "";
      await wait(durations.fadeOut);
    }
    layout = { ...layout, ...change };
    render();
    layout = { ...(await bridge.setWindow(change)), look: layout.look ?? null };
    render();
    if (glide) {
      await wait(RESHAPE_MS + SETTLE_MS);
      delete body.dataset.swapping;
    }
  }

  function markLine(segment: number, marked: boolean): void {
    const meeting = model.meeting;
    if (!meeting) return;
    model.markLine(segment, marked);
    bridge.markLine(meeting, segment, marked).catch(() => {
      model.markLine(segment, !marked);
      render();
    });
  }

  async function pause(): Promise<void> {
    const wants = !model.recording?.paused;
    // The window shows the new state at once, and the next read confirms it (or puts it back when the call failed).
    if (model.recording) {
      pausedSince = wants ? Date.now() : null;
      const now = seconds();
      readAt = Date.now();
      model.setRecording({ ...model.recording, seconds: now, paused: wants });
    }
    try {
      await bridge.pause(wants);
    } finally {
      await poll();
    }
  }

  async function open(): Promise<void> {
    if (lastMeeting) await bridge.openInApp(lastMeeting);
  }

  // --- State -------------------------------------------------------------------------------------------------------

  async function poll(): Promise<void> {
    const recording = await bridge.recording();
    readAt = Date.now();
    if (recording) {
      lastMeeting = recording.id;
      if (ended) {
        // A new recording while the old one's end still shows: start over.
        ended = false;
        model.load(await bridge.live());
      }
      if (!recording.paused) pausedSince = null;
    } else if (lastMeeting) {
      ended = true;
    }
    model.setRecording(recording ?? (ended && model.recording ? { ...model.recording, paused: false } : null));
    render();
  }

  // The corner resizes the window (`startResizeDragging`), with the resize cursor over it.
  grip.addEventListener("pointerdown", event => {
    if (event.button !== 0) return;
    event.stopPropagation();
    void bridge.resize().catch(() => {});
  });
  // The whole window is a drag handle, except its buttons and the list (Tauri: `startDragging` from a primary press).
  frame.addEventListener("pointerdown", event => {
    if (event.button !== 0 || !(event.target instanceof Element) || event.target.closest("button, a, input, textarea, .float-scroll, .float-grip")) return;
    void bridge.drag().catch(() => {});
  });
  frame.addEventListener("pointerenter", () => frame.setAttribute("data-hover", ""));
  frame.addEventListener("pointerleave", () => frame.removeAttribute("data-hover"));
  frame.addEventListener("pointermove", () => frame.setAttribute("data-hover", ""), { passive: true });

  model.onChange(render);

  async function start(): Promise<void> {
    const state = await bridge.live();
    layout = { ...state.window };
    if (state.window.size !== "minimal") lastSize = state.window.size;
    model.load(state);
    lastMeeting = state.recording?.id ?? lastMeeting;
    await bridge.subscribe({
      transcript: event => model.transcript(event),
      summary: event => model.summaryEvent(event),
      // The floating window shows the names that the person gave. It never shows a proposal, a popover, or a picture.
      voices: event => model.voicesEvent(event),
      // The waveform of the pill follows what the recording hears.
      level: level => drawLevel(waveform, level),
      window: next => {
        layout = { ...layout, look: next.look };
        render();
      },
    });
    render();
    follow.reset();
    // The controls show at first, then on hover.
    frame.setAttribute("data-hover", "");
    setTimeout(() => frame.removeAttribute("data-hover"), INTRO_MS);
    setInterval(() => {
      poll().catch(() => {});
    }, POLL_MS);
    setInterval(() => setText(timer, clock(seconds())), 1000);
    // The page has painted: the window shows.
    requestAnimationFrame(() => requestAnimationFrame(() => bridge.ready().catch(() => {})));
  }

  return { start };
}

// The panel has no right-click actions, and neither has this window.
document.addEventListener("contextmenu", event => event.preventDefault());
const query = new URLSearchParams(location.search);
const preview = !(window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
const language: Language = query.get("lang") === "es" ? "es" : query.get("lang") === "en" ? "en" : navigator.language.startsWith("es") ? "es" : "en";
document.documentElement.lang = language;
const scheme = matchMedia("(prefers-color-scheme: dark)");
const theme = () => {
  document.documentElement.dataset.theme = query.get("theme") ?? (scheme.matches ? "dark" : "light");
};
theme();
scheme.addEventListener("change", theme);
const mode = query.get("mode");
const size = query.get("size");
const bridge = createBridge({
  marker: (globalThis as { __lwSampleMarker?: string }).__lwSampleMarker,
  window: {
    ...(mode === "text" || mode === "summary" || mode === "both" ? { mode } : {}),
    ...(size === "expanded" || size === "compact" || size === "minimal" ? { size } : {}),
  },
});
void mountFloating(document.getElementById("floating")!, bridge, language, preview).start();
