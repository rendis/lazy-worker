import "./meeting-live.css";
import { createBridge, type Bridge } from "./meeting-bridge";
import { collapse, fill, h, icon, labels, setAttribute, setText } from "../ui/dom";
import {
  ago, appName, clock, LiveModel, markedIds, meetingTitle, originalToggle, progressDrawer, screenWords, speakerName, summaryDrawer, transcriptDrawer, type LiveRecording, drawLevel
} from "./meeting-live";
import { tabset } from "../ui/tabs";
import { actionButton, iconButton, suggestionBar, tip } from "../ui/ui";
import { messages, type Language, type Message } from "../i18n/messages";
import { desktop } from "../bridge/desktop";
import { mountVoicePopover, pictureCaption, pictureViewer, quotesOf } from "./meeting-voices";
import { only, setHidden } from "../ui/motion";

/**
 * The live view of the panel (storytelling section 6): the transcript on the left, the running summary on the right
 * and the person's notes as its other tab, and a divider to drag between them. The panes fill the height of the area
 * by layout (a flex column, no measured height), so nothing here needs the page to scroll: each pane scrolls inside itself.
 * The recording capsule (time, pause, Mark, floating window) is not in this view: the Meetings header carries it on its
 * title line, and the meeting's title and source line replace the view's title and description there. It shows in the Reuniones tab while a meeting
 * runs ("En curso"), and it never exists in a window that controls another device: a remote window gets no live text
 * (`getMeetingLive` is Local-only).
 *
 * The text of the meeting lives in `LiveModel`. The notes are the person's own text: they are saved to the vault a
 * moment after the person stops typing, and not anywhere else. Only the position of the divider is kept in the
 * browser's storage, as a number.
 */
type Host = {
  translate(key: Message): string;
  language(): Language;
  refreshIcons(): void;
  /** The recording state of this device, read again by the tool when it ends or starts. */
  recordingChanged(): void;
  fail(error: unknown): void;
  /** What the preview reads as the recording (the browser preview has no app). */
  previewRecording?: () => Promise<LiveRecording | null>;
  /** The words of the view header while a recording shows: the title of the meeting, and the program and microphone under it. `null` when it stops showing. */
  headline?(words: { title: string; source: string } | null): void;
};

const SPLIT_KEY = "lazy-worker-live-split";
/** The transcript takes this share of the width at first, and at least and at most this much when the person drags. */
const SPLIT = { start: 0.56, least: 0.3, most: 0.75 };
const NOTES_DELAY = 1200;
const POLL_MS = 2000;

function savedSplit(): number {
  try {
    const value = Number(localStorage.getItem(SPLIT_KEY));
    return value >= SPLIT.least && value <= SPLIT.most ? value : SPLIT.start;
  } catch {
    return SPLIT.start;
  }
}

const HINT_KEY = "lazy-worker.meetings.nameHintSeen";

