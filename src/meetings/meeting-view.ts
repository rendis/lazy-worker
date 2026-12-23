import "./meeting-live.css";
import { createBridge, type Bridge } from "./meeting-bridge";
import { collapse, fill, h, icon, labels, setAttribute, setText } from "../ui/dom";
import {
  ago, appName, clock, followEnd, LiveModel, markedIds, meetingTitle, formatSwitch, progressDrawer, screenWords, speakerName, summaryDrawer, transcriptDrawer, type LiveRecording
} from "./meeting-live";
import { tabset } from "../ui/tabs";
import { moreMenu, type MenuChoice } from "../ui/menus";
import { engineOf, SPEECH_MODELS, speechModelName, type SpeechEngine } from "./speech-model";
import { actionButton, iconButton, suggestionBar, tip } from "../ui/ui";
import { messages, type Language, type Message } from "../i18n/messages";
import { desktop } from "../bridge/desktop";
import { readySpeech } from "../bridge/meeting-asr";
import { meetingParticipants } from "./meeting-participants";
import { formatWords } from "./summary-words";
import { mountVoicePopover, pictureCaption, pictureViewer, quotesOf } from "./meeting-voices";
import { createPeople } from "./speaker-chips";
import { fadeText, only, setHidden } from "../ui/motion";

/** The current recording has one document with personal notes above the live text and summary. */
type Host = {
  translate(key: Message): string;
  language(): Language;
  refreshIcons(): void;
  /** The recording state of this device, read again by the tool when it ends or starts. */
  recordingChanged(): void;
  notesChanged?(): void;
  fail(error: unknown): void;
  /** What the preview reads as the recording (the browser preview has no app). */
  previewRecording?: () => Promise<LiveRecording | null>;
  /** The words of the view header while a recording shows: the title of the meeting, and the program and microphone under it. `null` when it stops showing. */
  headline?(words: { title: string; source: string } | null): void;
  /** Leaves this page for the library; the recording goes on. */
  back(): void;
  /** Opens the table of the jobs, where the model of this device is downloaded. */
  openJobs?(from: HTMLElement): void;
  /** The summary or the live text is set to the model of this device, which is not downloaded yet. */
  /** Nobody writes the summaries yet. */
  engineUnset?(): boolean;
};

const NOTES_DELAY = 1200;
const POLL_MS = 2000;

const HINT_KEY = "lazy-worker.meetings.nameHintSeen";

