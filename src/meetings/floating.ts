import "../ui/palette.css";
import "../ui/layout.css";
import "./meeting-live.css";
import "./floating.css";
import {
  ALargeSmall, AlignLeft, AppWindow, ArrowDown, AudioLines, Bold, Highlighter, List, Check, Clock, Columns2, Ellipsis, ExternalLink, EyeOff, Minus, Monitor, Pause, Pencil, Play, RotateCcw, Sparkles, SpellCheck, Square, SunMedium, Type, TriangleAlert, X, createIcons,
} from "lucide";
import { createBridge, type Bridge } from "./meeting-bridge";
import { collapse, fill, h, icon, setIconRenderer, setText } from "../ui/dom";
import { mountPopover } from "../ui/menus";
import { mountSegments } from "../ui/segments";
import { fillSegments, segmentsGroup, switchControl, type SegmentChoice } from "../ui/ui";
import { floatWriting } from "./float-writing";
import { createPeople } from "./speaker-chips";
import { indicatorOf, summaryButtonOf, type Indicator, type SummaryButton } from "./float-state";
import { SPEECH_MODELS, engineOf, pendingChoice, speechModelName, type SpeechChoice, type SpeechEngine } from "./speech-model";
import { failureKey, formatWords } from "./summary-words";
import { stepOfStage, type Step } from "./summary-steps";
import {
  ago, clock, followEnd, LiveModel, markedIds, originalToggle, screenWords, stageWords, summaryDrawer, transcriptDrawer, type FloatingSize, type TranscriptState, type Turn, type WindowState,
} from "./meeting-live";
import { messages, type Language, type Message } from "../i18n/messages";
import { durations, fadeText, only, reducedMotion, setHidden } from "../ui/motion";

const STEP_WORDS: Record<Step, Message> = { sent: "stepSent", thinking: "stepThinking", writing: "stepWriting", classifying: "stepClassifying", done: "stepDone" };

/**
 * The floating panel shows the live transcript, and the summary once it is wide enough. The bar is the same in its three
 * sizes (the pill, the standard size and the expanded one): the recording dot and the time, one indicator of what the
 * summary work does, Pause, Stop and the menu. It keeps nothing in web storage: the text lives in `LiveModel` and in the
 * vault, and the window shows from an incognito web view. A browser opens it with `floating.html?preview` and plays a sample
 * meeting.
 */

const ICONS = { ALargeSmall, AlignLeft, AppWindow, ArrowDown, AudioLines, Bold, Highlighter, List, Check, Clock, Columns2, Ellipsis, ExternalLink, EyeOff, Minus, Monitor, Pause, Pencil, Play, RotateCcw, Sparkles, SpellCheck, Square, SunMedium, Type, TriangleAlert, X };
const ICON_ATTRS = { "aria-hidden": "true", "stroke-width": 1.75 };
/** Draws the icons that are new. A drawn icon drops `data-lucide`, so the next call leaves it (and a press on it) alone. */
function drawIcons(): void {
  createIcons({ icons: ICONS, attrs: ICON_ATTRS });
  for (const drawn of document.querySelectorAll("svg[data-lucide]")) drawn.removeAttribute("data-lucide");
}
setIconRenderer(drawIcons);

/** How long the window glides to a new shape: `RESHAPE_SECONDS` of `platform/macos/meeting_window.rs`, a fixed time
 * whatever the distance. The new columns fade in after it and one more frame, so they never show while it moves. */
const RESHAPE_MS = 220;
const SETTLE_MS = 34;
const wait = (ms: number): Promise<void> => new Promise(done => setTimeout(done, ms));

