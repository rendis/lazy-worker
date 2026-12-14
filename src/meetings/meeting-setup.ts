import { desktop, type MeetingEngine, type MeetingModelKind, type MeetingPlan, type MeetingsSettings, type MeetingsState, type ProviderServerState } from "../bridge/desktop";
import { formatBytes } from "../bridge/files";
import { speechModels } from "../bridge/meeting-asr";
import type { Message } from "../i18n/messages";
import { anyIcon } from "../ui/cards";
import { fill, h, icon, labels, setText } from "../ui/dom";
import { hideNow, setHidden, swap } from "../ui/motion";
import { actionButton, choiceCard, confirmInline, iconButton, progressBar, selectField, settingRow, switchControl } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { planGlyph } from "./meetings-engine";
import { setSlot } from "./meetings-models";

type Host = {
  translate(key: Message): string;
  language(): string;
  settings(): MeetingsSettings;
  state(): MeetingsState | undefined;
  servers(): ProviderServerState[];
  /** A server that a summary can use: it has its key, or needs none. */
  usable(server: ProviderServerState): boolean;
  change(apply: (current: MeetingsSettings) => MeetingsSettings): void;
  /** Uses an engine for the formatting and the summary. A server used for the first time asks its model in its window. */
  useEngine(engine: MeetingEngine | { kind: "provider"; server: string }, from: HTMLElement): void;
  signIn(from: HTMLElement, plan: MeetingPlan): void;
  addProvider(from: HTMLElement): void;
  myVoice(from: HTMLElement): Promise<void>;
  hasMyVoice(): boolean;
  refresh(): Promise<void>;
  refreshIcons(): void;
  enabled(): boolean;
  fail(error: unknown): void;
};

type Step = "languages" | "transcription" | "summaries" | "extras" | "done";
const steps: readonly Step[] = ["languages", "transcription", "summaries", "extras", "done"];
const stepInfo: Record<Step, { name: Message; glyph: string; title: Message; lead: Message }> = {
  languages: { name: "setupStepLanguages", glyph: "languages", title: "setupLanguagesTitle", lead: "setupLanguagesLead" },
  transcription: { name: "setupStepTranscription", glyph: "audio-lines", title: "setupTranscriptionTitle", lead: "setupTranscriptionLead" },
  summaries: { name: "setupStepSummaries", glyph: "sparkles", title: "setupSummariesTitle", lead: "setupSummariesLead" },
  extras: { name: "setupStepExtras", glyph: "puzzle", title: "setupExtrasTitle", lead: "setupExtrasLead" },
  done: { name: "setupStepDone", glyph: "list-checks", title: "setupDoneTitle", lead: "setupDoneLead" },
};

/**
 * The guided setup of Meetings: a window of one size, its steps listed at its side with what each holds now (any step
 * opens with a press), one question a step with its options told in plain words (whether it needs internet, what it
 * downloads), and the way back and forward together at its foot. It changes the same settings as the Settings of
 * Meetings, at once, so it can be opened again whenever the person wants to change something.
 */