export function mountLiveView(host: Host, bridge: Bridge = createBridge({ recording: host.previewRecording })) {
  const t = host.translate;
  const { bind, track, retranslate: retranslateWords } = labels(t);
  const model = new LiveModel();
  let hintSeen = (() => {
    try {
      return localStorage.getItem(HINT_KEY) === "1";
    } catch {
      return false;
    }
  })();
  let readAt = Date.now();
  let shown = false;
  let poller = 0;
  let unsubscribe: (() => void) | undefined;
  let notesTimer = 0;
  let notesDirty = false;
  let markedUntil = 0;

  // --- The capsule -------------------------------------------------------------------------------------------------

  const dot = h("span", { class: "live-dot", "aria-hidden": "true" });
  const timer = h("time", { class: "live-time" });
  const title = h("span", { class: "live-title", role: "status" }, dot, timer);

  /** A button with an icon and a word, as the header actions of the app draw them. */
  function action(glyph: string, key: Message, run: () => Promise<void>): { root: HTMLButtonElement; word: HTMLElement } {
    const label = bind(h("span", {}), key);
    const root = actionButton({ icon: glyph, label, class: "live-action" });
    root.addEventListener("click", () => {
      run().catch((error: unknown) => host.fail(error));
    });
    return { root, word: label };
  }

  /** The words of a button that says more in its tip: a hover or the keyboard focus opens it. */
  const withTip = (button: HTMLElement, key: Message) => tip({ textKey: key }, button);

  // The words of Mark are its tip and its label: in the capsule it is an icon, as pause and the window are.
  const mark = action("bookmark", "liveMarkWord", async () => {
    await bridge.mark();
    model.mark(Math.round(seconds() * 1000));
    markedUntil = Date.now() + 1600;
    render();
    setTimeout(render, 1700);
  });
  // Pause and resume are universal icons: an icon button with a tip that follows the state.
  const pauseControl = iconButton({ icon: "pause", label: t("livePause"), class: "live-pause" });
  const pauseButton = pauseControl.button;
  pauseButton.append(icon("play"));
  const pauseTip = pauseControl.root;
  pauseButton.addEventListener("click", () => {
    (async () => {
      await bridge.pause(!model.recording?.paused);
      await poll();
    })().catch((error: unknown) => host.fail(error));
  });
  const windowControl = iconButton({ icon: "picture-in-picture-2", label: t("liveShowWindow"), class: "live-window-button" });
  track(() => windowControl.setLabel(t("liveShowWindow")));
  windowControl.button.addEventListener("click", () => {
    bridge.show().catch((error: unknown) => host.fail(error));
  });
  const windowTip = windowControl.root;
  windowTip.dataset.tipText = "liveShowWindow";
  mark.root.classList.add("live-mark");
  const capsule = h("div", { class: "live-capsule", hidden: true }, title, h("span", { class: "live-actions" }, pauseTip, withTip(mark.root, "liveMark"), windowTip));

  // The title that the summary proposes: the person accepts it or edits it. It never changes the title by itself.
  const suggestInput = h("input", { class: "voice-input live-suggest-input", type: "text", maxlength: "300", autocomplete: "off", spellcheck: "true", hidden: true, });
  bind(suggestInput, "liveTitleEdit", "aria-label");
  const suggestSave = actionButton({ icon: "check", label: bind(h("span", {}), "liveTitleSave"), tone: "primary", attributes: { hidden: true } });
  const bar = suggestionBar({ accept: bind(h("span", {}), "liveTitleAccept"), edit: bind(h("span", {}), "liveTitleEdit"), before: [suggestInput], after: [suggestSave], class: "live-suggest" });
  const { text: suggestText, accept: suggestAccept, edit: suggestEdit } = bar;
  const suggestBox = collapse(bar.root);
  /** The suggestion that the person answered, so it does not show again while the next read still carries it. */
  let settledTitle: string | null = null;
  let editingTitle = false;
  const settle = (value: string) => {
    if (!model.meeting) return;
    settledTitle = model.recording?.suggestedTitle ?? null;
    editingTitle = false;
    bridge.setTitle(model.meeting, value).then(() => poll()).catch((error: unknown) => host.fail(error));
    render();
  };
  suggestAccept.addEventListener("click", () => {
    const suggestion = model.recording?.suggestedTitle;
    if (suggestion) settle(suggestion);
  });
  suggestEdit.addEventListener("click", () => {
    editingTitle = true;
    suggestInput.value = model.recording?.suggestedTitle ?? "";
    render();
    suggestInput.focus({ preventScroll: true });
    suggestInput.select();
  });
  suggestSave.addEventListener("click", () => {
    const value = suggestInput.value.replace(/\s+/g, " ").trim();
    if (value !== "") settle(value);
  });
  suggestInput.addEventListener("keydown", event => {
    if (event.key === "Enter") suggestSave.click();
    if (event.key === "Escape") {
      event.stopPropagation();
      editingTitle = false;
      render();
    }
  });

  // --- The panes ---------------------------------------------------------------------------------------------------

  const transcript = h("div", { class: "live-transcript", role: "log", "aria-live": "off" });
  const scroll = h("div", { class: "live-scroll" }, transcript);
  const listening = h("p", { class: "live-listening", role: "status" }, h("span", { class: "live-wave", "aria-hidden": "true" }, ...Array.from({ length: 7 }, () => h("span"))), h("span", {}));
  // A warning that has a place to go: System Settings, where the person allows the microphone or the audio of the meeting.
  const audioSettings = actionButton({ icon: "external-link", label: "", class: "live-audio-settings", attributes: { hidden: true } });
  bind(audioSettings.querySelector("span")!, "meetingsAudioSettings");
  let audioPane: "audio" | "microphone" = "audio";
  audioSettings.addEventListener("click", () => {
    (audioPane === "microphone" ? bridge.openPrivacy("microphone") : bridge.openAudioSettings()).catch((error: unknown) => host.fail(error));
  });
  // Why shared screens and names are read or not: the state of the watcher, with System Settings when its permission is missing.
  const screenText = h("span", {});
  const screenSettings = actionButton({ icon: "external-link", label: "", class: "live-audio-settings", attributes: { hidden: true } });
  bind(screenSettings.querySelector("span")!, "meetingsAudioSettings");
  screenSettings.addEventListener("click", () => {
    bridge.openPrivacy("screenRecording").catch((error: unknown) => host.fail(error));
  });
  const screenLine = h("p", { class: "live-screen", role: "status" }, icon("monitor"), screenText);
  const screenBox = collapse(h("div", { class: "live-screen-row" }, screenLine, screenSettings));
  // "Ver original": the formatted text or the words as written, for the lines that the formatting changed.
  const original = originalToggle(model, t);
  // The first time an unnamed voice shows, one line says how to name it. It goes once the person opens a name.
  const hintControl = iconButton({ icon: "x", label: t("liveHintDismiss"), class: "live-hint-dismiss" });
  track(() => hintControl.setLabel(t("liveHintDismiss")));
  const hintDismiss = hintControl.button;
  const nameHint = collapse(h("p", { class: "setting-note live-name-hint" }, icon("info"), bind(h("span"), "liveNameHint"), hintControl.root));
  const rememberHint = () => {
    hintSeen = true;
    try {
      localStorage.setItem(HINT_KEY, "1");
    } catch {
      // Without storage the line shows again next time.
    }
  };
  hintDismiss.addEventListener("click", () => {
    rememberHint();
    nameHint.set(false);
  });
  const left = h("section", { class: "live-pane", "aria-labelledby": "live-transcript-title" },
    h("div", { class: "live-pane-head" }, bind(h("h2", { id: "live-transcript-title" }), "liveTranscript"), original.root), nameHint.root, scroll, h("div", { class: "live-footer" }, listening, audioSettings, screenBox.root));

  const summaryBody = h("div", { class: "live-summary" });
  const age = h("span", { class: "live-age" });
  const refreshControl = iconButton({ icon: "sparkles", label: t("liveRefresh") });
  track(() => refreshControl.setLabel(t("liveRefresh")));
  const refresh = refreshControl.button;
  const askSummary = () => {
    if (model.meeting) bridge.refreshSummary(model.meeting).catch((error: unknown) => host.fail(error));
  };
  refresh.addEventListener("click", askSummary);
  const refreshTip = refreshControl.root;
  refreshTip.classList.add("live-refresh-tip");
  refreshTip.dataset.tipText = "liveRefresh";
  // The progress of "Actualizar resumen": the stage that the engine work reached, and a retry when it failed.
  const progress = progressDrawer(t, askSummary);
  const notes = h("textarea", { class: "live-notes", spellcheck: "true", });
  bind(notes, "liveNotesPlaceholder", "placeholder");
  bind(notes, "liveNotes", "aria-label");
  const notesState = h("span", { class: "live-notes-state", role: "status" });
  notes.addEventListener("input", () => {
    notesDirty = true;
    setText(notesState, "");
    window.clearTimeout(notesTimer);
    notesTimer = window.setTimeout(() => void flushNotes().catch((error: unknown) => host.fail(error)), NOTES_DELAY);
  });
  notes.addEventListener("blur", () => void flushNotes().catch((error: unknown) => host.fail(error)));
  // Summary and notes share the right column as two tabs, so the notes are always one press away and never under the page's fold.
  const summaryPanel = h("div", { class: "live-tab live-tab-summary" }, progress.root, h("div", { class: "live-scroll live-summary-scroll" }, summaryBody));
  const notesPanel = h("div", { class: "live-tab live-tab-notes" }, notes, notesState);
  const rightTabs = tabset({
    id: "live", label: t("liveSummaryLive"), labelKey: "liveSummaryLive", translate: t, natural: false, className: "live-tabs", initial: "summary",
    tabs: [
      { id: "summary", title: "liveTabSummary", panel: summaryPanel, icon: "list-checks" },
      { id: "notes", title: "liveTabNotes", panel: notesPanel, icon: "notebook-pen" },
    ],
    onSelect: id => {
      setHidden(refreshTip, id !== "summary");
      setHidden(age, id !== "summary");
      if (id === "notes") window.setTimeout(() => notes.focus({ preventScroll: true }), 320);
    },
  });
  const right = h("section", { class: "live-pane live-pane-right" },
    h("div", { class: "live-heading-row" }, rightTabs.bar, age, refreshTip),
    rightTabs.panels);
  bind(right, "liveSummaryLive", "aria-label");

  const divider = h("div", { class: "live-divider", role: "separator", "aria-orientation": "vertical", tabindex: "0" });
  bind(divider, "liveDivider", "aria-label");
  const panes = h("div", { class: "live-panes" }, left, divider, right);
  const root = h("div", { class: "live", hidden: true }, suggestBox.root, panes);
  bind(root, "liveInProgress", "aria-label");

  let split = savedSplit();
  const place = (value: number, keep = false) => {
    split = Math.min(SPLIT.most, Math.max(SPLIT.least, value));
    panes.style.setProperty("--split", `${(split * 100).toFixed(2)}%`);
    setAttribute(divider, "aria-valuenow", String(Math.round(split * 100)));
    if (keep) {
      try {
        localStorage.setItem(SPLIT_KEY, String(split));
      } catch {
        // The divider only goes back to its first place next time.
      }
    }
  };
  place(split);
  divider.addEventListener("pointerdown", event => {
    divider.setPointerCapture(event.pointerId);
    divider.dataset.dragging = "";
    const box = panes.getBoundingClientRect();
    const move = (at: PointerEvent) => place((at.clientX - box.left) / box.width);
    const end = () => {
      divider.removeEventListener("pointermove", move);
      divider.removeEventListener("pointerup", end);
      divider.removeEventListener("pointercancel", end);
      delete divider.dataset.dragging;
      place(split, true);
    };
    divider.addEventListener("pointermove", move);
    divider.addEventListener("pointerup", end);
    divider.addEventListener("pointercancel", end);
  });
  divider.addEventListener("keydown", event => {
    const step = event.key === "ArrowLeft" ? -0.03 : event.key === "ArrowRight" ? 0.03 : 0;
    if (step === 0) return;
    event.preventDefault();
    place(split + step, true);
  });

  // The list follows the newest turn unless the person scrolls back; it follows again when they stop touching it.
  let following = true;
  let touched = 0;
  const bottom = () => scroll.scrollHeight - scroll.clientHeight;
  for (const event of ["wheel", "pointerdown", "touchstart"] as const) scroll.addEventListener(event, () => { touched = Date.now(); }, { passive: true });
  scroll.addEventListener("scroll", () => {
    if (Date.now() - touched < 4000) following = bottom() - scroll.scrollTop < 24;
  });

  const drawTranscript = transcriptDrawer(transcript);
  // A voice is named from here too (mockup 03): the popover opens over the transcript, and the names come back as an event.
  const voices = mountVoicePopover({ translate: t, refreshIcons: host.refreshIcons, fail: host.fail }, left);
  const viewer = pictureViewer({ translate: t });
  const drawSummary = summaryDrawer(summaryBody);

  // --- State -------------------------------------------------------------------------------------------------------

  function seconds(): number {
    const recording = model.recording;
    return recording ? recording.seconds + (recording.paused ? 0 : (Date.now() - readAt) / 1000) : 0;
  }

  function render(): void {
    if (!shown) return;
    const recording = model.recording;
    setText(timer, clock(seconds()));
    // The header says which meeting this is and what it listens to; the capsule says it runs.
    host.headline?.({
      // The title is the vault's: one the person accepted or typed, else the recorder's "program and time".
      title: meetingTitle({ title: recording?.title ?? "", titleAuto: !recording?.title, app: recording?.app ?? null }, t),
      source: [appName(recording?.app) ?? t("liveFollowingAll"), recording?.input ? fill(t("liveMicrophone"), { name: recording.input }) : ""].filter(Boolean).join(" · "),
    });
    root.dataset.paused = String(!!recording?.paused);
    original.draw();
    drawTranscript(model.turns, {
      translate: t, names: model.names, marked: markedIds(model.segments.values(), model.marks), marks: model.marks, proposals: model.proposals,
      onVoice: (turn, head) => {
        const voice = turn.speaker;
        if (!voice || !model.meeting) return;
        rememberHint();
        voices.open(head, {
          meeting: model.meeting, voice, label: speakerName(voice, t, model.names), name: model.names.get(voice) ?? null,
          proposal: model.proposals.get(voice) ?? null, quotes: quotesOf(model.settledTurns, voice),
          applied: next => model.voicesEvent({ kind: "voices", meeting: model.meeting!, voices: next }),
        });
      },
      pictures: {
        list: model.pictures, url: picture => desktop.meetingPictureUrl(model.meeting ?? "", picture.id), caption: picture => pictureCaption(t, picture),
        open: picture => viewer.open(desktop.meetingPictureUrl(model.meeting ?? "", picture.id), pictureCaption(t, picture)),
      },
    });
    nameHint.set(!hintSeen && model.turns.some(turn => turn.speaker && turn.speaker !== "you" && !model.names.has(turn.speaker)));
    if (following) scroll.scrollTo({ top: bottom() });
    const paused = !!recording?.paused;
    const states: Record<string, Message> = { loading: "liveStateLoading", behind: "liveStateBehind", unavailable: "liveStateUnavailable" };
    // A warning of the recording (a closed lid with the built-in microphone) says so where the person is looking.
    const code = recording?.warning;
    const note = paused ? t("livePausedListening")
      : code && code in messages.en ? t(code as Message)
      : model.transcription && states[model.transcription] ? t(states[model.transcription])
      : recording ? [recording.app ? fill(t(recording.browser ? "liveFollowingBrowser" : "liveFollowing"), { app: recording.app }) : t("liveFollowingAll"),
          recording.input ? fill(t("liveMicrophone"), { name: recording.input }) : ""].filter(Boolean).join(" · ")
      : t("liveListening");
    setText(listening.lastElementChild as HTMLElement, note);
    audioPane = code === "meetingsMicrophoneDenied" ? "microphone" : "audio";
    setHidden(audioSettings, (code !== "meetingsAudioSilent" && code !== "meetingsMicrophoneDenied") || paused);
    // The screen watcher: why shared screens and names are read, or not. Nothing but the state and a program's name.
    const screen = screenWords(model.screen, t);
    if (screen !== "") setText(screenText, screen);
    screenBox.set(screen !== "");
    screenLine.dataset.state = model.screen.state;
    setHidden(screenSettings, model.screen.state !== "denied");
    // The title that the summary proposed.
    const suggestion = recording?.suggestedTitle && recording.suggestedTitle !== settledTitle ? recording.suggestedTitle : null;
    if (suggestion) setText(suggestText, fill(t("liveTitleSuggested"), { title: suggestion }));
    suggestBox.set(suggestion !== null);
    only([suggestText, suggestAccept, suggestEdit, suggestInput, suggestSave],
      editingTitle ? [suggestInput, suggestSave] : [suggestText, suggestAccept, suggestEdit]);
    listening.dataset.paused = String(paused || model.transcription === "unavailable");
    const working = model.working.running || model.working.final;
    refresh.disabled = working || !model.meeting;
    refresh.dataset.busy = String(working);
    progress.draw(model, working);
    setText(age, working ? t("liveUpdating") : model.summaryAt === null ? "" : fill(t("liveUpdated"), { age: ago((Date.now() - model.summaryAt) / 1000) }));
    // A narrow pane cuts the words with an ellipsis; the whole text is the tip.
    setAttribute(age, "title", age.textContent ?? "");
    if (drawSummary(model.summary, t, t("liveEmptySummary"))) host.refreshIcons();
    const pauseWords = t(paused ? "liveResume" : "livePause");
    pauseButton.dataset.paused = String(paused);
    pauseControl.setLabel(pauseWords);
    setText(mark.word, t(Date.now() < markedUntil ? "liveMarked" : "liveMarkWord"));
    mark.root.setAttribute("aria-label", mark.word.textContent ?? "");
    mark.root.dataset.done = String(Date.now() < markedUntil);
    for (const button of [mark.root, pauseButton]) button.disabled = !recording;
  }

  /** Saves the notes to the vault, when the person changed them. */
  async function flushNotes(): Promise<void> {
    window.clearTimeout(notesTimer);
    if (!notesDirty || !model.meeting) return;
    notesDirty = false;
    await bridge.saveNotes(model.meeting, notes.value);
    setText(notesState, t("liveNotesSaved"));
  }

  async function poll(): Promise<void> {
    const before = model.recording?.id ?? null;
    const recording = await bridge.recording();
    readAt = Date.now();
    model.setRecording(recording);
    if ((recording?.id ?? null) !== before) host.recordingChanged();
    if (!recording) await flushNotes().catch(() => {});
    render();
  }

  async function begin(): Promise<void> {
    const state = await bridge.live();
    model.load(state);
    readAt = Date.now();
    if (!notesDirty) notes.value = state.notes;
    unsubscribe = await bridge.subscribe({
      transcript: event => model.transcript(event),
      summary: event => {
        model.summaryEvent(event);
        // A new summary may carry a new title proposal: read it now, not at the next poll.
        if (event.kind === "summary") poll().catch(() => {});
      },
      window: () => {},
      picture: event => model.pictureEvent(event),
      voices: event => model.voicesEvent(event),
      // The waveform follows what the recording hears.
      level: level => drawLevel(listening.firstElementChild as HTMLElement, level),
    });
    following = true;
    render();
    window.clearInterval(poller);
    poller = window.setInterval(() => {
      poll().catch(() => {});
      if (!following && Date.now() - touched > 4000) {
        following = true;
        scroll.scrollTo({ top: bottom() });
      }
    }, POLL_MS);
  }

  function end(): void {
    window.clearInterval(poller);
    unsubscribe?.();
    unsubscribe = undefined;
  }

  model.onChange(render);
  setInterval(() => {
    if (shown) setText(timer, clock(seconds()));
  }, 1000);

  return {
    root,
    /** The recording capsule, which the Meetings header carries on its title line while a recording shows. */
    capsule,
    /** Shows the live view while a recording runs, and reads its lines. It stops listening when the recording is over. */
    async show(on: boolean): Promise<void> {
      if (on === shown) return;
      shown = on;
      setHidden(root, !on);
      setHidden(capsule, !on);
      if (on) {
        await begin();
        host.refreshIcons();
      } else {
        host.headline?.(null);
        await flushNotes().catch(() => {});
        end();
      }
    },
    retranslate(): void {
      retranslateWords();
      rightTabs.retranslate();
      render();
    },
  };
}
