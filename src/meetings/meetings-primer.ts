import { desktop, type MeetingEngine, type MeetingModelKind, type MeetingsSettings, type MeetingsState, type ProviderServerState } from "../bridge/desktop";
import { fill, h, icon, labels, setAttribute, setText } from "../ui/dom";
import { formatBytes } from "../bridge/files";
import type { EnginePicker } from "./meetings-engine";
import { mountModels, setSlot } from "./meetings-models";
import { messages, type Language, type Message } from "../i18n/messages";
import { only } from "../ui/motion";
import { actionButton, iconButton, progressBar, recordButton, setTone, settingRow, textBlock, tip } from "../ui/ui";
import { anyIcon } from "../ui/cards";
import { mountWindow } from "../ui/windows";

/**
 * The first use of Meetings: four steps before the first recording (Permisos, Resúmenes, Descargas, Prueba), opened by
 * Grabar until `firstUseDone`, and again from "Primeros pasos" in the settings. Each step changes the real setting at once,
 * so closing midway keeps what was done, and the next Grabar opens at the first step that still waits.
 *
 * It reuses what the settings use: the engine window for the sign-in and the providers, the models rows for the
 * downloads, and the body of "Tu voz" for the microphone test, shown as a page of this window (never a window over it). The only requests of its own are `askMeetingMicrophone`
 * and `openMeetingPrivacySettings`, both of the person at the device.
 */
export type PrimerHost = {
  translate(key: Message): string;
  language(): Language;
  refreshIcons(): void;
  fail(error: unknown): void;
  state(): MeetingsState | undefined;
  settings(): MeetingsSettings;
  servers(): ProviderServerState[];
  update(change: (settings: MeetingsSettings) => MeetingsSettings): void;
  chooseEngine(role: "format" | "summary", engine: MeetingEngine): void;
  picker: EnginePicker;
  /** "Tu voz": its body, held by a page of the steps while they are open, and whether a voice is kept. */
  voice: {
    embed(into?: HTMLElement): void;
    openInline(from: HTMLElement, done: () => void): Promise<boolean>;
    closeInline(): void;
    input: HTMLElement;
    enrolled(): boolean;
  };
  /** Asks the engines of both jobs for a short answer; resolves with the slower time. */
  testEngines(): Promise<number>;
  refresh(): Promise<void>;
  /** Starts a recording, as Grabar does once the steps are done. */
  record(): void;
};

type Choice = "chatgpt" | "provider" | "local";
const STEPS: readonly Message[] = ["primerStepPermissions", "primerStepSummaries", "primerStepDownloads", "primerStepTest"];

