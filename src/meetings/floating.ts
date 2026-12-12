import "../ui/palette.css";
import "./meeting-live.css";
import "./floating.css";
import {
  AlignLeft, ArrowDown, AudioLines, Bold, Bookmark, Highlighter, List, NotebookPen, Plus, Settings2, Check, Circle, Columns2, ExternalLink, EyeOff, ListChecks, Maximize2, Minimize2, Minus, Monitor, Pause, Pencil, Play, Sparkles, Square, Type, createIcons,
} from "lucide";
import { floatWriting } from "./float-writing";
import { floatReading } from "./float-reading";
import { createBridge, type Bridge } from "./meeting-bridge";
import { fill, h, icon, setText } from "../ui/dom";
import {
  ago, clock, followEnd, LiveModel, markedIds, originalToggle, progressDrawer, screenWords, summaryDrawer, transcriptDrawer, type FloatingMode, type FloatingSize, type TranscriptState, type WindowState, drawLevel
} from "./meeting-live";
import { messages, type Language, type Message } from "../i18n/messages";
import { durations, fadeText, only, reducedMotion, setHidden } from "../ui/motion";

/**
 * The floating window shows the transcript, notes or summary in tabs. Recording controls stay visible in each size. Only editing notes asks the panel for keyboard focus. It keeps nothing in web storage: the text lives in `LiveModel` and in the vault, and the window shows from
 * an incognito web view. A browser opens it with `floating.html?preview` and plays a sample meeting.
 */

const ICONS = { AlignLeft, ArrowDown, AudioLines, Bold, Bookmark, Highlighter, List, NotebookPen, Plus, Settings2, Check, Circle, Columns2, ExternalLink, EyeOff, ListChecks, Maximize2, Minimize2, Minus, Monitor, Pause, Pencil, Play, Sparkles, Square, Type };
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

type Pane = "text" | "notes" | "summary";
const PANES: readonly (readonly [Pane, Message])[] = [
  ["text", "liveTranscript"], ["notes", "liveTabNotes"], ["summary", "liveSummary"],
];
const GLYPH = { text: "audio-lines", notes: "notebook-pen", summary: "sparkles" };
const SIZE_LABEL: Record<FloatingSize, Message> = { expanded: "floatExpand", compact: "liveSizeCompact", minimal: "floatMinimize" };
/** How often the recording is read again, and the summary age is redrawn. */
const POLL_MS = 2000;

