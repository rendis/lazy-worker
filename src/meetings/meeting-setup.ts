import { desktop, type MeetingEngine, type MeetingModelKind, type MeetingPlan, type MeetingsSettings, type MeetingsState, type ProviderServerState } from "../bridge/desktop";
import { formatBytes } from "../bridge/files";
import { speechModels } from "../bridge/meeting-asr";
import type { Message } from "../i18n/messages";
import { anyIcon } from "../ui/cards";
import { fill, h, icon, labels, setText } from "../ui/dom";
import { hideNow, setHidden, swap } from "../ui/motion";
import { actionButton, choiceCard, selectField, setTone, settingRow, switchControl } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { planGlyph } from "./meetings-engine";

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
const stepWords: Record<Step, Message> = {
  languages: "setupStepLanguages", transcription: "setupStepTranscription", summaries: "setupStepSummaries", extras: "setupStepExtras", done: "setupStepDone",
};

/**
 * The guided setup of Meetings: one question a step, each option told in plain words (whether it needs internet, what
 * it downloads), then what was chosen with the downloads it needs. It changes the same settings as the Settings of
 * Meetings, at once, so it can be opened again whenever the person wants to change something.
 */
export function mountSetup(host: Host) {
  const t = host.translate;
  const { bind, retranslate } = labels(t);
  const shell = document.getElementById("meetings-setup-window")!;
  const body = document.getElementById("meetings-setup-body")!;
  const back = document.getElementById("meetings-setup-back") as HTMLButtonElement;
  const dialog = mountWindow(shell, document.getElementById("meetings-setup-close") ?? undefined);
  const size = (bytes: number) => formatBytes(bytes, host.language());
  const settings = () => host.settings();
  const models = () => host.state()?.models;
  let step: Step = "languages";

  // --- The steps bar: where the person is, and the steps behind, which lead back ----------------------------------
  const bar = h("ol", { class: "meetings-setup-steps" });
  const crumbs = steps.map((id, at) => {
    const mark = h("span", { class: "meetings-setup-step-mark" });
    const words = bind(h("span"), stepWords[id]);
    const item = h("li", { class: "meetings-setup-step" }, mark, words);
    item.addEventListener("click", () => { if (steps.indexOf(step) > at) show(id); });
    bar.append(item);
    return { id, item, mark };
  });

  const heading = h("h3", { class: "meetings-setup-title", tabindex: "-1" });
  const lead = h("p", { class: "meetings-setup-lead" });
  const pages = h("div", { class: "meetings-setup-pages" });
  const next = actionButton({ label: bind(h("span"), "setupNext"), trailing: "arrow-right", tone: "primary" });
  const finish = actionButton({ label: bind(h("span"), "setupFinish"), icon: "check", tone: "primary" });
  const footer = h("div", { class: "action-footer meetings-setup-footer" }, h("span", { class: "action-spacer" }), next, finish);
  body.append(bar, heading, lead, pages, footer);

  /** A model's line: ready, how far its download is, or its size to download. */
  function modelWords(kinds: MeetingModelKind[]): { ready: boolean; text: string } {
    const list = kinds.map(kind => models()?.[kind]).filter(model => model !== undefined);
    if (!list.length) return { ready: false, text: "" };
    if (list.every(model => model.status === "ready")) return { ready: true, text: t("meetingPrepReady") };
    const bytes = list.reduce((sum, model) => sum + model.bytes, 0);
    const done = list.reduce((sum, model) => sum + (model.status === "ready" ? model.bytes : model.done), 0);
    if (list.some(model => model.status === "downloading")) return { ready: false, text: fill(t("meetingPrepProgress"), { percent: Math.floor(100 * done / Math.max(1, bytes)) }) };
    return { ready: false, text: fill(t("setupDownloadSize"), { size: size(bytes - done) }) };
  }

  /** A foot that says the state of a model in words, with its check when it is here. */
  function stateLine() {
    // The check sits in a span of its own: the icon is drawn over its placeholder, which a reference would lose.
    const mark = h("span", { class: "meetings-setup-check" }, icon("check"));
    const words = h("span");
    const root = h("span", { class: "meetings-setup-state" }, mark, words);
    return { root, set(state: { ready: boolean; text: string }): void { setText(words, state.text); setHidden(mark, !state.ready); root.dataset.ready = String(state.ready); } };
  }

  // --- 1. Languages and your voice ------------------------------------------------------------------------------------
  const languageCards = ([
    ["auto", "languages", "setupLanguageAuto", "setupLanguageAutoNote"],
    ["es", "message-circle", "meetingsLanguageEs", "setupLanguageOneNote"],
    ["en", "message-circle", "meetingsLanguageEn", "setupLanguageOneNote"],
  ] as const).map(([value, glyph, title, note]) => {
    const card = choiceCard({ icon: glyph, title: bind(h("span"), title), note: bind(h("span"), note) });
    card.root.addEventListener("click", () => host.change(current => ({ ...current, spokenLanguage: value })));
    return { value, card };
  });
  const voiceState = stateLine();
  const voiceButton = actionButton({ icon: "mic", label: bind(h("span"), "setupVoiceRecord") });
  voiceButton.addEventListener("click", () => void host.myVoice(voiceButton).catch(host.fail));
  const voiceRow = settingRow({
    icon: "user-round", label: bind(h("span"), "setupVoice"), note: bind(h("span", { class: "setting-note" }), "setupVoiceNote"),
    control: h("span", { class: "meetings-end" }, voiceState.root, voiceButton), class: "meetings-row",
  });
  const languagesPage = h("div", { class: "meetings-setup-page" },
    h("div", { class: "meetings-setup-cards", role: "radiogroup" }, ...languageCards.map(entry => entry.card.root)), voiceRow);

  // --- 2. Transcription -----------------------------------------------------------------------------------------------
  const speechCards = ([
    ["whisper", "audio-lines", "asrWhisper", "setupWhisperNote", ["setupWhisperPoint", "setupOnDevice"], "transcription"],
    ["cohereNano", "zap", "asrNano", "setupNanoNote", ["setupNanoPoint", "setupOnDevice"], "cohereNano"],
  ] as const).map(([value, glyph, title, note, points, kind]) => {
    const state = stateLine();
    const card = choiceCard({
      icon: glyph, title: bind(h("span"), title), note: bind(h("span"), note), points: points.map(point => bind(h("span"), point)), foot: state.root,
    });
    card.root.addEventListener("click", () => {
      if (card.root.getAttribute("aria-disabled") === "true") return;
      host.change(current => ({ ...current, transcriptionEngine: value }));
    });
    return { value, card, state, kind };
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
    points: [bind(h("span"), "setupNeedsInternet"), bind(h("span"), "setupSendsText")], foot: h("span", {}, planState.root, planSignIn),
  });
  planCard.root.addEventListener("click", () => host.useEngine({ kind: "plan", plan: "chatgpt" }, planCard.root));
  const localState = stateLine();
  const localCard = choiceCard({
    icon: "hard-drive", title: bind(h("span"), "setupLocalTitle"), note: bind(h("span"), "setupLocalNote"),
    points: [bind(h("span"), "setupNoInternet"), bind(h("span"), "setupLocalSlower")], foot: localState.root,
  });
  localCard.root.addEventListener("click", () => host.useEngine({ kind: "local" }, localCard.root));
  const serverMenu = selectField({ attributes: { "aria-label": t("setupProviderPick") } }) as HTMLSelectElement;
  serverMenu.addEventListener("change", () => host.useEngine({ kind: "provider", server: serverMenu.value }, serverMenu));
  const addKey = actionButton({ icon: "plus", label: bind(h("span"), "setupProviderAdd") });
  addKey.addEventListener("click", () => host.addProvider(addKey));
  const providerCard = choiceCard({
    icon: "key-round", title: bind(h("span"), "setupProviderTitle"), note: bind(h("span"), "setupProviderNote"),
    points: [bind(h("span"), "setupNeedsInternet"), bind(h("span"), "setupProviderPays")], foot: h("span", {}, serverMenu, addKey),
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
    const state = stateLine();
    const noteWords = h("span", { class: "setting-note" });
    const root = settingRow({ icon: glyph, label, note: noteWords, control: h("span", { class: "meetings-end" }, state.root, control.root), class: "meetings-row" });
    return {
      root,
      draw(): void {
        control.input.checked = read();
        control.input.disabled = !host.enabled();
        const model = kinds.length ? modelWords(kinds) : undefined;
        setText(noteWords, kinds.length ? fill(t(note), { size: size(kinds.reduce((sum, kind) => sum + (models()?.[kind].bytes ?? 0), 0)) }) : t(note));
        state.set(model && read() ? model : { ready: false, text: "" });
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
  const searchState = stateLine();
  const searchGet = actionButton({ icon: "download", label: bind(h("span"), "meetingsDownload") });
  searchGet.addEventListener("click", () => void desktop.downloadMeetingModel("embedding").then(() => host.refresh()).catch(host.fail));
  const searchNote = h("span", { class: "setting-note" });
  const searchRow = settingRow({
    icon: "search", label: bind(h("span"), "setupSearch"), note: searchNote,
    control: h("span", { class: "meetings-end" }, searchState.root, searchGet), class: "meetings-row",
  });
  const extrasPage = h("div", { class: "meetings-setup-page" }, h("div", { class: "meetings-rows" }, ...extras.map(extra => extra.root), searchRow));

  // --- 5. Done: what was chosen, and the downloads it needs ---------------------------------------------------------
  function summaryRow(glyph: string, title: Message, to: Step) {
    const value = h("span", { class: "setting-note" });
    const change = actionButton({ label: bind(h("span"), "setupChange") });
    change.addEventListener("click", () => show(to));
    return { root: settingRow({ icon: glyph, label: bind(h("span"), title), note: value, control: change, class: "meetings-row" }), value };
  }
  const summary = {
    languages: summaryRow("languages", "setupStepLanguages", "languages"),
    transcription: summaryRow("audio-lines", "setupStepTranscription", "transcription"),
    summaries: summaryRow("sparkles", "setupStepSummaries", "summaries"),
    extras: summaryRow("puzzle", "setupStepExtras", "extras"),
  };
  const total = h("p", { class: "setting-note meetings-setup-total" });
  const getAll = actionButton({ icon: "download", label: h("span") });
  getAll.addEventListener("click", () => void Promise.all(needed().filter(kind => {
    const status = models()?.[kind].status;
    return status === "missing" || status === "paused";
  }).map(kind => desktop.downloadMeetingModel(kind))).then(() => host.refresh()).catch(host.fail));
  const donePage = h("div", { class: "meetings-setup-page" },
    h("div", { class: "meetings-rows" }, summary.languages.root, summary.transcription.root, summary.summaries.root, summary.extras.root),
    h("div", { class: "meetings-setup-downloads" }, total, getAll));

  const pageOf: Record<Step, HTMLElement> = { languages: languagesPage, transcription: transcriptionPage, summaries: summariesPage, extras: extrasPage, done: donePage };
  const titles: Record<Step, [Message, Message]> = {
    languages: ["setupLanguagesTitle", "setupLanguagesLead"],
    transcription: ["setupTranscriptionTitle", "setupTranscriptionLead"],
    summaries: ["setupSummariesTitle", "setupSummariesLead"],
    extras: ["setupExtrasTitle", "setupExtrasLead"],
    done: ["setupDoneTitle", "setupDoneLead"],
  };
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

  function render(): void {
    const chosen = settings();
    const state = host.state();
    const at = steps.indexOf(step);
    for (const [index, crumb] of crumbs.entries()) {
      crumb.item.dataset.state = index < at ? "done" : index === at ? "current" : "next";
      crumb.item.setAttribute("aria-current", index === at ? "step" : "false");
      crumb.mark.replaceChildren(index < at ? icon("check") : String(index + 1));
    }
    setText(heading, t(titles[step][0]));
    setText(lead, t(titles[step][1]));
    setHidden(back, at === 0);
    setHidden(next, step === "done");
    setHidden(finish, step !== "done");

    for (const { value, card } of languageCards) card.select(chosen.spokenLanguage === value || (value === "auto" && chosen.spokenLanguage === "pair"));
    voiceState.set(host.hasMyVoice() ? { ready: true, text: t("setupVoiceSaved") } : { ready: false, text: "" });
    setText(voiceButton.querySelector("span")!, t(host.hasMyVoice() ? "setupVoiceAgain" : "setupVoiceRecord"));
    voiceButton.disabled = !host.enabled();

    const recording = Boolean(state?.recording);
    for (const { value, card, state: line, kind } of speechCards) {
      card.select((chosen.transcriptionEngine ?? "whisper") === value);
      card.root.setAttribute("aria-disabled", String(recording || !host.enabled()));
      line.set(modelWords(kind === "cohereNano" ? speechModels({ ...chosen, transcriptionEngine: "cohereNano" }) : ["transcription"]));
    }
    setHidden(busyNote, !recording);

    const engine = chosen.summary.engine;
    const plan = state?.plans.chatgpt;
    setHidden(planCard.root, Boolean(plan?.needsSetup) && !plan?.signedIn);
    planCard.select(engine.kind === "plan" && engine.plan === "chatgpt");
    planState.set(plan?.signedIn ? { ready: true, text: t("meetingsPlanConnected") } : { ready: false, text: "" });
    setHidden(planSignIn, Boolean(plan?.signedIn));
    localCard.select(engine.kind === "local");
    localState.set(modelWords(["local"]));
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
    searchState.set(embedding.ready || models()?.embedding.status === "downloading" ? embedding : { ready: false, text: "" });
    setText(searchNote, fill(t("setupSearchNote"), { size: size(models()?.embedding.bytes ?? 0) }));
    setHidden(searchGet, embedding.ready || models()?.embedding.status === "downloading");

    const spoken = chosen.spokenLanguage === "pair"
      ? chosen.spokenPair.map(code => new Intl.DisplayNames([host.language()], { type: "language" }).of(code) ?? code).join(" · ")
      : t(chosen.spokenLanguage === "es" ? "meetingsLanguageEs" : chosen.spokenLanguage === "en" ? "meetingsLanguageEn" : "setupLanguageAuto");
    setText(summary.languages.value, `${spoken} · ${t(host.hasMyVoice() ? "setupVoiceSaved" : "setupVoiceMissing")}`);
    const speech = modelWords(speechModels(chosen));
    setText(summary.transcription.value, `${t(chosen.transcriptionEngine === "cohereNano" ? "asrNano" : "asrWhisper")} · ${speech.text}`);
    setText(summary.summaries.value, engineName(engine));
    const on = [chosen.sharedScreens && t("meetingsSharedScreens"), chosen.proposeNames && t("meetingsVoiceNames"), embedding.ready && t("setupSearch")].filter(Boolean);
    setText(summary.extras.value, on.length ? on.join(" · ") : t("setupExtrasNone"));
    const missing = needed().map(kind => models()?.[kind]).filter(model => model && model.status !== "ready")
      .reduce((sum, model) => sum + model!.bytes - model!.done, 0);
    const moving = needed().some(kind => models()?.[kind].status === "downloading");
    setText(total, missing === 0 ? t("setupAllHere") : fill(t(moving ? "setupDownloading" : "setupToDownload"), { size: size(missing) }));
    setText(getAll.querySelector("span")!, fill(t("setupDownloadAll"), { size: size(missing) }));
    setHidden(getAll, missing === 0 || moving);
    setTone(getAll, "secondary");
    host.refreshIcons();
  }

  function show(to: Step): void {
    const from = pageOf[step];
    step = to;
    render();
    if (from !== pageOf[to]) swap([pageOf[to]], [from]);
    heading.focus({ preventScroll: true });
  }

  back.addEventListener("click", () => {
    const at = steps.indexOf(step);
    if (at > 0) show(steps[at - 1]);
  });
  next.addEventListener("click", () => show(steps[Math.min(steps.length - 1, steps.indexOf(step) + 1)]));
  finish.addEventListener("click", () => {
    host.change(current => ({ ...current, firstUseDone: true }));
    dialog.close();
  });

  return {
    render(): void { if (dialog.isOpen()) render(); },
    open(from: HTMLElement, at: Step = "languages"): void {
      for (const page of Object.values(pageOf)) hideNow(page, page !== pageOf[at]);
      step = at;
      render();
      dialog.open(from, heading);
    },
    retranslate(): void { retranslate(); if (dialog.isOpen()) render(); },
  };
}