export function mountPrimer(host: PrimerHost) {
  const t = host.translate;
  const { bind, retranslate } = labels(t);
  const shell = document.getElementById("meetings-primer-window")!;
  const windowBox = shell.querySelector<HTMLElement>(".primer-window")!;
  let step = 0;
  let choice: Choice = "chatgpt";
  /** The microphone question is on screen: the system waits for the person. */
  let asking = false;
  const sizeOf = (bytes: number) => formatBytes(bytes, host.language());

  // --- Frame: the stepper, the page, the foot ------------------------------------------------------------------------

  const marks = STEPS.map((key, at) => {
    const number = h("span", { class: "primer-number", "aria-hidden": "true" }, h("span", { class: "primer-digit" }, String(at + 1)), icon("check"));
    return h("li", { class: "primer-step" }, number, bind(h("span", { class: "primer-word" }), key));
  });
  const stepper = bind(h("ol", { class: "primer-steps" }, ...marks), "primerStepsLabel", "aria-label");
  // No tip: the close button sits in the corner of the window, where a tip would shift it.
  const close = iconButton({ icon: "x", label: t("close"), class: "primer-close", tip: false }).button;
  bind(close, "close", "aria-label");
  const pagesHost = h("div", { class: "primer-pages" });
  const back = actionButton({ icon: "arrow-left", label: "" });
  const next = actionButton({ label: "", trailing: "arrow-right" });
  const nextTip = tip({ class: "primer-next-tip" }, next);
  const done = actionButton({ tone: "primary", icon: "check", label: bind(h("span"), "primerDone") });
  const record = recordButton({ label: bind(h("span"), "primerRecord"), class: "primer-record" });
  const recordTip = tip({ class: "primer-next-tip" }, record);
  // Why Continuar waits, in the foot where it can be read: a disabled button never explains itself.
  const reason = h("span", { class: "setting-note primer-reason", role: "status" });
  const foot = h("footer", { class: "primer-foot" }, back, reason, h("span", { class: "primer-foot-end" }, done, nextTip, recordTip));
  windowBox.append(h("header", { class: "primer-head" }, stepper, close), pagesHost, foot);

  /** One page: its serif question, one plain line, and its rows. */
  function page(title: Message, line: Message | null, ...rows: HTMLElement[]) {
    const heading = bind(h("h2", { class: "primer-title", tabindex: "-1" }), title);
    const root = h("section", { class: "primer-page", hidden: true }, heading, ...(line ? [bind(h("p", { class: "primer-line" }), line)] : []), ...rows);
    pagesHost.append(root);
    return { root, heading };
  }

  /** A line of a page, as the settings draw one: an icon, a name with its note, and the control at the end. */
  function row(glyph: string, title: Message, ...end: HTMLElement[]) {
    const note = h("span", { class: "setting-note" });
    const root = settingRow({ icon: glyph, label: bind(h("span"), title), note, class: "primer-row", control: h("span", { class: "meetings-end" }, ...end) });
    return { root, note };
  }

  // --- 1. Permisos ---------------------------------------------------------------------------------------------------

  const microphoneState = h("span", { class: "meetings-model-status", "data-status": "ready" }, icon("circle-check"), bind(h("span"), "primerAllowed"));
  const allow = actionButton({ tone: "primary", icon: "mic", label: bind(h("span"), "primerAllow"), attributes: { "data-attention": "" } });
  const openSettings = actionButton({ icon: "external-link", label: bind(h("span"), "primerOpenSettings") });
  const microphone = row("mic", "primerMicrophone", microphoneState, allow, openSettings);
  const callAudio = row("volume-2", "primerCallAudio");
  bind(callAudio.note, "primerCallAudioNote");
  allow.addEventListener("click", () => {
    asking = true;
    render();
    desktop.askMeetingMicrophone().catch((error: unknown) => host.fail(error)).finally(() => {
      asking = false;
      // The button that had the focus goes; Continuar takes it, as the next thing to press.
      void host.refresh().then(() => {
        if (dialog.isOpen() && step === 0 && !next.disabled) next.focus({ preventScroll: true });
      });
    });
  });
  openSettings.addEventListener("click", () => void desktop.openMeetingPrivacySettings("microphone").catch((error: unknown) => host.fail(error)));
  const permissions = page("primerPermissionsTitle", "primerPermissionsLine", h("div", { class: "primer-rows" }, microphone.root, callAudio.root));

  // --- 2. Resúmenes --------------------------------------------------------------------------------------------------

  // Each option shows who writes: the mark of ChatGPT, the marks of a few providers for any of them, or this device.
  const options: readonly { id: Choice; marks: readonly string[]; title: Message; note: Message }[] = [
    { id: "chatgpt", marks: ["openai"], title: "primerChatgpt", note: "primerChatgptNote" },
    { id: "provider", marks: ["openrouter", "googlegemini", "claude"], title: "primerProvider", note: "primerProviderNote" },
    { id: "local", marks: ["laptop"], title: "primerLocal", note: "primerLocalNote" },
  ];
  // The chosen card that still needs something carries its one action on its own line: Sign in, or Add a provider. A
  // button cannot sit inside the card's radio, so the action is a layer over the end of the card, which keeps room for it.
  const actions: Partial<Record<Choice, HTMLButtonElement>> = {
    chatgpt: actionButton({ tone: "primary", icon: "log-in", label: bind(h("span"), "primerSignIn") }),
    provider: actionButton({ tone: "primary", icon: "plus", label: bind(h("span"), "primerAddService") }),
  };
  actions.chatgpt!.addEventListener("click", () => host.picker.openSignIn(actions.chatgpt!, "chatgpt"));
  actions.provider!.addEventListener("click", () => host.picker.openAdd(actions.provider!, "summary"));
  const cards = options.map(option => {
    const note = h("span", { class: "setting-note" });
    const card = h("button", { type: "button", role: "radio", class: "primer-card", "aria-checked": "false" },
      h("span", { class: "primer-card-marks", "data-count": String(option.marks.length) },
        ...option.marks.map(mark => h("span", { class: "primer-card-icon" }, anyIcon(mark)))),
      textBlock(bind(h("span"), option.title), note),
      h("span", { class: "primer-radio", "aria-hidden": "true" }));
    card.addEventListener("click", () => {
      choice = option.id;
      render();
    });
    const action = actions[option.id];
    // Once ready, the same place shows the mark of the settings: a green dot and its word.
    const mark = action ? h("span", { class: "meetings-model-status", "data-status": "ready" },
      h("span", { class: "meetings-state-dot", "aria-hidden": "true" }), bind(h("span"), option.id === "chatgpt" ? "meetingsPlanConnected" : "meetingsModelReady")) : undefined;
    for (const end of [action, mark]) end?.classList.add("meetings-fade", "primer-card-action");
    const root = h("div", { class: "primer-option" }, card, ...(action && mark ? [action, mark] : []));
    return { option, card, note, action, mark, root };
  });
  const group = bind(h("div", { class: "primer-cards", role: "radiogroup" }, ...cards.map(({ root }) => root)), "primerSummariesTitle", "aria-label");
  // Arrows move the choice inside the group, as a radio group does.
  group.addEventListener("keydown", event => {
    if (!(event.target instanceof HTMLElement) || !event.target.matches(".primer-card")) return;
    const step = event.key === "ArrowDown" || event.key === "ArrowRight" ? 1 : event.key === "ArrowUp" || event.key === "ArrowLeft" ? -1 : 0;
    if (!step) return;
    event.preventDefault();
    const at = (options.findIndex(option => option.id === choice) + step + options.length) % options.length;
    choice = options[at].id;
    render();
    cards[at].card.focus();
  });
  const summaries = page("primerSummariesTitle", "primerSummariesLine", group);

  // --- 3. Descargas --------------------------------------------------------------------------------------------------

  const wanted = (): MeetingModelKind[] => ["transcription", "voices", ...(choice === "local" ? ["local" as const] : [])];
  const models = mountModels({
    translate: t,
    language: host.language,
    refreshIcons: host.refreshIcons,
    fail: host.fail,
    settings: host.settings,
    models: () => host.state()?.models,
    enabled: () => true,
    refresh: host.refresh,
    only: wanted,
  });
  const downloads = page("primerDownloadsTitle", "primerDownloadsLine", models.root);

  // --- 4. Prueba -----------------------------------------------------------------------------------------------------

  const tryVoice = actionButton({ icon: "mic", label: bind(h("span"), "primerTry") });
  tryVoice.addEventListener("click", () => {
    host.voice.openInline(tryVoice, leaveVoice).then(opened => {
      if (opened) showVoice(true);
    }).catch((error: unknown) => host.fail(error));
  });
  const voice = row("user-round", "primerVoiceRow", tryVoice);
  const result = h("span", { class: "meetings-model-status", role: "status", "aria-live": "polite" });
  const trySummary = actionButton({ icon: "zap", label: bind(h("span"), "primerTry") });
  trySummary.addEventListener("click", () => {
    result.dataset.status = "downloading";
    result.replaceChildren(icon("loader-circle"), h("span", {}, t("meetingsFormChecking")));
    host.refreshIcons();
    host.testEngines().then(millis => {
      result.dataset.status = "ready";
      result.replaceChildren(icon("circle-check"), h("span", {}, fill(t("meetingsTestOk"), { seconds: (millis / 1000).toFixed(1).replace(".", host.language() === "es" ? "," : ".") })));
    }).catch((error: unknown) => {
      result.dataset.status = "missing";
      const key = typeof error === "string" && error in messages.en ? error as Message : "meetingsEngineFailed";
      result.replaceChildren(icon("circle-alert"), h("span", {}, t(key)));
    }).finally(() => host.refreshIcons());
  });
  const summary = row("sparkles", "primerSummaryRow", result, trySummary);
  // How far the downloads are, as a row of the step: Record and the voice test wait for them, and this row says so.
  const downloadsBar = progressBar();
  const downloadsPercent = h("span", { class: "meetings-percent" });
  const downloadsProgress = h("span", { class: "meetings-progress" }, downloadsBar.root, downloadsPercent);
  const downloadsReady = h("span", { class: "meetings-model-status", "data-status": "ready" }, icon("circle-check"), bind(h("span"), "meetingsModelReady"));
  const downloadsRow = row("download", "primerDownloadsRow", downloadsProgress, downloadsReady);
  const test = page("primerTestTitle", "primerTestLine", h("div", { class: "primer-rows" }, downloadsRow.root, voice.root, summary.root));

  const pages = [permissions, summaries, downloads, test];

  // "Tu voz" opens as a page of its own inside this window, after Prueba: Atrás (or Escape, or its Listo) goes back.
  const voiceHolder = h("div", { class: "primer-voice" });
  const voicePage = page("meetingsVoiceTitle", null, voiceHolder);
  let inVoice = false;

  /** Shows the page of the step, or the page of "Tu voz". */
  function showPage(): void {
    only([...pages.map(({ root }) => root), voicePage.root], [inVoice ? voicePage.root : pages[step].root]);
  }

  function showVoice(on: boolean): void {
    inVoice = on;
    windowBox.dataset.direction = on ? "forward" : "back";
    showPage();
    render();
    const target = on ? host.voice.input : tryVoice;
    const focus = (tries: number): void => {
      if (inVoice !== on || !dialog.isOpen()) return;
      if (!(on ? voicePage.root : test.root).hidden) target.focus({ preventScroll: true });
      else if (tries < 40) window.setTimeout(() => focus(tries + 1), 25);
    };
    focus(0);
  }

  /** Leaves "Tu voz": its microphone closes, and Prueba shows again. */
  function leaveVoice(): void {
    if (!inVoice) return;
    host.voice.closeInline();
    showVoice(false);
  }

  // --- What each step needs ------------------------------------------------------------------------------------------

  /** The provider engine that the summaries use now, when its server still exists. */
  function provider(): Extract<MeetingEngine, { kind: "provider" }> | undefined {
    const engine = host.settings().summary.engine;
    return engine.kind === "provider" && host.servers().some(server => server.id === engine.server) ? engine : undefined;
  }
  const signedIn = () => host.state()?.plans.chatgpt.signedIn === true;
  const microphoneAsked = () => (host.state()?.microphone ?? "allowed") !== "notAsked";
  const choiceReady = () => choice === "local" || (choice === "chatgpt" ? signedIn() : provider() !== undefined);
  const downloadsStarted = () => wanted().every(kind => (host.state()?.models[kind].status ?? "missing") !== "missing");
  const transcriptionReady = () => (["transcription", "voices"] as const).every(kind => host.state()?.models[kind].status === "ready");
  /** How far the downloads that transcription needs are, from 0 to 100. */
  const transcriptionPercent = (): number => {
    const models = host.state()?.models;
    if (!models) return 0;
    const parts = (["transcription", "voices"] as const).map(kind => models[kind]);
    const bytes = parts.reduce((sum, model) => sum + model.bytes, 0);
    const moved = parts.reduce((sum, model) => sum + (model.status === "ready" ? model.bytes : model.done), 0);
    return Math.floor(100 * moved / Math.max(1, bytes));
  };

  /** The choice that the saved settings already make, so a second visit starts where the person left. */
  function savedChoice(): Choice {
    const engine = host.settings().summary.engine;
    if (engine.kind === "provider") return "provider";
    if (engine.kind === "local" && host.state()?.models.local.status !== "missing") return "local";
    return "chatgpt";
  }

  /** The first step that still waits for something. */
  function firstOpen(): number {
    if (!microphoneAsked()) return 0;
    // Both jobs: a Formatting engine that misses its sign-in, service or model waits here as the summary's does.
    const set = (engine: MeetingEngine) => engine.kind === "plan" ? host.state()?.plans[engine.plan].signedIn === true
      : engine.kind === "provider" ? host.servers().some(server => server.id === engine.server)
      : host.state()?.models.local.status !== "missing";
    const { format, summary } = host.settings();
    if (!set(summary.engine) || !set(format.engine)) return 1;
    if (!downloadsStarted()) return 2;
    return 3;
  }

  /** The chosen engine for both jobs: the summary, and the formatting of the live text. */
  function applyChoice(): void {
    const engine: MeetingEngine = choice === "chatgpt" ? { kind: "plan", plan: "chatgpt" } : choice === "local" ? { kind: "local" } : provider()!;
    host.chooseEngine("summary", engine);
    host.chooseEngine("format", engine);
  }

  const finish = (): void => host.update(current => ({ ...current, firstUseDone: true }));

  // --- Moving between steps ------------------------------------------------------------------------------------------

  function go(to: number): void {
    const from = step;
    step = Math.max(0, Math.min(STEPS.length - 1, to));
    windowBox.dataset.direction = step < from ? "back" : "forward";
    showPage();
    render();
    // The question of the new step takes the focus once it shows (after the old page faded out), so a screen reader reads it.
    const at = step;
    const focus = (tries: number): void => {
      if (step !== at || !dialog.isOpen()) return;
      if (!pages[at].root.hidden) pages[at].heading.focus({ preventScroll: true });
      else if (tries < 40) window.setTimeout(() => focus(tries + 1), 25);
    };
    focus(0);
  }

  back.addEventListener("click", () => (inVoice ? leaveVoice() : go(step - 1)));
  next.addEventListener("click", () => {
    if (next.disabled) return;
    if (step === 1) applyChoice();
    go(step + 1);
  });
  done.addEventListener("click", () => {
    finish();
    dialog.close();
  });
  record.addEventListener("click", () => {
    finish();
    dialog.close();
    host.record();
  });
  // Enter on the page goes on, as Continuar does; a control that uses Enter itself keeps it.
  windowBox.addEventListener("keydown", event => {
    if (event.key !== "Enter" || event.isComposing) return;
    const target = event.target as HTMLElement;
    if (target.closest("button, select, input, textarea, a")) return;
    event.preventDefault();
    if (step < 3) next.click();
  });

  const dialog = mountWindow(shell, close, {
    // Closing the steps ends a reading of "Tu voz", and its body goes back to its own window.
    onClose: () => {
      if (inVoice) host.voice.closeInline();
      inVoice = false;
      host.voice.embed();
    },
    // Escape in "Tu voz" goes back to Prueba first.
    escape: () => {
      if (!inVoice) return false;
      leaveVoice();
      return true;
    },
  });

  // The window keeps one height through its steps, that of the tallest: every step stays in the one cell of the grid of
  // `.primer-pages`, a hidden one unseen (meetings.css), so a step change only changes what shows.

  // --- The state -----------------------------------------------------------------------------------------------------

  function render(): void {
    const state = host.state();
    marks.forEach((mark, at) => {
      mark.toggleAttribute("data-done", at < step);
      if (at === step) mark.setAttribute("aria-current", "step");
      else mark.removeAttribute("aria-current");
    });
    // The first step has no Back: the close button is its one way out.
    setText(back.querySelector("span")!, t("primerBack"));
    only([back], step === 0 && !inVoice ? [] : [back]);

    // 1. The microphone shows its state, or the one action that changes it.
    const access = state?.microphone ?? "allowed";
    only([microphoneState, allow, openSettings], access === "allowed" ? [microphoneState] : access === "notAsked" ? [allow] : [openSettings]);
    allow.disabled = asking;
    setText(microphone.note, t(access === "allowed" ? "primerMicrophoneAllowed" : access === "notAsked" ? "primerMicrophoneNotAsked" : "primerMicrophoneDenied"));
    microphone.note.toggleAttribute("data-warning", access === "denied");

    // 2. The cards: the chosen one says it is ready in its own words, or carries the action that makes it ready.
    const ready = choiceReady();
    const server = provider();
    const serverName = server ? host.servers().find(item => item.id === server.server)?.name ?? "" : "";
    for (const { option, card, note, action, mark, root } of cards) {
      const on = option.id === choice;
      // A device with little memory hears it here, before it picks this device and downloads its model.
      const short = state?.models.local.fit === "short" ? ` ${t("meetingsModelMemoryShort")}` : "";
      const said = option.id === "local" ? `${fill(t(option.note), { size: sizeOf(state?.models.local.bytes ?? 0) })}${short}`
        : on && ready ? fill(t(option.id === "chatgpt" ? "primerSignedIn" : "primerServiceReady"), { name: serverName })
        : t(option.note);
      setText(note, said);
      setAttribute(card, "aria-checked", String(on));
      card.tabIndex = on ? 0 : -1;
      if (action && mark) {
        const end = on ? (ready ? mark : action) : undefined;
        setSlot(action, end === action);
        setSlot(mark, end === mark);
        root.toggleAttribute("data-action", end !== undefined);
        if (end) root.style.setProperty("--primer-action", `${end.offsetWidth}px`);
      }
    }

    // 3. The rows of what the choice needs.
    models.render();

    // 4. The tests.
    // The voice test measures with the models of the transcription, so it waits for them, and says so.
    const modelsReady = transcriptionReady();
    tryVoice.disabled = !modelsReady;
    setText(voice.note, t(!modelsReady ? "primerVoiceWait" : host.voice.enrolled() ? "primerVoiceSaved" : "primerVoiceNote"));
    const local = host.settings().summary.engine.kind === "local";
    trySummary.disabled = local && state?.models.local.status !== "ready";
    setText(summary.note, t(trySummary.disabled ? "primerSummaryLocalNote" : "primerSummaryNote"));

    const share = transcriptionPercent();
    downloadsBar.set(share / 100);
    setText(downloadsPercent, `${share}%`);
    only([downloadsProgress, downloadsReady], modelsReady ? [downloadsReady] : [downloadsProgress]);
    setText(downloadsRow.note, t(modelsReady ? "primerDownloadsRowReady" : "primerDownloadsRowWait"));

    // The foot: Continuar until the last step, then Listo and Empezar a grabar.
    const blocked: Message | null = step === 0 && !microphoneAsked() ? "primerAskFirst"
      : step === 1 && !ready ? (choice === "chatgpt" ? "primerSignInNeed" : "primerAddServiceNeed")
      : step === 2 && !downloadsStarted() ? "primerDownloadFirst"
      : null;
    next.disabled = blocked !== null;
    // One filled button in the window: the step's own action leads while Continuar waits, then Continuar leads.
    setTone(next, blocked === null ? "primary" : "secondary");
    // The last step says how far the downloads are in its own row, so its foot holds only its buttons.
    const waiting = !modelsReady ? fill(t("primerRecordWait"), { percent: `${share}%` }) : "";
    const footText = blocked !== null && !inVoice ? t(blocked) : "";
    setText(reason, footText);
    reason.toggleAttribute("data-empty", footText === "");
    setText(next.querySelector("span")!, t("primerContinue"));
    if (blocked) nextTip.setAttribute("data-tip", t(blocked));
    else nextTip.removeAttribute("data-tip");
    const last = step === 3;
    // In "Tu voz" the foot holds only Atrás: the reading has its own actions, and one filled button (Terminar).
    only([done, nextTip, recordTip], inVoice ? [] : last ? [done, recordTip] : [nextTip]);
    record.disabled = !modelsReady;
    // One filled button: Listo while Record waits, then Record leads and Listo steps back.
    setTone(done, modelsReady ? "secondary" : "primary");
    if (record.disabled) recordTip.setAttribute("data-tip", waiting);
    else recordTip.removeAttribute("data-tip");
    host.refreshIcons();
  }

  return {
    /** Opens the steps: at the first one that waits (from Grabar), or at the start (from the settings). */
    open(from: HTMLElement, fromStart = false): void {
      choice = savedChoice();
      step = fromStart ? 0 : firstOpen();
      inVoice = false;
      // The body of "Tu voz" stays in its page while the steps are open, so the tallest page counts it too.
      host.voice.embed(voiceHolder);
      showPage();
      render();
      dialog.open(from, pages[step].heading);
      // The tallest step is the downloads with every model a choice can add, so the window takes that height once it is
      // laid out, and a choice never makes it grow.
      pagesHost.toggleAttribute("data-measure", true);
      pagesHost.style.setProperty("--pages-height", `${pagesHost.scrollHeight}px`);
      pagesHost.removeAttribute("data-measure");
      void host.refresh();
    },
    isOpen: () => dialog.isOpen(),
    render(): void {
      if (dialog.isOpen()) render();
    },
    retranslate(): void {
      retranslate();
      models.retranslate();
      render();
    },
  };
}