export function mountFloating(root: HTMLElement, bridge: Bridge, language: Language, demo = false) {
  const t = (key: Message): string => messages[language][key] ?? messages.en[key];
  const model = new LiveModel();

  let layout: WindowState = { look: null, size: "expanded", mode: "both" };
  let expandedMode: FloatingMode = "both";
  /** When this page read the recording, to tick the clock between reads. */
  let readAt = Date.now();
  let pausedSince: number | null = null;
  let ended = false;
  let lastMeeting: string | null = null;
  let activePane: Pane = "text";
  let sideBySide = false;
  let actionError = false;

  // --- Pieces ------------------------------------------------------------------------------------------------------

  /** An icon button with its tip, which also names it for a screen reader. */
  function control(glyph: string, label: Message, run: () => void | Promise<void>, ...more: string[]): HTMLButtonElement {
    const button = h("button", { type: "button", class: "float-button" }, icon(glyph), ...more.map(extra => icon(extra)));
    button.dataset.tipKey = label;
    button.addEventListener("click", async () => {
      actionError = false;
      try {
        await run();
      } catch {
        actionError = true;
      }
      render();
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
  const recordingWord = h("strong", { class: "float-record-word" }, t("meetingLiveRecording"));
  const badge = demo && h("strong", { class: "float-demo", title: t("floatDemoAbout") }, t("floatDemo"));
  const rec = h("span", { class: "float-rec" }, badge || dot, demo ? false : recordingWord, timer);
  const paneButtons = PANES.map(([pane, label]) => {
    const button = h("button", {
      type: "button", role: "tab", id: `float-tab-${pane}`, "aria-controls": `float-pane-${pane}`,
      "aria-label": t(label), title: t(label),
    }, icon(GLYPH[pane]), h("span", {}, t(label)));
    button.addEventListener("click", () => changePane(pane));
    return { pane, button };
  });
  const modes = h("div", { class: "float-tabs", role: "tablist", "aria-label": t("liveWindow") }, ...paneButtons.map(({ button }) => button));
  const writing = floatWriting(t, bridge, demo, drawIcons);
  const reading = floatReading(t, bridge, () => { actionError = true; render(); });
  const split = control("columns-2", "floatSideBySide", async () => {
    if (layout.mode !== "both") {
      await choose({ mode: "both", size: "expanded" });
      expandedMode = "both";
    }
    changePane("text", !sideBySide);
  });
  const views = h("div", { class: "float-views" }, modes, split, reading);
  modes.addEventListener("keydown", event => {
    const at = PANES.findIndex(([pane]) => pane === activePane);
    const offset = event.key === "ArrowLeft" ? -1 : event.key === "ArrowRight" ? 1 : 0;
    if (!offset && event.key !== "Home" && event.key !== "End") return;
    event.preventDefault();
    const index = offset ? (at + offset + PANES.length) % PANES.length : event.key === "Home" ? 0 : PANES.length - 1;
    changePane(PANES[index][0]);
    paneButtons[index].button.focus();
  });

  const refresh = () => model.meeting ? bridge.refreshSummary(model.meeting) : undefined;
  // (the press shows at once: the stage events of the engine work move the bar, and the button spins while it works)
  const pauseButton = control("pause", "livePause", () => pause(), "play");
  const pauseWord = withWord(pauseButton, "livePause");
  pauseButton.classList.add("float-pause");
  const stopButton = control("square", demo ? "floatDemoStop" : "liveStopTip", async () => {
    // The press shows at once: the button dims while the recording ends and saves.
    stopButton.dataset.busy = "true";
    stopButton.disabled = true;
    try {
      writing.finish();
      await writing.flush();
      await bridge.stop();
    } catch (error) {
      if (activePane === "notes") void writing.enter();
      throw error;
    } finally {
      delete stopButton.dataset.busy;
      await poll();
    }
  });
  withWord(stopButton, demo ? "floatDemoStop" : "liveStop");
  stopButton.classList.add("float-stop");
  const openButton = control("external-link", "liveOpen", () => open());
  const hideButton = control("eye-off", "liveHide", () => { writing.leave(); return bridge.hide(); });
  const sizeButton = control("minimize-2", "liveSizeCompact", () => choose({ size: layout.size === "expanded" ? "compact" : "expanded" }), "maximize-2");
  const minimize = control("minus", "floatMinimize", () => choose({ size: "minimal" }));
  minimize.dataset.next = "minimal";
  minimize.classList.add("float-minimize");
  const actions = h("div", { class: "float-actions" }, pauseButton, stopButton, sizeButton, minimize, !demo && openButton, !demo && hideButton);
  const bar = h("header", { class: "float-bar" }, rec, waveform, actions);

  const transcript = h("div", { class: "float-transcript", role: "log", "aria-live": "off" });
  // "Ver original": the formatted text or the words as written, for the lines that the formatting changed.
  const original = originalToggle(model, t);
  split.before(original.root);
  original.root.title = t("liveOriginalTip");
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
  const transcriptColumn = h("section", { class: "float-column", id: "float-pane-text", role: "tabpanel", "aria-labelledby": "float-tab-text" },
    h("div", { class: "float-scroll-wrap" }, transcriptScroll, endButton), status, audioSettings);

  const summaryBody = h("div", { class: "float-summary" });
  // One button in the summary column and one in the bar for every mode: sparkles, the summary written again now.
  const refreshButton = control("sparkles", "liveRefresh", refresh);
  refreshButton.classList.add("float-refresh");
  const age = h("span", { class: "float-age" });
  // The progress of "Actualizar resumen": the stage that the work reached, and a retry when it failed.
  const progress = progressDrawer(t, () => void refresh());
  const summaryColumn = h("section", { class: "float-column", id: "float-pane-summary", role: "tabpanel", "aria-labelledby": "float-tab-summary", hidden: true },
    h("div", { class: "float-heading-row" }, age, refreshButton),
    progress.root,
    h("div", { class: "float-scroll" }, summaryBody));

  const notesColumn = writing.root;
  const panes = { text: transcriptColumn, notes: notesColumn, summary: summaryColumn };
  const body = h("div", { class: "float-body" }, transcriptColumn, notesColumn, summaryColumn);
  function changePane(pane: Pane, compare = false): void {
    if (activePane === "notes" && pane !== "notes") writing.leave();
    activePane = pane;
    sideBySide = compare;
    split.setAttribute("aria-pressed", String(compare));
    views.dataset.pane = pane;
    for (const { pane, button } of paneButtons) {
      const selected = pane === activePane;
      button.setAttribute("aria-selected", String(selected));
      button.tabIndex = selected ? 0 : -1;
    }
    only(Object.values(panes), compare ? [transcriptColumn, summaryColumn] : [panes[pane]]);
    if (pane === "notes" && !ended) void writing.enter();
  }

  // The title that the summary proposes, from its first pass a minute or so in: accepted here with one press. The window
  // opens the main app for editing the proposed title.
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
  const alertText = h("span", { class: "float-suggest-text" });
  const alert = h("div", { class: "float-suggest float-warning", role: "status" },
    h("div", { class: "float-suggest-inner" }, alertText, control("external-link", "liveOpen", open)));
  const notes = h("div", { class: "float-notes" }, alert, suggest, screenNote);

  // After the recording: one line and a way into the app.
  const savedText = h("span", {});
  const viewButton = h("button", { type: "button", class: "float-view" }, icon("external-link"), h("span", {}, t("liveView")));
  viewButton.addEventListener("click", () => open().catch(() => {}));
  const saved = h("div", { class: "float-saved", role: "status", hidden: true }, savedText, viewButton);

  const grip = h("span", { class: "float-grip", "aria-hidden": "true" });
  const frame = h("div", { class: "float", "data-mode": "both", "data-size": "expanded", "data-look": "plain" }, bar, notes, views, body, saved, grip);
  frame.setAttribute("aria-label", t(demo ? "floatDemoAbout" : "liveWindow"));
  frame.toggleAttribute("data-demo", demo);
  frame.dataset.rec = "on";
  root.replaceChildren(frame);
  drawIcons();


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
    if (model.transcription === "unavailable") return "";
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
    const firstLoss = recording?.firstLossMs;
    const interrupted = model.transcription === "unavailable";
    const partial = recording?.partial || model.transcription === "incomplete";
    const warningText = actionError ? t("floatActionFailed")
      : ended || (!interrupted && !partial) ? ""
      : firstLoss == null ? t(interrupted ? "meetingLiveInterrupted" : "meetingLivePartialNote")
      : fill(t(interrupted ? "meetingLiveMissingSince" : "meetingLiveMissingAt"), { time: clock(firstLoss / 1000) });
    setText(alertText, warningText);
    alertText.title = warningText;
    alert.dataset.open = String(!!warningText);
    alert.inert = !warningText;
    frame.toggleAttribute("data-warning", !!warningText);
    rec.title = warningText;
    setHidden(split, layout.size !== "expanded");
    setText(timer, clock(seconds()));
    const suggestion = !ended && recording?.suggestedTitle && recording.suggestedTitle !== settledTitle ? recording.suggestedTitle : null;
    if (suggestion) {
      setText(suggestText, fill(t("liveTitleSuggested"), { title: suggestion }));
      suggestText.title = suggestText.textContent ?? "";
    }
    suggest.dataset.open = String(suggestion !== null);
    suggest.inert = !suggestion;
    const screenState = model.screen.state;
    const screenShown = !ended && !paused && (screenState === "searching" || screenState === "denied" || screenState === "failed");
    if (screenShown) {
      setText(screenText, screenWords(model.screen, t));
      screenText.title = screenText.textContent ?? "";
    }
    screenNote.dataset.open = String(screenShown);
    fadeText(recordingWord, t(ended ? "liveSavedDone" : paused ? "livePausedListening" : "meetingLiveRecording"));
    // The marked lines keep their highlight; a line is marked from the button that its hover shows.
    const marked = markedIds(model.segments.values(), model.marks, model.marked);
    drawTranscript(model.turns, { translate: t, names: model.names, marked, onMark: ended ? undefined : markLine });
    original.draw();
    const note = warning();
    if (note) fadeText(status, note);
    setHidden(status, note === "");
    audioPane = recording?.warning === "meetingsMicrophoneDenied" ? "microphone" : "audio";
    setHidden(audioSettings, (recording?.warning !== "meetingsAudioSilent" && recording?.warning !== "meetingsMicrophoneDenied") || paused);
    if (drawSummary(model.summary, t, t("liveEmptySummary"))) drawIcons();
    // The refresh button and the age of the summary.
    const working = model.working.running || model.working.final;
    refreshButton.disabled = working || ended || !model.meeting;
    refreshButton.dataset.busy = String(working);
    progress.draw(model, working);
    setText(age, working ? t("liveUpdating") : model.summaryAt === null ? "" : fill(t("liveUpdated"), { age: ago((Date.now() - model.summaryAt) / 1000) }));
    const upcoming = layout.size === "expanded" ? "compact" : "expanded";
    sizeButton.dataset.tipKey = SIZE_LABEL[upcoming];
    sizeButton.dataset.next = upcoming;
    pauseButton.dataset.tipKey = paused ? "liveResume" : "livePause";
    pauseButton.dataset.paused = String(paused);
    fadeText(pauseWord, t(paused ? "liveResume" : "livePause"));
    for (const button of [pauseButton, stopButton]) button.disabled = ended || !recording;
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

  async function choose(change: { mode?: FloatingMode; size?: FloatingSize }): Promise<void> {
    // Small shapes use the standard native size. Restore the initial width when expanding.
    if (change.size === "expanded") change = { mode: expandedMode, ...change };
    else if (change.size && layout.mode === "both") change = { ...change, mode: "text" };
    // A new shape never jumps: the columns fade out, the window glides to its new size (the system's animation, about
    // a fifth of a second), and the columns of the new shape fade in.
    const reshapes = (change.mode !== undefined && change.mode !== layout.mode) || (change.size !== undefined && change.size !== layout.size);
    const glide = reshapes && !reducedMotion.matches;
    if (sizeButton.disabled) return;
    sizeButton.disabled = minimize.disabled = split.disabled = true;
    const before = layout;
    const previousSplit = sideBySide;
    try {
      if (glide) {
        frame.dataset.swapping = "";
        body.dataset.swapping = "";
        await wait(durations.fadeOut);
      }
      if (activePane === "notes" && change.size === "minimal") writing.leave();
      if (sideBySide && change.size !== "expanded") changePane(activePane);
      layout = { ...layout, ...change };
      render();
      layout = { ...(await bridge.setWindow(change)), look: layout.look ?? null };
      if (glide) await wait(RESHAPE_MS + SETTLE_MS);
      if (before.size === "minimal" && activePane === "notes") void writing.enter();
    } catch (error) {
      layout = before;
      changePane(activePane, previousSplit);
      throw error;
    } finally {
      delete body.dataset.swapping;
      delete frame.dataset.swapping;
      sizeButton.disabled = minimize.disabled = split.disabled = false;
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
      const changed = lastMeeting !== recording.id;
      lastMeeting = recording.id;
      if (ended || changed) {
        if (activePane === "notes") changePane("text");
        // A new recording while the old one's end still shows: start over.
        ended = false;
        model.load(await bridge.live());
      }
      if (!recording.paused) pausedSince = null;
    } else if (lastMeeting) {
      ended = true;
    }
    model.setRecording(recording ?? (ended && model.recording ? { ...model.recording, paused: false } : null));
    if (ended && activePane === "notes") writing.finish();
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
    expandedMode = layout.mode;
    changePane(layout.mode === "summary" ? "summary" : "text");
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
    setInterval(() => {
      poll().catch(() => {});
    }, POLL_MS);
    setInterval(() => setText(timer, clock(seconds())), 1000);
    // A hidden WKWebView can defer animation frames until it is ordered on screen.
    let ready = false;
    const reveal = () => {
      if (ready) return;
      ready = true;
      void bridge.ready().catch(() => {});
    };
    requestAnimationFrame(() => requestAnimationFrame(reveal));
    window.setTimeout(reveal, durations.fadeOut);
  }

  return { start };
}

// The panel has no right-click actions, and neither has this window.
document.addEventListener("contextmenu", event => event.preventDefault());
const query = new URLSearchParams(location.search);
const demo = query.get("demo") === "1";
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
  demo,
  readNotes: demo ? async () => messages[language].floatDemoNotes : undefined,
  marker: (globalThis as { __lwSampleMarker?: string }).__lwSampleMarker,
  window: {
    ...(mode === "text" || mode === "summary" || mode === "both" ? { mode } : {}),
    ...(size === "expanded" || size === "compact" || size === "minimal" ? { size } : {}),
  },
});
void mountFloating(document.getElementById("floating")!, bridge, language, demo).start();