export function mountLiveView(host: Host, bridge: Bridge = createBridge({
  recording: host.previewRecording,
  readNotes: async id => (await desktop.getMeeting(id)).notes,
  writeTitle: (id, title) => desktop.updateMeeting(id, { title }),
  pause: paused => desktop.pauseMeetingRecording(paused),
})) {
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
  let notesMeeting: string | undefined;
  let notesBase = "";
  let visibility = 0;
  type Draft = { fromFloating?: boolean; base: string; value: string; label: string; error?: "save" | "conflict"; write?: Promise<boolean>; copied?: string };
  const drafts = new Map<string, Draft>();
  let retryPending = false;

  // --- The capsule -------------------------------------------------------------------------------------------------

  const dot = h("span", { class: "live-dot", "aria-hidden": "true" });
  const timer = h("time", { class: "live-time" });
  const recordState = h("strong");
  const title = h("span", { class: "live-title" }, dot, recordState, timer);
  const source = h("span", { class: "meeting-live-source" }, icon("mic"), h("span"));

  const pauseWords = h("span", {}, t("livePause"));
  const pauseButton = actionButton({ icon: "pause", label: pauseWords, class: "live-pause meeting-live-pause" });
  pauseButton.prepend(icon("play"));
  pauseButton.addEventListener("click", () => {
    void bridge.pause(!model.recording?.paused).then(poll).catch(host.fail);
  });
  const stop = actionButton({ icon: "square", label: bind(h("span"), "liveStop"), tone: "danger", class: "meeting-live-stop" });
  const windowControl = iconButton({ icon: "picture-in-picture-2", label: t("liveShowWindow"), class: "live-window-button" });
  track(() => windowControl.setLabel(t("liveShowWindow")));
  windowControl.button.addEventListener("click", () => {
    bridge.show().catch((error: unknown) => host.fail(error));
  });
  const windowTip = windowControl.root;
  windowTip.dataset.tipText = "liveShowWindow";
  // The speech model: with two on this device it changes while recording, and the audio goes on while the other loads.
  let speechReady: SpeechEngine[] = [];
  const speechMenu = moreMenu({
    icon: "audio-lines", label: t("liveSpeechModel"), fail: host.fail, refreshIcons: host.refreshIcons,
    choices: () => speechReady.map((engine): MenuChoice => ({
      glyph: engineOf(model.recording?.speechModel) === engine ? "check" : "audio-lines",
      label: speechModelName(SPEECH_MODELS[engine]),
      run: () => desktop.setMeetingSpeechModel(engine).then(() => poll()),
    })),
  });
  track(() => speechMenu.setLabel(t("liveSpeechModel")));
  setHidden(speechMenu.root, true);
  /** Reads which speech models are on this device; the menu shows only when there are two to choose from. */
  async function readSpeech(): Promise<void> {
    speechReady = readySpeech(await desktop.getMeetingsState());
    if (shown) setHidden(speechMenu.root, speechReady.length < 2);
  }
  const capsule = h("div", { class: "meeting-live-controls" }, title, source,
    h("span", { class: "live-actions" }, pauseButton, stop, speechMenu.root, windowTip));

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
  // "To the newest": shown while the person reads back, so new lines never pull them down.
  const endControl = iconButton({ icon: "arrow-down", label: t("liveToEnd"), class: "live-end" });
  track(() => endControl.setLabel(t("liveToEnd")));
  const listening = h("p", { class: "live-listening", role: "status" });
  // A warning that has a place to go: System Settings, where the person allows the microphone or the audio of the meeting.
  const audioSettings = actionButton({ icon: "external-link", label: "", class: "live-audio-settings", attributes: { hidden: true } });
  bind(audioSettings.querySelector("span")!, "meetingsAudioSettings");
  let audioPane: "audio" | "microphone" = "audio";
  audioSettings.addEventListener("click", () => {
    (audioPane === "microphone" ? bridge.openPrivacy("microphone") : bridge.openAudioSettings()).catch((error: unknown) => host.fail(error));
  });
  // Why shared screens and names are read or not: the state of the watcher, with the way to allow it: System Settings, or
  // the window of the call again where the person chooses it.
  const screenText = h("span", {});
  const screenSettings = actionButton({ icon: "external-link", label: "", class: "live-audio-settings", attributes: { hidden: true } });
  bind(screenSettings.querySelector("span")!, "meetingScreenAllow");
  screenSettings.addEventListener("click", () => {
    bridge.openPrivacy("screenRecording").catch((error: unknown) => host.fail(error));
  });
  const screenLine = h("p", { class: "live-screen", role: "status" }, icon("monitor"), screenText);
  const screenBox = collapse(h("div", { class: "live-screen-row" }, screenLine, screenSettings));
  // The live text correction, quietly: while it works, when it failed, or when it is off because the local model is missing.
  const formatText = h("span", {});
  const formatLine = h("p", { class: "live-screen", role: "status" }, icon("type"), formatText);
  const formatOpen = actionButton({ icon: "hard-drive", label: "", class: "live-audio-settings", attributes: { hidden: true } });
  bind(formatOpen.querySelector("span")!, "liveFormatOpen");
  formatOpen.addEventListener("click", () => host.openJobs?.(formatOpen));
  const formatBox = collapse(h("div", { class: "live-screen-row" }, formatLine, formatOpen));
  // "Ver original": the formatted text or the words as written, for the lines that the formatting changed.
  const original = formatSwitch(model, t);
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
  const left = bind(h("section", { class: "live-pane" },
    nameHint.root, h("div", { class: "live-scroll-wrap" }, scroll, endControl.button), h("div", { class: "live-footer" }, listening, audioSettings, screenBox.root, formatBox.root)), "liveTranscript", "aria-label");

  const summaryBody = h("div", { class: "live-summary" });
  const age = h("span", { class: "live-age" });
  const refreshControl = iconButton({ icon: "sparkles", label: t("liveRefresh") });
  track(() => refreshControl.setLabel(t("liveRefresh")));
  const refresh = refreshControl.button;
  const askSummary = () => {
    if (!model.meeting) return;
    model.queue();
    bridge.refreshSummary(model.meeting).catch((error: unknown) => {
      model.unqueue();
      host.fail(error);
    });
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
  notes.disabled = true;
  notes.addEventListener("input", () => {
    const id = notesMeeting;
    if (!id) return;
    const recording = model.recording;
    const label = meetingTitle({ title: recording?.title ?? "", titleAuto: !recording?.title, app: recording?.app ?? null }, t);
    stageNotes(id, notesBase, notes.value, label);
    const draft = drafts.get(id);
    if (draft) draft.fromFloating = false;
    setText(notesState, "");
    window.clearTimeout(notesTimer);
    notesTimer = window.setTimeout(() => void writeDraft(id), NOTES_DELAY);
  });
  notes.addEventListener("blur", () => void flushNotes());
  const summaryPanel = h("div", { class: "live-tab live-tab-summary" }, progress.root, h("div", { class: "live-scroll live-summary-scroll" }, summaryBody));
  const notesPanel = h("section", { class: "meeting-live-notes" }, h("div", { class: "meeting-live-notes-head" },
    bind(h("h3"), "meetingLiveNotesTitle"), notesState), notes);
  const tabs = tabset({
    id: "meeting-live-text", label: t("liveInProgress"), labelKey: "liveInProgress", translate: t, natural: true, className: "meeting-line-tabs",
    tabs: [
      { id: "transcript", title: "liveTranscript", panel: left, icon: "audio-lines" },
      { id: "summary", title: "liveTabSummary", panel: summaryPanel, icon: "align-left" },
    ],
    onSelect: id => {
      setHidden(refreshTip, id !== "summary");
      setHidden(age, id !== "summary");
      setHidden(original.root, id !== "transcript");
    },
  });
  tabs.bar.toggleAttribute("data-fit", true);
  setHidden(refreshTip, true);
  setHidden(age, true);

  const retry = actionButton({ label: bind(h("span"), "meetingLiveRetry"), onClick: () => {
    if (!model.recording || retryPending) return;
    retryPending = true;
    retry.disabled = true;
    void desktop.retryMeetingTranscription(model.recording.id).then(() => poll()).catch(host.fail).finally(() => {
      retryPending = false;
      render();
    });
  } });
  const gapTitle = h("strong");
  const gap = collapse(h("div", { class: "meeting-live-gap" },
    h("div", { role: "status" }, gapTitle, bind(h("span"), "meetingLiveInterruptionNote")), retry));
  const partialText = h("p", { class: "setting-note meeting-live-partial", role: "status" });
  const partial = collapse(partialText);
  const titleInput = bind(h("input", { class: "meeting-live-title-input", maxlength: "300", autocomplete: "off", spellcheck: "true" }), "liveTitleEdit", "aria-label");
  const meetingHeading = h("h2", { class: "meeting-page-title" }, titleInput);
  let lastTitle = "";
  titleInput.addEventListener("blur", () => {
    const meeting = model.meeting;
    const value = titleInput.value.replace(/\s+/g, " ").trim();
    if (!meeting || !value || value === lastTitle) {
      titleInput.value = lastTitle;
      return;
    }
    const before = lastTitle;
    lastTitle = value;
    titleInput.value = value;
    titleInput.disabled = true;
    void bridge.setTitle(meeting, value).then(poll).catch((error: unknown) => {
      lastTitle = before;
      titleInput.value = before;
      host.fail(error);
    }).finally(() => { titleInput.disabled = false; });
  });
  titleInput.addEventListener("keydown", event => {
    if (event.key === "Enter") {
      event.preventDefault();
      titleInput.blur();
    } else if (event.key === "Escape") {
      event.stopPropagation();
      titleInput.value = lastTitle;
      titleInput.blur();
    }
  });
  // The way back, over the title, as in a saved meeting.
  const back = tip({ class: "live-back", textKey: "meetingsLiveBack" }, actionButton({ icon: "arrow-left", label: bind(h("span"), "docBack"), onClick: () => host.back() }));
  const root = h("div", { class: "live meeting-paper-scroll", hidden: true },
    h("div", { class: "meeting-paper meeting-live-paper" }, back, meetingHeading, capsule, suggestBox.root, gap.root, partial.root,
      notesPanel, h("div", { class: "live-heading-row" }, tabs.bar, original.root, age, refreshTip), tabs.panels));
  bind(root, "liveInProgress", "aria-label");
  const participants = meetingParticipants(host, root);
  refreshTip.after(participants.root);

  // The list follows the newest turn unless the person scrolls back; then it stays, and "to the newest" brings them back.
  const follow = followEnd(scroll, transcript, endControl.button);

  const drawTranscript = transcriptDrawer(transcript);
  // A voice is named from here too (mockup 03): the popover opens over the transcript, and the names come back as an event.
  const voices = mountVoicePopover({ translate: t, refreshIcons: host.refreshIcons, fail: host.fail }, left);
  const viewer = pictureViewer({ translate: t });
  const drawSummary = summaryDrawer(summaryBody);
  /** The popover that names a voice: the same from the transcript and from a chip of the summary. */
  function nameVoice(voice: string | null, from: HTMLElement): void {
    if (!voice || !model.meeting) return;
    rememberHint();
    voices.open(from, {
      meeting: model.meeting, voice, voiceState: model.voiceState, label: speakerName(voice, t, model.names), name: model.names.get(voice) ?? null,
      proposal: model.proposals.get(voice) ?? null, quotes: quotesOf(model.settledTurns, voice),
      applied: next => model.voicesEvent({ kind: "voices", meeting: model.meeting!, voices: next }),
    });
  }
  const people = createPeople({ translate: t, open: nameVoice });

  // --- State -------------------------------------------------------------------------------------------------------

  function seconds(): number {
    const recording = model.recording;
    return recording ? recording.seconds + (recording.paused ? 0 : (Date.now() - readAt) / 1000) : 0;
  }

  function render(): void {
    if (!shown) return;
    const recording = model.recording;
    setText(timer, clock(seconds()));
    const name = meetingTitle({ title: recording?.title ?? "", titleAuto: !recording?.title, app: recording?.app ?? null }, t);
    const sourceName = recording?.microphoneOnly ? t("meetingPrepMicSource")
      : appName(recording?.app) ? fill(t("meetingPrepAppSource"), { name: appName(recording?.app)! }) : t("meetingPrepAllSource");
    const input = recording?.input ? fill(t("liveMicrophone"), { name: recording.input }) : "";
    const sourceText = [sourceName, input].filter(Boolean).join(" · ");
    if (document.activeElement !== titleInput && !titleInput.disabled) {
      lastTitle = name;
      if (titleInput.value !== name) titleInput.value = name;
    }
    setText(source.lastElementChild as HTMLElement, sourceText);
    setAttribute(source, "title", sourceText);
    fadeText(recordState, t(recording?.paused ? "livePausedListening" : model.transcription === "unavailable" ? "meetingLiveInterruptedShort" : "meetingLiveRecording"));
    host.headline?.({ title: name, source: sourceText });
    root.dataset.paused = String(!!recording?.paused);
    original.draw();
    const id = model.meeting;
    participants.draw(id && recording ? {
      meeting: id, turns: model.settledTurns, voices: model.voiceState,
      applied: next => model.voicesEvent({ kind: "voices", meeting: id, voices: next }),
    } : null);
    drawTranscript(model.turns, {
      translate: t, names: model.names, marked: markedIds(model.segments.values(), model.marks, model.marked), onMark: markLine, pauses: recording?.pauses, proposals: model.proposals, pending: model.peopleData.pending,
      onVoice: (turn, head) => nameVoice(turn.speaker, head),
      pictures: {
        list: model.pictures, url: picture => desktop.meetingPictureUrl(model.meeting ?? "", picture.id), caption: picture => pictureCaption(t, picture),
        open: picture => viewer.open(desktop.meetingPictureUrl(model.meeting ?? "", picture.id), pictureCaption(t, picture)),
      },
    });
    nameHint.set(!hintSeen && model.turns.some(turn => turn.speaker && turn.speaker !== "you" && !model.names.has(turn.speaker)));
    const paused = !!recording?.paused;
    const states: Record<string, Message> = { loading: "liveStateLoading", behind: "liveStateBehind", unavailable: "liveStateUnavailable", improving: "meetingFinishImproving" };
    // A warning of the recording (a closed lid with the built-in microphone) says so where the person is looking.
    const code = recording?.warning;
    const note = model.transcription === "unavailable" ? "" : paused ? t("livePausedListening")
      : code && code in messages.en ? t(code as Message)
      : model.transcription && model.transcription !== "incomplete" && states[model.transcription] ? t(states[model.transcription])
      : model.turns.length ? "" : t("liveListening");
    setText(listening, note);
    setHidden(listening, note === "");
    audioPane = code === "meetingsMicrophoneDenied" ? "microphone" : "audio";
    setHidden(audioSettings, (code !== "meetingsAudioSilent" && code !== "meetingsMicrophoneDenied") || paused);
    // The screen watcher: why shared screens and names are read, or not. Nothing but the state and a program's name.
    const screen = screenWords(model.screen, model.pictures.length, t);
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
    const first = recording?.firstLossMs;
    const affected = first == null ? null : { time: clock(first / 1000) };
    setText(gapTitle, affected ? fill(t("meetingLiveMissingSince"), affected) : t("meetingLiveInterrupted"));
    setText(partialText, affected ? fill(t("meetingLiveMissingAt"), affected) : t("meetingLivePartialNote"));
    gap.set(model.transcription === "unavailable");
    retry.disabled = retryPending || !recording;
    partial.set((!!recording?.partial || model.transcription === "incomplete") && model.transcription !== "unavailable");
    const working = model.working.running || model.working.final;
    refresh.disabled = working || model.queued || !model.meeting;
    refresh.dataset.busy = String(working || model.queued);
    progress.draw(model, working);
    // The wait for an engine is said here, in a line of the page, and never over the text in a toast.
    const waitingEngine = host.engineUnset?.() === true && !model.working.format;
    const correcting = formatWords({ working: model.working.format, code: model.formatCode }, t) || (waitingEngine ? t("liveFormatOff") : "");
    if (correcting !== "") setText(formatText, correcting);
    formatBox.set(correcting !== "");
    setHidden(formatOpen, !host.openJobs || model.working.format || (model.formatCode !== "meetingsEngineUnset" && !waitingEngine));
    formatLine.dataset.state = model.formatCode && !model.working.format ? "failed" : "working";
    setText(age, model.queued && !working ? t("liveQueued") : working ? t("liveUpdating") : model.upToDate ? t("liveUpToDate") : model.summaryAt === null ? "" : fill(t("liveUpdated"), { age: ago((Date.now() - model.summaryAt) / 1000) }));
    // A narrow pane cuts the words with an ellipsis; the whole text is the tip.
    setAttribute(age, "title", age.textContent ?? "");
    people.update(model.peopleData);
    if (drawSummary(model.summary, t, t("liveEmptySummary"), people)) host.refreshIcons();
    fadeText(pauseWords, t(paused ? "liveResume" : "livePause"));
    pauseButton.dataset.paused = String(paused);
    pauseButton.disabled = !recording;
    stop.disabled = !recording;
  }

  /** Marks a line as important, or no longer: it shows at once, and goes back when the vault refuses. */
  function markLine(segment: number, marked: boolean): void {
    const meeting = model.meeting;
    if (!meeting) return;
    model.markLine(segment, marked);
    bridge.markLine(meeting, segment, marked).catch((error: unknown) => {
      model.markLine(segment, !marked);
      render();
      host.fail(error);
    });
  }

  function stageNotes(id: string, base: string, value: string, label: string): void {
    const draft = drafts.get(id);
    if (draft) {
      if (draft.base === value && !draft.write) {
        drafts.delete(id);
        host.notesChanged?.();
      } else draft.value = value;
    } else if (base !== value) drafts.set(id, { base, value, label });
  }

  // The main window stays mounted when the live view is hidden. Never replace an independent local draft.
  void desktop.onFloatingNotes(({ id, base, notes: value, error }) => {
    const draft = drafts.get(id);
    if (draft && !draft.fromFloating) return;
    if (error) {
      drafts.set(id, { base, value, label: t("meetingNotesTitle"), error: error === "meetingNotesConflict" ? "conflict" : "save", fromFloating: true });
    } else if (draft) drafts.delete(id);
    if (notesMeeting === id) {
      notesBase = error ? base : value;
      notes.value = value;
      fadeText(notesState, t(error ? "meetingNotesUnsaved" : "liveNotesSaved"));
    }
    host.notesChanged?.();
  });

  function writeDraft(id: string): Promise<boolean> {
    const draft = drafts.get(id);
    if (!draft) return Promise.resolve(true);
    if (draft.write) return draft.write;
    const write = async (): Promise<boolean> => {
      try {
        while (drafts.get(id) === draft) {
          const value = draft.value;
          await desktop.updateMeeting(id, { notes: value, expectedNotes: draft.base });
          if (drafts.get(id) !== draft) return false;
          draft.base = value;
          if (notesMeeting === id) notesBase = value;
          if (draft.value === value) {
            drafts.delete(id);
            if (notesMeeting === id) setText(notesState, t("liveNotesSaved"));
            return true;
          }
        }
        return false;
      } catch (error) {
        if (drafts.get(id) === draft) {
          draft.error = error === "meetingNotesConflict" ? "conflict" : "save";
          if (draft.error === "save") host.fail(error);
        }
        return false;
      } finally {
        draft.write = undefined;
        if (notesMeeting === id && draft.error && drafts.get(id) === draft) setText(notesState, t("meetingNotesUnsaved"));
        host.notesChanged?.();
      }
    };
    draft.write = write();
    return draft.write;
  }

  function flushNotes(): Promise<boolean> {
    window.clearTimeout(notesTimer);
    return notesMeeting ? writeDraft(notesMeeting) : Promise.resolve(true);
  }

  function detachNotes(): void {
    void flushNotes();
    notesMeeting = undefined;
    notesBase = "";
    notes.value = "";
    notes.disabled = true;
    setText(notesState, "");
  }

  async function poll(): Promise<void> {
    const version = visibility;
    const before = model.recording?.id ?? null;
    const recording = await bridge.recording();
    if (version !== visibility || !shown) return;
    const id = recording?.id ?? null;
    if (id !== before) {
      detachNotes();
      if (recording) {
        end();
        await begin(++visibility);
      }
      host.recordingChanged();
      if (recording) return;
    }
    readAt = Date.now();
    model.setRecording(recording);
    render();
  }

  async function begin(version: number): Promise<void> {
    const state = await bridge.live();
    if (version !== visibility || !shown) return;
    end();
    retryPending = false;
    model.load(state);
    readAt = Date.now();
    void readSpeech().catch(() => {});
    notesMeeting = state.recording?.id;
    const draft = notesMeeting ? drafts.get(notesMeeting) : undefined;
    notesBase = draft?.base ?? state.notes;
    notes.value = draft?.value ?? state.notes;
    notes.disabled = !notesMeeting;
    setText(notesState, draft?.error ? t("meetingNotesUnsaved") : "");
    const stopListening = await bridge.subscribe({
      transcript: event => {
        if (event.kind === "state" && event.state !== "loading") retryPending = false;
        model.transcript(event);
      },
      summary: event => {
        model.summaryEvent(event);
        // A new summary may carry a new title proposal: read it now, not at the next poll.
        if (event.kind === "summary") poll().catch(() => {});
      },
      window: () => {},
      picture: event => model.pictureEvent(event),
      voices: event => model.voicesEvent(event),
    });
    if (version !== visibility || !shown) {
      stopListening();
      return;
    }
    unsubscribe = stopListening;
    render();
    follow.reset();
    poller = window.setInterval(() => {
      poll().catch(() => {});
    }, POLL_MS);
  }

  function end(): void {
    participants.draw(null);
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
    stop,
    saveNotes: flushNotes,
    stageNotes,
    writeDraft,
    pendingNotes: (id: string) => drafts.has(id),
    /** A manual lock can proceed once each draft was saved or explicitly copied. */
    async saveAllNotes(): Promise<boolean> {
      await Promise.all([...drafts.keys()].map(writeDraft));
      return [...drafts.values()].every(draft => draft.value === draft.copied);
    },
    copiedDraft(id: string, value: string): void {
      const draft = drafts.get(id);
      if (draft?.value === value) draft.copied = value;
    },
    noteDrafts: () => [...drafts].flatMap(([id, draft]) => draft.error ? [{ id, label: draft.label, error: draft.error }] : []),
    noteDraft: (id: string) => drafts.get(id)?.value,
    forgetNotes(): void {
      drafts.clear();
      visibility += 1;
      end();
      detachNotes();
      model.notes = "";
      host.notesChanged?.();
    },
    /** Shows the live view while a recording runs, and reads its lines. It stops listening when the recording is over. */
    async show(on: boolean): Promise<void> {
      if (on === shown) return;
      shown = on;
      const version = ++visibility;
      setHidden(root, !on);
      if (on) {
        await begin(version);
        if (version === visibility) host.refreshIcons();
      } else {
        host.headline?.(null);
        detachNotes();
        end();
      }
    },
    /** Shows the floating window, so the meeting stays in sight while the person browses the library. */
    async float(): Promise<void> {
      await bridge.show();
    },
    retranslate(): void {
      retranslateWords();
      tabs.retranslate();
      render();
    },
  };
}