/** The sizes, from the smallest: the window of the pill, the standard one and the expanded one. */
const SIZES: readonly { size: FloatingSize; label: Message; glyph: string }[] = [
  { size: "minimal", label: "floatSizePill", glyph: "minus" },
  { size: "compact", label: "floatSizeStandard", glyph: "app-window" },
  { size: "expanded", label: "floatSizeExpanded", glyph: "columns-2" },
];
const INDICATOR_WORDS: Record<Indicator, Message> = { failed: "floatFailed", working: "floatSummarizing", fixing: "floatCorrecting", queued: "floatQueued" };
/** How often the recording is read again, and the summary age is redrawn. */
const POLL_MS = 2000;
/** The reading sizes of the text of the window, in pixels. They last as long as the window does. */
const TEXT_SIZES: readonly { value: string; label: Message; px: number }[] = [
  { value: "small", label: "floatTextSmall", px: 12 }, { value: "medium", label: "floatTextMedium", px: 13.5 }, { value: "large", label: "floatTextLarge", px: 16 },
];

export function mountFloating(root: HTMLElement, bridge: Bridge, language: Language, demo = false) {
  const t = (key: Message): string => messages[language][key] ?? messages.en[key];
  const model = new LiveModel();

  let layout: WindowState = { look: null, size: "expanded", opacity: 100, menu: false };
  /** When this page read the recording, to tick the clock between reads. */
  let readAt = Date.now();
  let ended = false;
  let lastMeeting: string | null = null;
  let actionError = false;
  let liveFormat = false;
  let engines: SpeechEngine[] = [];
  /** The speech model that the person chose and the recording has not said yet. */
  let choosing: SpeechChoice | null = null;
  let reshaping = false;
  /** What the transcript column shows: the text, or the notes that the person writes. */
  let pane: "text" | "notes" = "text";
  let finished = false;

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

  const dot = h("span", { class: "float-dot", "aria-hidden": "true" });
  const timer = h("time", { class: "float-time" });
  const recordingWord = h("strong", { class: "float-record-word" });
  const badge = demo && h("strong", { class: "float-demo", title: t("floatDemoAbout") }, t("floatDemo"));
  const rec = h("span", { class: "float-rec" }, dot, badge, timer, recordingWord);

  // The one indicator of the bar: a failure, the summary, the correction of the text, or a press that waits.
  const indicatorWord = h("span", {});
  const indicator = h("button", { type: "button", class: "float-indicator", "data-shown": "false", inert: true },
    h("span", { class: "float-indicator-icons", "aria-hidden": "true" }, h("span", { class: "float-ring" }), icon("triangle-alert"), icon("clock")), indicatorWord);
  const indicatorBox = h("span", { class: "float-indicator-box", "data-shown": "false" }, indicator);

  const refresh = async () => {
    if (!model.meeting) return;
    // The press shows at once as "queued"; the events of the pass take over, and a press that did not arrive puts it back.
    model.queue();
    try {
      await bridge.refreshSummary(model.meeting);
    } catch (error) {
      model.unqueue();
      throw error;
    }
  };

  const pauseButton = control("pause", "livePause", () => pause(), "play");
  pauseButton.classList.add("float-pause");
  const stopButton = control("square", demo ? "floatDemoStop" : "liveStopTip", async () => {
    // The press shows at once: the button dims while the recording ends and saves.
    stopButton.dataset.busy = "true";
    stopButton.disabled = true;
    try {
      await writing.flush();
      await bridge.stop();
    } finally {
      delete stopButton.dataset.busy;
      await poll();
    }
  });
  stopButton.classList.add("float-stop");
  const moreButton = control("ellipsis", "floatMenu", () => undefined);
  moreButton.classList.add("float-more");
  const actions = h("div", { class: "float-actions" }, pauseButton, stopButton, moreButton);
  const bar = h("header", { class: "float-bar" }, rec, indicatorBox, actions);

  // --- The transcript ----------------------------------------------------------------------------------------------

  const transcript = h("div", { class: "float-transcript", role: "log", "aria-live": "off" });
  // "Ver original": the formatted text or the words as written, for the lines that the formatting changed.
  const original = originalToggle(model, t);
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
  // "Texto | Notas": the same column shows the live text or the notes of the meeting (not in the pill).
  const writing = floatWriting(t, bridge, demo, drawIcons);
  writing.root.removeAttribute("aria-labelledby");
  writing.root.setAttribute("aria-label", t("liveNotes"));
  const paneGroup = segmentsGroup({ name: "pane", label: t("liveTranscript"), icons: true, class: "float-pane-segments" });
  fillSegments(paneGroup, { name: "pane" }, [{ value: "text", label: t("floatText"), icon: "align-left" }, { value: "notes", label: t("liveNotes"), icon: "pencil" }]);
  paneGroup.addEventListener("click", event => {
    const button = (event.target as Element).closest<HTMLElement>("[data-pane]");
    if (button) changePane(button.dataset.pane === "notes" ? "notes" : "text");
  });
  const textPane = h("div", { class: "float-text-pane", id: "float-pane-text" },
    h("div", { class: "float-scroll-wrap" }, transcriptScroll, endButton), status, audioSettings);
  const transcriptColumn = h("section", { class: "float-column", "aria-label": t("liveTranscript") },
    h("div", { class: "float-heading-row" }, paneGroup, original.root),
    h("div", { class: "float-panes" }, textPane, writing.root));

  // --- The summary: its button, in the strip of the standard size and in the column of the expanded one ---------------

  type SummaryControl = { root: HTMLButtonElement; draw(state: SummaryButton): void };
  function summaryControl(): SummaryControl {
    const word = h("span", { class: "float-sum-word" });
    const button = h("button", { type: "button", class: "float-sum", "data-state": "idle" },
      icon("sparkles"), h("span", { class: "float-ring", "aria-hidden": "true" }), icon("check"), icon("rotate-ccw"), word);
    button.addEventListener("click", async () => {
      const state = button.dataset.state;
      if (state === "working" || state === "queued") return;
      actionError = false;
      try {
        await refresh();
      } catch {
        actionError = true;
      }
      render();
    });
    return {
      root: button,
      draw(state) {
        const words: Record<SummaryButton, string> = {
          idle: t("floatSummarize"), queued: t("floatQueued"), working: t("floatSummarizing"),
          current: t("floatUpToDate"), failed: t("liveRetry"),
        };
        button.dataset.state = state;
        button.setAttribute("aria-disabled", String(state === "working" || state === "queued"));
        fadeText(word, words[state]);
      },
    };
  }
  const stripButton = summaryControl();
  const columnButton = summaryControl();
  const stripText = h("span", { class: "float-strip-text" });
  const strip = h("footer", { class: "float-strip" }, stripText, stripButton.root);

  const summaryBody = h("div", { class: "float-summary" });
  const age = h("span", { class: "float-age" });
  const stageText = h("span", {});
  const stagePercent = h("span", {});
  const stageFill = h("span", { class: "float-stage-fill" });
  const stageBox = collapse(h("div", { class: "float-stage" }, h("p", { class: "float-stage-line" }, stageText, stagePercent), h("span", { class: "float-stage-track" }, stageFill)));
  const failTitle = h("strong", {}, t("floatFailed"));
  const failText = h("span", {});
  const failBox = collapse(h("div", { class: "float-fail", role: "status" }, icon("triangle-alert"), h("p", {}, failTitle, failText)));
  const summaryColumn = h("section", { class: "float-column float-summary-column", id: "float-pane-summary", "aria-label": t("liveSummary") },
    h("div", { class: "float-heading-row" }, age, columnButton.root),
    stageBox.root, failBox.root,
    h("div", { class: "float-scroll" }, summaryBody));
  summaryColumn.inert = true;

  const body = h("div", { class: "float-body" }, transcriptColumn, summaryColumn);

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

  // --- The menu ----------------------------------------------------------------------------------------------------

  const menuHead = (glyph: string, label: Message, ...end: HTMLElement[]) => h("div", { class: "float-menu-head" }, icon(glyph), h("span", {}, t(label)), ...end);
  const sizeGroup = segmentsGroup({ name: "view", label: t("floatSize"), icons: true, class: "float-menu-segments" });
  fillSegments(sizeGroup, { name: "view" }, SIZES.map((choice): SegmentChoice => ({ value: choice.size, label: t(choice.label), icon: choice.glyph })));
  sizeGroup.addEventListener("click", event => {
    const button = (event.target as Element).closest<HTMLElement>("[data-view]");
    if (button) void choose(button.dataset.view as FloatingSize).catch(() => { actionError = true; render(); });
  });
  const amount = h("output", {});
  const slider = h("input", { type: "range", min: "20", max: "100", step: "1", value: "100", "aria-label": t("floatTransparency") });
  const speechGroup = segmentsGroup({ name: "speech", label: t("liveSpeechModel"), class: "float-menu-segments" });
  speechGroup.addEventListener("click", event => {
    const button = (event.target as Element).closest<HTMLElement>("[data-speech]");
    if (!button) return;
    const engine = button.dataset.speech as SpeechEngine;
    const recording = model.recording;
    if (!recording || engine === (choosing?.engine ?? engineOf(recording.speechModel))) return;
    const choice: SpeechChoice = { engine, meeting: recording.id, at: Date.now() };
    choosing = choice;
    drawSpeech();
    bridge.setSpeechModel(engine).then(() => poll()).catch(() => {
      if (choosing === choice) choosing = null;
      actionError = true;
      render();
    });
  });
  const sizeText = segmentsGroup({ name: "text", label: t("floatTextSize"), class: "float-menu-segments" });
  // Three letters A of growing size, each named for a screen reader: they fit on the line of the row.
  fillSegments(sizeText, { name: "text" }, TEXT_SIZES.map((choice): SegmentChoice => ({
    value: choice.value, label: [h("span", { class: "float-a", "data-step": choice.value, "aria-hidden": "true" }, "A")], attributes: { "aria-label": t(choice.label), title: t(choice.label) },
  })));
  const readingSize = (value: string) => {
    const choice = TEXT_SIZES.find(item => item.value === value) ?? TEXT_SIZES[1];
    frame.style.setProperty("--float-font", `${choice.px}px`);
    for (const button of sizeText.querySelectorAll<HTMLElement>("[data-text]")) button.setAttribute("aria-pressed", String(button.dataset.text === choice.value));
  };
  sizeText.addEventListener("click", event => {
    const button = (event.target as Element).closest<HTMLElement>("[data-text]");
    if (button) readingSize(button.dataset.text ?? "medium");
  });
  const correction = switchControl({ attributes: { "aria-label": t("floatLiveCorrection") } });
  correction.input.addEventListener("change", () => {
    const wants = correction.input.checked;
    liveFormat = wants;
    bridge.setLiveFormat(wants).catch(() => {
      liveFormat = !wants;
      correction.input.checked = liveFormat;
      actionError = true;
      render();
    });
  });
  const menuButton = (glyph: string, label: Message, run: () => Promise<void>) => {
    const button = h("button", { type: "button", class: "float-menu-button" }, icon(glyph), h("span", {}, t(label)));
    button.addEventListener("click", () => {
      popover.close();
      run().catch(() => { actionError = true; render(); });
    });
    return button;
  };
  const menuFoot = h("div", { class: "float-menu-foot" }, !demo && menuButton("external-link", "liveOpen", () => open()), !demo && menuButton("eye-off", "floatHide", () => { writing.leave(); return bridge.hide(); }));
  const speechRow = h("div", { class: "float-menu-row", "data-row": "speech" }, menuHead("audio-lines", "liveSpeechModel"), speechGroup);
  const menu = h("div", { class: "float-menu", role: "group", "aria-label": t("floatMenu") },
    h("div", { class: "float-menu-row" }, menuHead("app-window", "floatSize"), sizeGroup),
    h("div", { class: "float-menu-row" }, menuHead("sun-medium", "floatTransparency", amount), slider),
    h("div", { class: "float-menu-row float-menu-inline" }, menuHead("a-large-small", "floatTextSize"), sizeText),
    speechRow,
    h("div", { class: "float-menu-row" }, menuHead("spell-check", "floatLiveCorrection", correction.root), h("p", { class: "float-menu-hint" }, t("floatLiveCorrectionAbout"))),
    menuFoot);
  const popover = mountPopover(moreButton, menu, {
    // The pill grows to fit the menu while it is open, and shrinks back when it closes: the person stays in the pill.
    onOpen() {
      void refreshEngines();
      if (layout.size === "minimal") void bridge.setWindow({ menu: true }).then(next => { layout = { ...layout, menu: next.menu }; });
    },
    onClose() {
      if (layout.size !== "minimal") return;
      // The menu fades first, then the window glides back.
      void wait(reducedMotion.matches ? 0 : durations.fadeOut + 60).then(async () => {
        if (!popover.isOpen()) layout = { ...layout, ...(await bridge.setWindow({ menu: false })), look: layout.look };
      }).catch(() => undefined);
    },
  });

  // After the recording: one line and a way into the app.
  const savedText = h("span", {});
  const viewButton = h("button", { type: "button", class: "float-view" }, icon("external-link"), h("span", {}, t("liveView")));
  viewButton.addEventListener("click", () => open().catch(() => {}));
  const saved = h("div", { class: "float-saved", role: "status", hidden: true }, savedText, viewButton);

  const grip = h("span", { class: "float-grip", "aria-hidden": "true" });
  const frame = h("div", { class: "float", "data-size": "expanded", "data-look": "plain" }, bar, notes, body, strip, menu, saved, grip);
  frame.setAttribute("aria-label", t(demo ? "floatDemoAbout" : "liveWindow"));
  frame.toggleAttribute("data-demo", demo);
  root.replaceChildren(frame);
  drawIcons();
  readingSize("medium");

  const drawTranscript = transcriptDrawer(transcript);
  const drawSummary = summaryDrawer(summaryBody);
  // The people of the summary are chips here, too. The window only reads, so they are not buttons.
  const people = createPeople({ translate: t });
  const follow = followEnd(transcriptScroll, transcript, endButton);

  // --- Drawing -----------------------------------------------------------------------------------------------------

  function seconds(): number {
    const recording = model.recording;
    if (!recording) return 0;
    return recording.seconds + (recording.paused ? 0 : (Date.now() - readAt) / 1000);
  }

  /** What the transcription says about itself, when there is something to say. */
  function warning(): string {
    const recording = model.recording;
    if (ended || recording?.paused) return "";
    if (model.transcription === "unavailable") return "";
    const states: Partial<Record<TranscriptState, Message>> = { loading: "liveStateLoading", behind: "liveStateBehind", unavailable: "liveStateUnavailable", improving: "meetingFinishImproving" };
    const state = model.transcription ? states[model.transcription] : undefined;
    if (state) return t(state);
    const code = recording?.warning;
    return code && code in messages.en ? t(code as Message) : "";
  }

  /** The reason behind the indicator, which shows when the pointer rests on it. */
  function reasonOf(kind: Indicator): string {
    if (kind === "failed") {
      const why = model.summaryFailed ? t(failureKey(model.summaryCode)) : formatWords({ working: false, code: model.formatCode }, t);
      return fill(t("floatFailedPress"), { reason: why });
    }
    if (kind === "working") return model.stage ? stageWords(model.stage, t) : t("liveStageSending");
    if (kind === "fixing") return t("liveFormatting");
    return t("liveQueued");
  }

  function drawSpeech(): void {
    const current = choosing?.engine ?? engineOf(model.recording?.speechModel);
    // Only models that are on this device, and only when there is something to choose between.
    const shown = engines.length > 1;
    setHidden(speechRow, !shown);
    if (!shown) return;
    const key = engines.join();
    if (speechGroup.dataset.engines !== key) {
      speechGroup.dataset.engines = key;
      fillSegments(speechGroup, { name: "speech" }, engines.map((engine): SegmentChoice => ({ value: engine, label: speechModelName(SPEECH_MODELS[engine]) })));
    }
    for (const button of speechGroup.querySelectorAll<HTMLElement>("[data-speech]")) button.setAttribute("aria-pressed", String(button.dataset.speech === current));
  }

  async function refreshEngines(): Promise<void> {
    engines = await bridge.speechModels().catch(() => engines);
    drawSpeech();
  }

  function render(): void {
    const recording = model.recording;
    const paused = !!recording?.paused;
    frame.dataset.size = layout.size;
    frame.dataset.look = layout.look ?? "plain";
    frame.dataset.paused = String(paused);
    frame.dataset.ended = String(ended);
    frame.style.setProperty("--float-glass", String(layout.opacity / 100));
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
    fadeText(recordingWord, ended ? t("liveSavedDone") : paused ? t("livePausedListening") : "");
    // The marked lines keep their highlight; a line is marked from the button that its hover shows.
    const marked = markedIds(model.segments.values(), model.marks, model.marked);
    drawTranscript(model.turns, {
      translate: t, names: model.names, marked, onMark: ended ? undefined : markLine,
      // The names that wait for a yes show with their answers; the names are not buttons here.
      proposals: model.proposals, identifying: t("floatIdentifying"), onAnswer: ended ? undefined : answer,
    });
    original.draw();
    setHidden(original.root, pane === "notes");
    const note = warning();
    if (note) fadeText(status, note);
    setHidden(status, note === "");
    audioPane = recording?.warning === "meetingsMicrophoneDenied" ? "microphone" : "audio";
    setHidden(audioSettings, (recording?.warning !== "meetingsAudioSilent" && recording?.warning !== "meetingsMicrophoneDenied") || paused);
    people.update(model.peopleData);
    drawSummary(model.summary, t, t("liveEmptySummary"), people);

    // The summary work: one indicator in the bar, and the button and the lines of the strip and of the column.
    const working = model.working.running || model.working.final;
    const summaryFailed = model.summaryFailed && !working && !model.queued;
    const formatFailed = model.formatCode !== null && !model.working.format;
    const kind = ended ? null : indicatorOf({ failed: summaryFailed || formatFailed, summarizing: working, correcting: model.working.format, queued: model.queued && !working });
    if (kind) {
      const reason = reasonOf(kind);
      indicator.dataset.kind = kind;
      indicator.dataset.tip = reason;
      indicator.setAttribute("aria-label", `${t(INDICATOR_WORDS[kind])}. ${reason}`);
      fadeText(indicatorWord, t(INDICATOR_WORDS[kind]));
    }
    indicator.dataset.shown = indicatorBox.dataset.shown = String(kind !== null);
    frame.dataset.indicator = kind ?? "";
    indicator.inert = kind === null;
    indicator.toggleAttribute("data-press", kind === "failed");
    const button = summaryButtonOf({ summarizing: working, queued: model.queued && !working, failed: summaryFailed, current: model.upToDate });
    // No engine streams its tokens: the step is said, and the bars shimmer (`floating.css`) instead of a share.
    const step = model.stage ? t(STEP_WORDS[stepOfStage(model.stage.stage)]) : t("stepSent");
    for (const control of [stripButton, columnButton]) control.draw(button);
    const since = model.summaryAt === null ? t("floatSummaryNone") : fill(t("floatSummaryAge"), { age: ago((Date.now() - model.summaryAt) / 1000) });
    const why = summaryFailed ? t(failureKey(model.summaryCode)) : "";
    const stage = working ? (model.stage ? stageWords(model.stage, t) : t("liveStageSending")) : "";
    setText(age, since);
    // The strip says the same in one line: the age, the stage that works, or why it failed.
    setText(stripText, summaryFailed ? why : working ? stage : since);
    stripText.dataset.failed = String(summaryFailed);
    if (working) {
      setText(stageText, stage);
      setText(stagePercent, step);
    }
    stageBox.set(working);
    if (summaryFailed) setText(failText, why);
    failBox.set(summaryFailed);
    summaryColumn.dataset.working = String(working || model.queued);
    original.root.dataset.size = layout.size;
    for (const button of paneGroup.querySelectorAll<HTMLElement>("[data-pane]")) button.setAttribute("aria-pressed", String(button.dataset.pane === pane));
    if (ended && !finished) {
      finished = true;
      if (pane === "notes") writing.finish();
    } else if (!ended) finished = false;

    for (const button of sizeGroup.querySelectorAll<HTMLElement>("[data-view]")) button.setAttribute("aria-pressed", String(button.dataset.view === layout.size));
    correction.input.checked = liveFormat;
    slider.value = String(layout.opacity);
    amount.value = `${layout.opacity} %`;
    slider.setAttribute("aria-valuetext", amount.value);
    drawSpeech();
    pauseButton.dataset.tipKey = paused ? "liveResume" : "livePause";
    pauseButton.dataset.paused = String(paused);
    for (const button of [pauseButton, stopButton]) button.disabled = ended || !recording;
    setHidden(saved, !ended);
    // The window closes a few seconds after the end: it fades during the last of them (`float-leave`).
    if (ended && frame.dataset.leaving === undefined) frame.dataset.leaving = "";
    else if (!ended) delete frame.dataset.leaving;
    setText(savedText, model.summary && !model.summary.live ? t("liveSavedDone") : t("liveSaved"));
    drawIcons();
    // Every tip and name follows the language.
    for (const control of frame.querySelectorAll<HTMLElement>("[data-tip-key]")) {
      const label = t(control.dataset.tipKey as Message);
      if (control.getAttribute("aria-label") !== label) control.setAttribute("aria-label", label);
      if (control.dataset.tip !== label) control.dataset.tip = label;
    }
  }

  // --- Controls ----------------------------------------------------------------------------------------------------

  /** Moves to a size. The columns fade out, the window glides to its new size (the system's animation, about a fifth of a
   * second), and the columns of the new size fade in. An open menu stays open: the pill grows for it. */
  async function choose(size: FloatingSize): Promise<void> {
    if (size === layout.size || reshaping) return;
    reshaping = true;
    const glide = !reducedMotion.matches;
    const before = layout;
    try {
      if (glide) {
        frame.dataset.swapping = "";
        await wait(durations.fadeOut);
      }
      layout = { ...layout, size, menu: popover.isOpen() && size === "minimal" };
      render();
      layout = { ...(await bridge.setWindow({ size, menu: popover.isOpen() })), look: layout.look };
      // The notes are not in the pill: the editor lets go there, and takes the window back when a larger size returns.
      if (pane === "notes" && !ended) {
        if (size === "minimal") writing.leave();
        else if (before.size === "minimal") void writing.enter();
      }
      if (glide) await wait(RESHAPE_MS + SETTLE_MS);
    } catch (error) {
      layout = before;
      throw error;
    } finally {
      delete frame.dataset.swapping;
      reshaping = false;
      render();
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

  /** Yes or no to the name that waits for a voice. A name that another voice already has joins the two, which the app asks about. */
  function answer(turn: Turn, name: string, yes: boolean): void {
    const meeting = model.meeting;
    if (!meeting || turn.speaker === null) return;
    const voice = turn.speaker;
    if (yes && [...model.names].some(([other, taken]) => other !== voice && taken.trim().toLowerCase() === name.trim().toLowerCase())) {
      open().catch(() => undefined);
      return;
    }
    bridge.answerName(meeting, voice, yes ? name : null).then(voices => model.voicesEvent({ kind: "voices", meeting, voices })).catch(() => {
      actionError = true;
      render();
    });
  }

  async function pause(): Promise<void> {
    const wants = !model.recording?.paused;
    // The window shows the new state at once, and the next read confirms it (or puts it back when the call failed).
    if (model.recording) {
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

  function changePane(next: "text" | "notes"): void {
    if (next === pane) return;
    if (pane === "notes") writing.leave();
    pane = next;
    only([textPane, writing.root], [next === "notes" ? writing.root : textPane]);
    if (next === "notes" && !ended && layout.size !== "minimal") void writing.enter();
    render();
  }

  async function open(): Promise<void> {
    await writing.flush();
    if (lastMeeting) await bridge.openInApp(lastMeeting);
  }

  // The failure of the indicator: in the pill it opens the standard size, where the reason and the retry are; in the
  // others it tries again.
  indicator.addEventListener("click", () => {
    if (indicator.dataset.kind !== "failed") return;
    if (layout.size === "minimal") void choose("compact").catch(() => undefined);
    else void refresh().catch(() => { actionError = true; render(); });
  });

  // --- State -------------------------------------------------------------------------------------------------------

  async function poll(): Promise<void> {
    const recording = await bridge.recording();
    readAt = Date.now();
    if (recording) {
      const changed = lastMeeting !== recording.id;
      lastMeeting = recording.id;
      if (ended || changed) {
        // A new recording while the old one's end still shows: start over.
        ended = false;
        changePane("text");
        const state = await bridge.live();
        liveFormat = state.liveFormat ?? liveFormat;
        model.load(state);
      }
    } else if (lastMeeting) {
      ended = true;
    }
    choosing = pendingChoice(choosing, recording, Date.now());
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
    if (event.button !== 0 || !(event.target instanceof Element) || event.target.closest("button, a, input, .float-scroll, .float-grip, .float-menu, .float-indicator")) return;
    void bridge.drag().catch(() => {});
  });
  frame.addEventListener("pointerenter", () => frame.setAttribute("data-hover", ""));
  frame.addEventListener("pointerleave", () => frame.removeAttribute("data-hover"));
  frame.addEventListener("pointermove", () => frame.setAttribute("data-hover", ""), { passive: true });

  // The glass of the panel follows the slider at once; the app keeps the number for the next recording. Presses that come
  // while one is on its way are folded into the last.
  let applied = 100;
  let sending = false;
  slider.addEventListener("input", async () => {
    layout = { ...layout, opacity: slider.valueAsNumber };
    frame.style.setProperty("--float-glass", String(layout.opacity / 100));
    amount.value = `${layout.opacity} %`;
    if (sending) return;
    sending = true;
    try {
      while (applied !== layout.opacity) {
        const next = layout.opacity;
        await bridge.setOpacity(next);
        applied = next;
      }
    } catch {
      layout = { ...layout, opacity: applied };
      actionError = true;
      render();
    } finally {
      sending = false;
    }
  });

  model.onChange(render);

  async function start(): Promise<void> {
    mountSegments();
    const state = await bridge.live();
    layout = { ...state.window };
    applied = layout.opacity;
    liveFormat = state.liveFormat ?? false;
    model.load(state);
    lastMeeting = state.recording?.id ?? lastMeeting;
    await bridge.subscribe({
      transcript: event => model.transcript(event),
      summary: event => model.summaryEvent(event),
      // The floating window shows the names that the person gave and the ones that wait for a yes. It never shows a popover or a picture.
      voices: event => model.voicesEvent(event),
      window: next => {
        layout = { ...layout, look: next.look, opacity: next.opacity };
        render();
      },
    });
    void refreshEngines();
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
const size = query.get("size");
const bridge = createBridge({
  demo,
  marker: (globalThis as { __lwSampleMarker?: string }).__lwSampleMarker,
  window: size === "expanded" || size === "compact" || size === "minimal" ? { size } : {},
});
void mountFloating(document.getElementById("floating")!, bridge, language, demo).start();