export function mountSetup(host: Host) {
  const t = host.translate;
  const { bind, retranslate } = labels(t);
  const shell = document.getElementById("meetings-setup-window")!;
  const body = document.getElementById("meetings-setup-body")!;
  const size = (bytes: number) => formatBytes(bytes, host.language());
  const settings = () => host.settings();
  const models = () => host.state()?.models;
  let step: Step = "languages";
  /** The steps the person has seen in this opening: they carry their check. */
  const seen = new Set<Step>();

  // --- The side: every step, what it holds now, and where the person is -------------------------------------------
  const name = bind(h("h2", { class: "meetings-setup-name", id: "meetings-setup-name" }), "setupTitle");
  const railSteps = steps.map((id, at) => {
    const mark = h("span", { class: "meetings-setup-dot", "aria-hidden": "true" });
    const words = bind(h("span", { class: "meetings-setup-step-name" }), stepInfo[id].name);
    const value = h("span", { class: "meetings-setup-step-value" });
    const button = h("button", { type: "button", class: "meetings-setup-step" }, mark, h("span", { class: "meetings-setup-step-text" }, words, value));
    button.addEventListener("click", () => show(id));
    return { id, at, button, mark, value };
  });
  const saved = h("p", { class: "meetings-setup-saved" }, h("span", { class: "meetings-setup-check" }, icon("circle-check")), bind(h("span"), "setupSavedAtOnce"));
  const rail = h("nav", { class: "meetings-setup-rail", "aria-labelledby": name.id },
    h("div", { class: "meetings-setup-brand" }, icon("wand-sparkles"), name),
    h("div", { class: "meetings-setup-list" }, ...railSteps.map(entry => entry.button)), saved);

  // --- The question: its step, its title and lead, and its options ---------------------------------------------------
  const close = iconButton({ icon: "x", label: t("close"), tip: false, attributes: { id: "meetings-setup-close", "data-label": "close" } }).button;
  const eyebrowIcon = h("span", { class: "meetings-setup-eyebrow-icon", "aria-hidden": "true" });
  const eyebrowText = h("span");
  const heading = h("h3", { class: "meetings-setup-title", tabindex: "-1" });
  const lead = h("p", { class: "meetings-setup-lead" });
  const pages = h("div", { class: "meetings-setup-pages" });
  const content = h("div", { class: "meetings-setup-content" },
    h("div", { class: "meetings-setup-eyebrow" }, eyebrowIcon, eyebrowText), heading, lead, pages);

  // --- The foot: back and forward together, each naming the step it leads to, and the progress between them --------
  const backWords = h("span");
  const back = actionButton({ icon: "arrow-left", label: [h("span", { class: "meetings-setup-nav-word" }, bind(h("span"), "setupBack")), backWords] });
  const nextWords = h("span");
  const next = actionButton({ tone: "primary", trailing: "arrow-right", label: [h("span", { class: "meetings-setup-nav-word" }, bind(h("span"), "setupNextWord")), nextWords] });
  const finish = actionButton({ tone: "primary", icon: "check", label: bind(h("span"), "setupFinish") });
  const dots = h("span", { class: "meetings-setup-dots", "aria-hidden": "true" }, ...steps.map(() => h("i")));
  const backSlot = h("span", { class: "meetings-setup-foot-start" }, back);
  const foot = h("div", { class: "meetings-setup-foot" }, backSlot, dots,
    h("span", { class: "meetings-setup-foot-end" }, next, finish));
  body.append(rail, h("div", { class: "meetings-setup-main" }, h("div", { class: "meetings-setup-top" }, close), content, foot));
  const dialog = mountWindow(shell, close);

  /** A model's state: ready, how far its download is, or its size to download. */
  function modelWords(kinds: MeetingModelKind[]): { ready: boolean; text: string; missing: number } {
    const list = kinds.map(kind => models()?.[kind]).filter(model => model !== undefined);
    if (!list.length) return { ready: false, text: "", missing: 0 };
    if (list.every(model => model.status === "ready")) return { ready: true, text: t("meetingPrepReady"), missing: 0 };
    const bytes = list.reduce((sum, model) => sum + model.bytes, 0);
    const done = list.reduce((sum, model) => sum + (model.status === "ready" ? model.bytes : model.done), 0);
    const percent = Math.floor(100 * done / Math.max(1, bytes));
    if (list.some(model => model.status === "downloading")) return { ready: false, text: fill(t("meetingPrepProgress"), { percent }), missing: bytes - done };
    if (list.some(model => model.status === "paused")) return { ready: false, text: fill(t("meetingPrepPaused"), { percent }), missing: bytes - done };
    return { ready: false, text: fill(t("setupDownloadSize"), { size: size(bytes - done) }), missing: bytes - done };
  }

  /** The state of a model in words, with its check when it is here. */
  function stateLine() {
    // The check sits in a span of its own: the icon is drawn over its placeholder, which a reference would lose.
    const mark = h("span", { class: "meetings-setup-check" }, icon("check"));
    const words = h("span");
    const root = h("span", { class: "meetings-setup-state" }, mark, words);
    return { root, set(state: { ready: boolean; text: string }): void { setText(words, state.text); setHidden(mark, !state.ready); root.dataset.ready = String(state.ready); } };
  }

  /**
   * The download of some models in its place: its state in words, then one place for its action that only crossfades,
   * so nothing beside it moves: Download while it is not here, or Pause (Resume once paused) with Cancel while it runs.
   * Cancel asks over the row (`.meetings-row-ask`), so the row keeps its height. `draw(false)` leaves only `idle`.
   */
  function fetcher(kinds: () => MeetingModelKind[]) {
    const state = stateLine();
    state.root.classList.add("meetings-fade");
    const pause = iconButton({ icon: "pause", label: t("meetingPrepPause") });
    const resume = iconButton({ icon: "play", label: t("meetingsModelResume") });
    const getWords = h("span");
    const get = actionButton({ icon: "download", label: getWords, class: "meetings-fade" });
    const status = () => kinds().map(kind => [kind, models()?.[kind].status] as const);
    const send = (want: string[], act: (kind: MeetingModelKind) => Promise<void>) =>
      void Promise.all(status().filter(([, value]) => value !== undefined && want.includes(value)).map(([kind]) => act(kind))).then(() => host.refresh()).catch(host.fail);
    pause.button.addEventListener("click", () => send(["downloading"], desktop.pauseMeetingModel));
    get.addEventListener("click", () => send(["missing", "paused"], desktop.downloadMeetingModel));
    resume.button.addEventListener("click", () => send(["paused"], desktop.downloadMeetingModel));
    const askWords = h("span");
    const yesWords = h("span");
    const ask = confirmInline({
      question: askWords, yes: yesWords, yesIcon: "circle-x", class: "meetings-row-ask meetings-fade",
      onYes: () => { setSlot(ask.root, false); send(["downloading", "paused"], desktop.cancelMeetingModel); },
      onNo: () => setSlot(ask.root, false),
    });
    setSlot(ask.root, false);
    const cancel = iconButton({ icon: "x", label: t("meetingsModelCancel"), onClick: () => {
      const done = kinds().reduce((sum, kind) => sum + (models()?.[kind].done ?? 0), 0);
      setText(askWords, fill(t("meetingsModelCancelAsk"), { size: size(done) }));
      setText(yesWords, t("meetingsModelCancelYes"));
      setSlot(ask.root, true);
      ask.no.focus();
    } });
    for (const control of [pause.root, resume.root]) control.classList.add("meetings-fade");
    const running = h("span", { class: "meetings-fade meetings-setup-running" }, h("span", { class: "meetings-stack" }, pause.root, resume.root), cancel.root);
    const root = h("span", { class: "meetings-setup-fetch" }, state.root, h("span", { class: "meetings-stack" }, get, running), ask.root);
    return {
      root,
      draw(active: boolean, idle = ""): void {
        const now = status().map(([, value]) => value);
        const moving = now.includes("downloading");
        const paused = !moving && now.includes("paused");
        const words = modelWords(kinds());
        const shown = !active ? { ready: false, text: idle } : words.ready || moving || paused ? words : { ready: false, text: idle };
        state.set(shown);
        setSlot(state.root, shown.text !== "");
        setText(getWords, t("meetingsDownload"));
        pause.setLabel(t("meetingPrepPause"));
        resume.setLabel(t("meetingsModelResume"));
        cancel.setLabel(t("meetingsModelCancel"));
        setSlot(get, active && !words.ready && !moving && !paused && now.length > 0);
        setSlot(running, active && (moving || paused));
        setSlot(pause.root, moving);
        setSlot(resume.root, paused);
        if (!active || !(moving || paused)) setSlot(ask.root, false);
      },
    };
  }

  /** A tag of a card whose words come from a key. */
  const tag = (key: Message, glyph: string, tone?: "good" | "download") => ({ label: bind(h("span"), key), icon: glyph, tone });

  // --- 1. Languages and your voice ------------------------------------------------------------------------------------
  const languageCards = ([
    ["auto", "languages", "setupLanguageAuto", "setupLanguageAutoNote", "setupTagTwo"],
    ["es", "message-circle", "meetingsLanguageEs", "setupLanguageOneNote", "setupTagPrecise"],
    ["en", "message-circle", "meetingsLanguageEn", "setupLanguageOneNote", "setupTagPrecise"],
  ] as const).map(([value, glyph, title, note, label]) => {
    const card = choiceCard({ icon: glyph, title: bind(h("span"), title), note: bind(h("span"), note), tags: [tag(label, value === "auto" ? "repeat" : "check")] });
    card.root.addEventListener("click", () => host.change(current => ({ ...current, spokenLanguage: value })));
    return { value, card };
  });
  const voiceState = stateLine();
  const voiceWords = bind(h("span"), "setupVoiceRecord");
  const voiceButton = actionButton({ icon: "mic", label: voiceWords });
  voiceButton.addEventListener("click", () => void host.myVoice(voiceButton).catch(host.fail));
  const voiceRow = settingRow({
    icon: "user-round", label: bind(h("span"), "setupVoice"), note: bind(h("span", { class: "setting-note" }), "setupVoiceNote"),
    control: h("span", { class: "meetings-end" }, voiceState.root, voiceButton), class: "meetings-row meetings-setup-row",
  });
  const languagesPage = h("div", { class: "meetings-setup-page" },
    h("div", { class: "meetings-setup-cards", role: "radiogroup" }, ...languageCards.map(entry => entry.card.root)), voiceRow);

  // --- 2. Transcription -----------------------------------------------------------------------------------------------
  const speechCards = ([
    ["whisper", "audio-lines", "asrWhisper", "setupWhisperNote", "setupWhisperPoint"],
    ["cohereNano", "zap", "asrNano", "setupNanoNote", "setupNanoPoint"],
  ] as const).map(([value, glyph, title, note, point]) => {
    const state = fetcher(() => speechModels({ ...settings(), transcriptionEngine: value }));
    const card = choiceCard({
      icon: glyph, title: bind(h("span"), title), note: bind(h("span"), note),
      tags: [tag("setupTagPrivate", "shield-check", "good"), tag(point, value === "whisper" ? "check" : "zap")], foot: state.root,
    });
    card.root.addEventListener("click", () => {
      if (card.root.getAttribute("aria-disabled") === "true") return;
      host.change(current => ({ ...current, transcriptionEngine: value }));
    });
    return { value, card, state };
  });
  const busyNote = bind(h("p", { class: "setting-note" }), "setupBusyRecording");
  const transcriptionPage = h("div", { class: "meetings-setup-page" },
    h("div", { class: "meetings-setup-cards meetings-setup-two", role: "radiogroup" }, ...speechCards.map(entry => entry.card.root)), busyNote);

  // --- 3. Summaries ---------------------------------------------------------------------------------------------------
  const planState = stateLine();
  const planSignIn = actionButton({ icon: "log-in", label: bind(h("span"), "meetingsPlanSignIn") });
  planSignIn.addEventListener("click", () => host.signIn(planSignIn, "chatgpt"));
  const planCard = choiceCard({
    icon: anyIcon(planGlyph.chatgpt), title: bind(h("span"), "setupPlanTitle"), note: bind(h("span"), "setupPlanNote"),
    tags: [tag("setupTagInternet", "globe"), tag("setupTagText", "file-text")], foot: h("span", { class: "meetings-setup-foot-row" }, planState.root, planSignIn),
  });
  planCard.root.addEventListener("click", () => host.useEngine({ kind: "plan", plan: "chatgpt" }, planCard.root));
  const localState = fetcher(() => ["local"]);
  const localSize = { label: h("span"), icon: "download", tone: "download" as const };
  const localCard = choiceCard({
    icon: "hard-drive", title: bind(h("span"), "setupLocalTitle"), note: bind(h("span"), "setupLocalNote"),
    tags: [tag("setupTagPrivate", "shield-check", "good"), localSize], foot: localState.root,
  });
  localCard.root.addEventListener("click", () => host.useEngine({ kind: "local" }, localCard.root));
  const serverMenu = selectField({ attributes: { "aria-label": t("setupProviderPick") } });
  serverMenu.addEventListener("change", () => host.useEngine({ kind: "provider", server: serverMenu.value }, serverMenu));
  const addKey = actionButton({ icon: "plus", label: bind(h("span"), "setupProviderAdd") });
  addKey.addEventListener("click", () => host.addProvider(addKey));
  const providerCard = choiceCard({
    icon: "key-round", title: bind(h("span"), "setupProviderTitle"), note: bind(h("span"), "setupProviderNote"),
    tags: [tag("setupTagInternet", "globe"), tag("setupProviderPays", "receipt")], foot: h("span", { class: "meetings-setup-foot-row" }, serverMenu, addKey),
  });
  providerCard.root.addEventListener("click", () => {
    const usable = host.servers().filter(host.usable);
    if (usable.length) host.useEngine({ kind: "provider", server: usable[0].id }, providerCard.root);
    else host.addProvider(providerCard.root);
  });
  const summariesPage = h("div", { class: "meetings-setup-page" },
    h("div", { class: "meetings-setup-cards", role: "radiogroup" }, planCard.root, localCard.root, providerCard.root),
    bind(h("p", { class: "setting-note" }), "setupSummariesMore"));

  // --- 4. Extras ------------------------------------------------------------------------------------------------------
  function extraRow(glyph: string, title: Message, note: Message, read: () => boolean, write: (on: boolean) => void, kinds: MeetingModelKind[]) {
    const label = bind(h("span", { class: "setting-label" }), title);
    const control = switchControl({ attributes: { "aria-label": t(title) } });
    control.input.addEventListener("change", () => write(control.input.checked));
    // On with its model missing, the row offers the download itself, as Search does: its size alone read as a state.
    const fetch = fetcher(() => kinds);
    const noteWords = h("span", { class: "setting-note" });
    const root = settingRow({ icon: glyph, label, note: noteWords, control: h("span", { class: "meetings-end" }, fetch.root, control.root), class: "meetings-row meetings-setup-row" });
    return {
      root,
      draw(): void {
        const on = read();
        control.input.checked = on;
        control.input.disabled = !host.enabled();
        setText(noteWords, kinds.length ? fill(t(note), { size: size(kinds.reduce((sum, kind) => sum + (models()?.[kind].bytes ?? 0), 0)) }) : t(note));
        fetch.draw(kinds.length > 0 && on);
      },
    };
  }
  const extras = [
    extraRow("monitor", "meetingsSharedScreens", "setupScreensNote", () => settings().sharedScreens,
      sharedScreens => host.change(current => ({ ...current, sharedScreens, firstUseDone: true })), ["screens"]),
    extraRow("id-card", "meetingsVoiceNames", "setupNamesNote", () => settings().proposeNames,
      proposeNames => host.change(current => ({ ...current, proposeNames, firstUseDone: true })), []),
  ];
  // Search by meaning has no setting: its model is the switch, downloaded when it is wanted.
  const searchFetch = fetcher(() => ["embedding"]);
  const searchNote = h("span", { class: "setting-note" });
  const searchRow = settingRow({
    icon: "search", label: bind(h("span"), "setupSearch"), note: searchNote,
    control: h("span", { class: "meetings-end" }, searchFetch.root), class: "meetings-row meetings-setup-row",
  });
  const extrasPage = h("div", { class: "meetings-setup-page" }, h("div", { class: "meetings-rows" }, ...extras.map(extra => extra.root), searchRow));

  // --- 5. Review: each model of what was chosen, and the downloads it needs ------------------------------------------
  function reviewRow(glyph: string) {
    const label = h("span", { class: "setting-label" });
    const note = h("span", { class: "setting-note" });
    const state = stateLine();
    return { root: settingRow({ icon: glyph, label, note, control: state.root, class: "meetings-row meetings-setup-row" }), label, note, state };
  }
  const review = { speech: reviewRow("audio-lines"), summary: reviewRow("sparkles"), screens: reviewRow("monitor"), search: reviewRow("search") };
  const totalTitle = h("strong");
  const totalNote = bind(h("span", { class: "setting-note" }), "setupCloseWhileDownloading");
  /*
   * The total keeps one height and one place for each part, as the downloads notice of the library: its words, then
   * under them the note while nothing runs or the bar once something came, and at the end Download all, or pause or
   * resume with cancel. Every part only crossfades; cancel asks over the whole total.
   */
  const totalBar = progressBar({ class: "meetings-setup-bar" });
  totalBar.root.classList.add("meetings-fade");
  totalNote.classList.add("meetings-fade");
  const totalFigure = h("span", { class: "meetings-setup-total-figure" });
  const totalHead = h("span", { class: "meetings-setup-total-head" }, totalTitle, totalFigure);
  const missingKinds = (...want: string[]) => needed().filter(kind => want.includes(models()?.[kind].status ?? ""));
  const sendAll = (kinds: MeetingModelKind[], act: (kind: MeetingModelKind) => Promise<void>) =>
    void Promise.all(kinds.map(act)).then(() => host.refresh()).catch(host.fail);
  const getAllWords = bind(h("span"), "setupDownloadAllShort");
  const getAll = actionButton({ icon: "download", label: getAllWords, class: "meetings-fade" });
  getAll.addEventListener("click", () => sendAll(missingKinds("missing", "paused"), desktop.downloadMeetingModel));
  const pauseAll = iconButton({ icon: "pause", label: t("setupPauseAll"), onClick: () => sendAll(missingKinds("downloading"), desktop.pauseMeetingModel) });
  const resumeAll = iconButton({ icon: "play", label: t("setupResumeAll"), onClick: () => sendAll(missingKinds("paused"), desktop.downloadMeetingModel) });
  for (const control of [pauseAll.root, resumeAll.root]) control.classList.add("meetings-fade");
  const cancelAskWords = h("span");
  const cancelYesWords = h("span");
  const cancelAsk = confirmInline({
    question: cancelAskWords, yes: cancelYesWords, yesIcon: "circle-x", class: "meetings-row-ask meetings-fade",
    onYes: () => { setSlot(cancelAsk.root, false); sendAll(missingKinds("downloading", "paused"), desktop.cancelMeetingModel); },
    onNo: () => setSlot(cancelAsk.root, false),
  });
  setSlot(cancelAsk.root, false);
  const cancelAll = iconButton({ icon: "x", label: t("setupCancelAll"), onClick: () => {
    const done = missingKinds("downloading", "paused").reduce((sum, kind) => sum + (models()?.[kind].done ?? 0), 0);
    setText(cancelAskWords, fill(t("setupCancelAllAsk"), { size: size(done) }));
    setText(cancelYesWords, t("setupCancelAllYes"));
    setSlot(cancelAsk.root, true);
    cancelAsk.no.focus();
  } });
  const totalRunning = h("span", { class: "meetings-fade meetings-setup-running" }, h("span", { class: "meetings-stack" }, pauseAll.root, resumeAll.root), cancelAll.root);
  const totalGlyph = h("span", { class: "meetings-setup-total-icon" }, icon("download"));
  const total = h("div", { class: "meetings-setup-total" }, totalGlyph,
    h("span", { class: "meetings-setup-total-text" }, totalHead, h("span", { class: "meetings-stack meetings-setup-total-under" }, totalNote, totalBar.root)),
    h("span", { class: "meetings-stack" }, getAll, totalRunning), cancelAsk.root);
  const donePage = h("div", { class: "meetings-setup-page" },
    h("div", { class: "meetings-rows" }, review.speech.root, review.summary.root, review.screens.root, review.search.root), total);

  const pageOf: Record<Step, HTMLElement> = { languages: languagesPage, transcription: transcriptionPage, summaries: summariesPage, extras: extrasPage, done: donePage };
  for (const page of Object.values(pageOf)) {
    hideNow(page, true);
    pages.append(page);
  }

  /** The models that what is chosen needs: the speech and voice models, the local one, and the screens. */
  function needed(): MeetingModelKind[] {
    const chosen = settings();
    const local = chosen.summary.engine.kind === "local" || chosen.format.engine.kind === "local";
    return [...speechModels(chosen), "voices", ...(local ? ["local" as const] : []), ...(chosen.sharedScreens ? ["screens" as const] : [])];
  }

  function engineName(engine: MeetingEngine): string {
    if (engine.kind === "local") return t("setupLocalTitle");
    if (engine.kind === "plan") return t(engine.plan === "chatgpt" ? "setupPlanTitle" : "meetingsEngineCopilot");
    return host.servers().find(server => server.id === engine.server)?.name ?? engine.server;
  }

  /** What each step holds now, for its line at the side; `warn` when it still waits for something. */
  function values(): Record<Step, { text: string; warn: boolean }> {
    const chosen = settings();
    const state = host.state();
    const spoken = chosen.spokenLanguage === "pair"
      ? chosen.spokenPair.map(code => new Intl.DisplayNames([host.language()], { type: "language" }).of(code) ?? code).join(" · ")
      : t(chosen.spokenLanguage === "es" ? "meetingsLanguageEs" : chosen.spokenLanguage === "en" ? "meetingsLanguageEn" : "setupLanguageAuto");
    const speech = modelWords(speechModels(chosen));
    const engine = chosen.summary.engine;
    const summaryState = engine.kind === "local" ? modelWords(["local"])
      : engine.kind === "plan" ? { ready: Boolean(state?.plans[engine.plan].signedIn), text: t(state?.plans[engine.plan].signedIn ? "meetingsPlanConnected" : "setupNotSignedIn"), missing: 0 }
      : { ready: true, text: "", missing: 0 };
    const on = Number(chosen.sharedScreens) + Number(chosen.proposeNames) + Number(models()?.embedding.status === "ready");
    const missing = needed().map(kind => models()?.[kind]).filter(model => model && model.status !== "ready")
      .reduce((sum, model) => sum + model!.bytes - model!.done, 0);
    const join = (...parts: string[]) => parts.filter(Boolean).join(" · ");
    return {
      languages: { text: join(spoken, t(host.hasMyVoice() ? "setupVoiceSavedShort" : "setupVoiceMissing")), warn: false },
      transcription: { text: join(t(chosen.transcriptionEngine === "cohereNano" ? "asrNano" : "asrWhisper"), speech.text), warn: !speech.ready },
      summaries: { text: join(engineName(engine), summaryState.text), warn: !summaryState.ready },
      extras: { text: fill(t("setupExtrasOn"), { n: on, total: 3 }), warn: false },
      done: { text: missing ? fill(t("setupToDownload"), { size: size(missing) }) : t("setupAllHere"), warn: missing > 0 },
    };
  }

  function render(): void {
    const chosen = settings();
    const state = host.state();
    const at = steps.indexOf(step);
    const now = values();
    for (const entry of railSteps) {
      const current = entry.id === step;
      const done = !current && seen.has(entry.id);
      entry.button.dataset.state = current ? "current" : done ? "done" : "next";
      if (current) entry.button.setAttribute("aria-current", "step");
      else entry.button.removeAttribute("aria-current");
      entry.mark.replaceChildren(done ? icon("check") : String(entry.at + 1));
      setText(entry.value, now[entry.id].text);
      entry.value.toggleAttribute("data-warn", now[entry.id].warn);
    }
    eyebrowIcon.replaceChildren(icon(stepInfo[step].glyph));
    setText(eyebrowText, fill(t("setupStepOf"), { n: at + 1, total: steps.length }));
    setText(heading, t(stepInfo[step].title));
    setText(lead, t(stepInfo[step].lead));
    [...dots.children].forEach((dot, index) => { (dot as HTMLElement).dataset.state = index === at ? "current" : seen.has(steps[index]) ? "done" : "next"; });
    // The first step has nowhere to go back to: its button fades and keeps its place, so the foot never moves.
    back.disabled = at === 0;
    backSlot.toggleAttribute("data-none", at === 0);
    setText(backWords, at > 0 ? t(stepInfo[steps[at - 1]].name) : "");
    setText(nextWords, at < steps.length - 1 ? t(stepInfo[steps[at + 1]].name) : "");
    setHidden(next, step === "done");
    setHidden(finish, step !== "done");

    for (const { value, card } of languageCards) card.select(chosen.spokenLanguage === value || (value === "auto" && chosen.spokenLanguage === "pair"));
    voiceState.set(host.hasMyVoice() ? { ready: true, text: t("setupVoiceSaved") } : { ready: false, text: "" });
    setText(voiceWords, t(host.hasMyVoice() ? "setupVoiceAgain" : "setupVoiceRecord"));
    voiceButton.disabled = !host.enabled();

    const recording = Boolean(state?.recording);
    for (const { value, card, state: line } of speechCards) {
      const chosenHere = (chosen.transcriptionEngine ?? "whisper") === value;
      card.select(chosenHere);
      card.root.setAttribute("aria-disabled", String(recording || !host.enabled()));
      const words = modelWords(speechModels({ ...chosen, transcriptionEngine: value }));
      line.draw(chosenHere, words.ready ? t("meetingPrepReady") : fill(t("setupDownloadSize"), { size: size(words.missing) }));
    }
    setHidden(busyNote, !recording);

    const engine = chosen.summary.engine;
    const plan = state?.plans.chatgpt;
    setHidden(planCard.root, Boolean(plan?.needsSetup) && !plan?.signedIn);
    planCard.select(engine.kind === "plan" && engine.plan === "chatgpt");
    planState.set(plan?.signedIn ? { ready: true, text: t("meetingsPlanConnected") } : { ready: false, text: "" });
    setHidden(planSignIn, Boolean(plan?.signedIn));
    localCard.select(engine.kind === "local");
    const local = modelWords(["local"]);
    setText(localSize.label, size(models()?.local.bytes ?? 0));
    localState.draw(engine.kind === "local");
    providerCard.select(engine.kind === "provider");
    const usable = host.servers().filter(host.usable);
    if (serverMenu.options.length !== usable.length || usable.some((server, index) => serverMenu.options[index]?.value !== server.id)) {
      serverMenu.replaceChildren(...usable.map(server => h("option", { value: server.id }, server.name)));
    }
    if (engine.kind === "provider" && document.activeElement !== serverMenu) serverMenu.value = engine.server;
    setHidden(serverMenu, !usable.length || engine.kind !== "provider");
    setHidden(addKey, usable.length > 0 && engine.kind === "provider");

    for (const extra of extras) extra.draw();
    const embedding = modelWords(["embedding"]);
    const searching = embedding.ready || models()?.embedding.status === "downloading" || models()?.embedding.status === "paused";
    searchFetch.draw(true);
    setText(searchNote, fill(t("setupSearchNote"), { size: size(models()?.embedding.bytes ?? 0) }));

    // The review names each model of what is chosen, and what it still needs.
    setText(review.speech.label, `${t("setupStepTranscription")} · ${t(chosen.transcriptionEngine === "cohereNano" ? "asrNano" : "asrWhisper")}`);
    setText(review.speech.note, [...speechModels(chosen), "voices" as const].map(kind => models()?.[kind].name ?? "").filter(Boolean).join(" · "));
    review.speech.state.set(modelWords([...speechModels(chosen), "voices"]));
    setText(review.summary.label, `${t("setupStepSummaries")} · ${engineName(engine)}`);
    setText(review.summary.note, engine.kind === "local" ? models()?.local.name ?? "" : t("setupNoDownload"));
    review.summary.state.set(engine.kind === "local" ? local : now.summaries.warn ? { ready: false, text: now.summaries.text.split(" · ").pop() ?? "" } : { ready: true, text: t("meetingPrepReady") });
    setText(review.screens.label, t("meetingsSharedScreens"));
    setText(review.screens.note, models()?.screens.name ?? "");
    review.screens.state.set(chosen.sharedScreens ? modelWords(["screens"]) : { ready: false, text: t("meetingsLiveOff") });
    setText(review.search.label, t("setupSearch"));
    setText(review.search.note, models()?.embedding.name ?? "");
    review.search.state.set(searching ? embedding : { ready: false, text: t("meetingsLiveOff") });
    const missing = needed().map(kind => models()?.[kind]).filter(model => model && model.status !== "ready");
    const left = missing.reduce((sum, model) => sum + model!.bytes - model!.done, 0);
    const all = missing.reduce((sum, model) => sum + model!.bytes, 0);
    const moving = missing.some(model => model!.status === "downloading");
    const paused = !moving && missing.some(model => model!.status === "paused");
    const started = moving || paused;
    setText(totalTitle, left === 0 ? t("setupAllHere") : fill(t(moving ? "setupDownloading" : paused ? "setupPausedLeft" : "setupToDownload"), { size: size(left) }));
    total.dataset.state = left === 0 ? "ready" : moving ? "moving" : "waiting";
    const share = all ? 1 - left / all : 1;
    totalBar.set(share);
    totalBar.paused(paused);
    setText(totalFigure, started ? `${Math.floor(100 * share)}%` : "");
    setSlot(totalNote, left > 0 && !started);
    setSlot(totalBar.root, started);
    setSlot(getAll, left > 0 && !started);
    setSlot(totalRunning, started);
    setSlot(pauseAll.root, moving);
    setSlot(resumeAll.root, paused);
    pauseAll.setLabel(t("setupPauseAll"));
    resumeAll.setLabel(t("setupResumeAll"));
    cancelAll.setLabel(t("setupCancelAll"));
    if (!started) setSlot(cancelAsk.root, false);
    host.refreshIcons();
  }

  function show(to: Step): void {
    const from = pageOf[step];
    seen.add(step);
    step = to;
    render();
    if (from !== pageOf[to]) swap([pageOf[to]], [from]);
    content.scrollTop = 0;
    heading.focus({ preventScroll: true });
  }

  back.addEventListener("click", () => show(steps[Math.max(0, steps.indexOf(step) - 1)]));
  next.addEventListener("click", () => show(steps[Math.min(steps.length - 1, steps.indexOf(step) + 1)]));
  finish.addEventListener("click", () => {
    host.change(current => ({ ...current, firstUseDone: true }));
    dialog.close();
  });

  return {
    render(): void { if (dialog.isOpen()) render(); },
    open(from: HTMLElement, at: Step = "languages"): void {
      for (const page of Object.values(pageOf)) hideNow(page, page !== pageOf[at]);
      seen.clear();
      for (const earlier of steps.slice(0, steps.indexOf(at))) seen.add(earlier);
      step = at;
      render();
      dialog.open(from, heading);
    },
    retranslate(): void { retranslate(); if (dialog.isOpen()) render(); },
  };
}
