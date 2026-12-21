import {
  desktop, type MeetingEngine, type MeetingModelKind, type MeetingPlan, type MeetingRole, type MeetingsModelState, type MeetingsSettings, type MeetingsState,
  type ProviderServerState,
} from "../bridge/desktop";
import { formatBytes } from "../bridge/files";
import { speechModels } from "../bridge/meeting-asr";
import type { Message } from "../i18n/messages";
import { anyIcon } from "../ui/cards";
import { collapse, disclosure, fill, h, icon, labels, setText } from "../ui/dom";
import { moreMenu, type MenuChoice } from "../ui/menus";
import { modelName } from "../ui/model-picker";
import { setHidden, spotlight } from "../ui/motion";
import { actionButton, confirmCard, iconButton, infoTip, progressBar, switchControl, textField } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { summariesChosen } from "../bridge/meeting-summaries";
import { needs, progressOf, setSlot } from "./meeting-readiness";
import { planGlyph } from "./meetings-engine";
import { isLow, planName, usageText } from "./meeting-plans";

/** A job of Meetings: one row of the table, whatever does it. A new job is one more row. */
export type Job = "speech" | "voices" | "format" | "summary" | "slides" | "search";

type Host = {
  translate(key: Message): string;
  language(): string;
  settings(): MeetingsSettings;
  state(): MeetingsState | undefined;
  servers(): ProviderServerState[];
  /** A server that a summary can use: it has its key, or needs none. */
  usable(server: ProviderServerState): boolean;
  /** Whether the controls take input: only the person at a device that supports Meetings sets it up. */
  enabled(): boolean;
  /** Whether the speech model may change now: never while a meeting is recorded. */
  canChooseSpeech(): boolean;
  change(apply: (current: MeetingsSettings) => MeetingsSettings): void;
  /** Uses an engine for the formatting and the summary. A server used for the first time asks its model in its window. */
  useEngine(engine: MeetingEngine | { kind: "provider"; server: string }, from: HTMLElement): void;
  signIn(from: HTMLElement, plan: MeetingPlan): void;
  /** Opens the models of a plan that is signed in: which one writes, and with how much effort. */
  chooseModels(from: HTMLElement, plan: MeetingPlan): void;
  /** Opens the models page on a job: live text, summaries, or slides. */
  chooseRole(role: MeetingRole, from: HTMLElement): void;
  /** Adds a provider: from the catalog, or straight to the form of one template (`openrouter`, `ollama`, `lmstudio`). */
  addProvider(from: HTMLElement, template?: string): void;
  /** What keeps the summaries from working now, apart from a model. */
  engineProblem(): Message | undefined;
  refresh(): Promise<void>;
  refreshIcons(): void;
  fail(error: unknown): void;
};

type Tone = "good" | "warn" | "dim" | undefined;
type Status = "idle" | "missing" | "downloading" | "paused" | "ready";

/**
 * What Meetings does and with what: the one place where it is set. One table of jobs, each row saying who does it, what
 * it takes on this device and how far it is, with its choice, its download and its delete in the row. The same table is
 * the window that opens by itself the first time, from the status of the library and from every notice that something is
 * missing, and the first block of the settings. Who does a job is chosen in one list (`mountPicker`), the same for every
 * job, so a new provider or model is one more line of it and never a new screen.
 */
export function mountJobs(host: Host) {
  // The page of the models takes the whole view: the table and its list close before it opens.
  const windowHost: Host = {
    ...host,
    chooseModels: (from, plan) => {
      dialog.close();
      host.chooseModels(from, plan);
    },
    chooseRole: (role, from) => {
      dialog.close();
      host.chooseRole(role, from);
    },
  };
  const picker = mountPicker(windowHost);
  const inWindow = table(windowHost, picker.open, "full");
  const inSettings = table(host, picker.open, "advanced");
  const shell = document.getElementById("meetings-jobs-window")!;
  document.getElementById("meetings-jobs-body")!.append(inWindow.root);
  const dialog = mountWindow(shell, document.getElementById("meetings-jobs-close") ?? undefined);

  return {
    /** Local on-device models (Advanced mode + download controls) for Settings › AI. */
    advancedBlock: inSettings.root,
    /** Opens the window, on the row of a job when one is named: what leads here says what it came for. */
    open(from: HTMLElement, job?: Job): void {
      inWindow.render();
      dialog.open(from);
      if (job) window.setTimeout(() => inWindow.show(job), 260);
    },
    /** Opens the list of who does a job (the same list as the rows' Change), without the table behind it. */
    pick: (which: "speech" | "summary", from: HTMLElement) => picker.open(which, from),
    /** Lights the row of a job in the settings. */
    show: (job: Job) => inSettings.show(job),
    isOpen: () => dialog.isOpen(),
    render(): void {
      inSettings.render();
      if (dialog.isOpen()) inWindow.render();
      picker.render();
    },
    retranslate(): void {
      inSettings.retranslate();
      inWindow.retranslate();
      picker.retranslate();
    },
  };
}

function table(host: Host, pick: (job: "speech" | "summary", from: HTMLElement) => void, layout: "full" | "advanced") {
  const t = host.translate;
  const { bind, retranslate } = labels(t);
  const size = (bytes: number) => formatBytes(bytes, host.language());
  const settings = () => host.settings();
  const models = () => host.state()?.models;
  const send = (kinds: MeetingModelKind[], act: (kind: MeetingModelKind) => Promise<void>) =>
    void Promise.all(kinds.map(act)).then(() => host.refresh()).catch(host.fail);
  // A name never breaks at its hyphen ("Qwen3-VL"): the non-breaking hyphen keeps it whole when the line wraps.
  const names = (kinds: MeetingModelKind[]) => kinds.map(kind => (models()?.[kind].name ?? "").replace(/-/g, "\u2011")).join(" + ");
  const chosen = () => summariesChosen(settings());

  type Spec = {
    id: Job; glyph: string; title: Message;
    /** What the job does, in full: the "i" beside its name. */
    info: Message;
    /** Every model this job may keep on this device, in use or not: what its Delete offers. */
    all(): MeetingModelKind[];
    /** The models it uses now: none while it is off, not chosen, or done elsewhere. */
    active(): MeetingModelKind[];
    /** The line under its name: who does it. */
    line(): string;
    /** What its state says while it uses no model here. */
    idle(): { text: string; tone?: Tone };
    /** The line of the row warns: a plan with little left. */
    warn?(): boolean;
    control?: HTMLElement;
    /** Optional direct trailing action in place of the More menu (e.g. remove AI model). */
    endAction?: HTMLElement;
    draw?(): void;
  };

  function row(spec: Spec) {
    const line = h("span", { class: "setting-note meetings-job-line" });
    const stateText = h("span", { class: "meetings-job-state meetings-fade" });
    const bar = progressBar();
    const percentText = h("span", { class: "meetings-percent" });
    const progress = h("span", { class: "meetings-progress meetings-fade" }, bar.root, percentText);
    const moving = () => spec.active().filter(kind => models()?.[kind].status === "downloading" || models()?.[kind].status === "paused");
    const pause = iconButton({ icon: "pause", label: t("meetingsModelPause"), onClick: () => send(spec.active().filter(kind => models()?.[kind].status === "downloading"), desktop.pauseMeetingModel) });
    const resume = iconButton({ icon: "play", label: t("meetingsModelResume"), onClick: () => send(spec.active().filter(kind => models()?.[kind].status === "paused"), desktop.downloadMeetingModel) });
    // Cancel stops the download and deletes what came: it asks first at its button.
    const askWords = h("span");
    const yesWords = h("span");
    const ask = confirmCard({
      question: askWords, yes: yesWords, yesIcon: "circle-x",
      onYes: () => send(moving(), desktop.cancelMeetingModel),
    });
    const cancel = iconButton({ icon: "x", label: t("meetingsModelCancel"), onClick: () => {
      const done = moving().reduce((sum, kind) => sum + (models()?.[kind].done ?? 0), 0);
      setText(askWords, fill(t("meetingsModelCancelAsk"), { size: size(done) }));
      setText(yesWords, t("meetingsModelCancelYes"));
      ask.open(cancel.button);
    } });
    for (const control of [pause.root, resume.root]) control.classList.add("meetings-fade");
    const run = h("span", { class: "meetings-job-run meetings-fade" }, h("span", { class: "meetings-stack" }, pause.root, resume.root), cancel.root);

    /** Delete of each model of this job that is here, with what stops working without it. */
    // What offers no choice (the voices, the search model) is never deleted here: the app would download it again.
    const deletes = (): MenuChoice[] => spec.all().filter(kind => models()?.[kind].status === "ready").map((kind, _, here) => {
      const model = models()![kind];
      const consequence = kind === "voices" || speechModels(settings()).includes(kind) ? "jobsDeleteRecording"
        : spec.active().includes(kind) ? "jobsDeleteUsed" : "jobsDeleteUnused";
      return {
        // One model needs no name: the row already says whose it is. The size it frees is part of the question.
        glyph: "trash-2", label: here.length > 1 ? fill(t("jobsDelete"), { model: model.name }) : t("meetingsModelDelete"), danger: true,
        question: t("jobsDeleteAsk"), detail: `${fill(t("jobsDeleteFrees"), { size: size(model.disk) })} ${t(consequence)}`,
        run: () => desktop.deleteMeetingModel(kind).then(() => host.refresh()),
      };
    });
    const more = moreMenu({ label: t("jobsMore"), choices: deletes, fail: host.fail, refreshIcons: host.refreshIcons });
    const moreSlot = h("span", { class: "meetings-job-more meetings-fade" }, more.root);
    const endSlot = spec.endAction ? h("span", { class: "meetings-job-more" }, spec.endAction) : moreSlot;

    const root = h("div", { class: "meetings-job", "data-job": spec.id },
      icon(spec.glyph),
      h("span", { class: "meetings-job-text" },
        h("span", { class: "meetings-job-name" }, bind(h("span", { class: "meetings-job-title" }), spec.title), infoTip({ textKey: spec.info })),
        line),
      h("span", { class: "meetings-stack meetings-job-status" }, stateText, progress),
      run,
      h("span", { class: "meetings-job-choice" }, spec.control),
      endSlot);

    function render(): void {
      const all = models();
      if (!all) return;
      const active = spec.active().map(kind => all[kind]);
      const open = active.filter(model => model.status !== "ready");
      const status: Status = !active.length ? "idle" : !open.length ? "ready"
        : open.some(model => model.status === "downloading") ? "downloading" : open.some(model => model.status === "paused") ? "paused" : "missing";
      const failed = active.find(model => model.status === "missing" && model.error);
      setText(line, failed ? t(failed.error as Message) : spec.line());
      line.toggleAttribute("data-warn", Boolean(failed) || Boolean(spec.warn?.()));
      const idle = spec.idle();
      const bytes = open.reduce((sum, model) => sum + model.bytes, 0);
      const done = open.reduce((sum, model) => sum + model.done, 0);
      setText(stateText, status === "idle" ? idle.text
        : status === "ready" ? fill(t("jobsReady"), { size: size(active.reduce((sum, model) => sum + model.disk, 0)) })
        : fill(t("jobsMissing"), { size: size(bytes - done) }));
      root.dataset.state = status;
      root.dataset.tone = status === "idle" ? idle.tone ?? "" : status === "ready" ? "good" : status === "missing" ? "warn" : "";
      const runs = status === "downloading" || status === "paused";
      bar.set(done / Math.max(1, bytes));
      bar.paused(status === "paused");
      setText(percentText, runs ? `${Math.floor(100 * done / Math.max(1, bytes))}%` : "");
      setSlot(stateText, !runs);
      setSlot(progress, runs);
      setSlot(run, runs);
      setSlot(pause.root, status === "downloading");
      setSlot(resume.root, status === "paused");
      // A question about a download that is gone has nothing left to ask.
      if (!runs) ask.close();
      if (!spec.endAction) setSlot(moreSlot, host.enabled() && spec.all().some(kind => all[kind].status === "ready"));
      for (const button of [pause.button, resume.button, cancel.button]) button.disabled = !host.enabled();
      pause.setLabel(t("meetingsModelPause"));
      resume.setLabel(t("meetingsModelResume"));
      cancel.setLabel(t("meetingsModelCancel"));
      more.setLabel(t("jobsMore"));
      spec.draw?.();
    }
    return { id: spec.id, root, render, kinds: spec.active };
  }

  // --- The jobs ------------------------------------------------------------------------------------------------------

  const choiceWords = () => h("span");
  const speechWords = choiceWords();
  const speechChange = actionButton({ icon: "list-checks", label: speechWords });
  speechChange.addEventListener("click", () => pick("speech", speechChange));
  const speech = row({
    id: "speech", glyph: "audio-lines", title: "needSpeech", info: "jobsInfoSpeech",
    all: () => ["transcription", "cohereNano"],
    active: () => speechModels(settings()),
    line: () => fill(t("jobsOnDevice"), { model: names(speechModels(settings())) }),
    idle: () => ({ text: "" }),
    control: speechChange,
    draw: () => {
      setText(speechWords, t("jobsChange"));
      speechChange.disabled = !host.enabled() || !host.canChooseSpeech();
    },
  });

  const voices = row({
    id: "voices", glyph: "users", title: "needVoices", info: "jobsInfoVoices",
    all: () => [], active: () => ["voices"],
    line: () => names(["voices"]),
    idle: () => ({ text: "" }),
  });

  /** A model of a service by its name, never its id. */
  const named = (id: string | undefined | null) => (id ? modelName(id) : "");
  const effortWordOf = (effort: MeetingsSettings["summary"]["effort"]) =>
    effort ? fill(t("meetingsEffortWord"), { effort: t(effort === "low" ? "meetingsEffortLow" : effort === "medium" ? "meetingsEffortMedium" : "meetingsEffortHigh").toLowerCase() }) : "";
  const profileLine = (role: MeetingRole, emptyKey: Message, withUsage = false) => {
    const { engine, effort } = settings()[role];
    if (engine.kind === "unset") return t(emptyKey);
    if (engine.kind === "plan") {
      return [
        planName(engine.plan, t),
        named(engine.model ?? host.state()?.suggested[role][engine.plan]),
        effortWordOf(effort),
        withUsage ? usageText(host.state()?.plans[engine.plan].usage, t, host.language()) : "",
      ].filter(Boolean).join(" · ");
    }
    return [host.servers().find(server => server.id === engine.server)?.name, named(engine.model)].filter(Boolean).join(" · ");
  };
  const roleProblem = (role: MeetingRole): Message | undefined => {
    const state = host.state();
    if (!state) return undefined;
    const engine = settings()[role].engine;
    if (engine.kind === "plan" && !state.plans[engine.plan].signedIn) return "problemSignedOut";
    if (engine.kind === "provider" && !host.servers().some(server => server.id === engine.server)) return "problemProvider";
    return undefined;
  };
  /** Direct trash button that unselects the AI model of a role without deleting any provider or local file. */
  const removeButton = (role: MeetingRole) => {
    const remove = iconButton({
      icon: "trash-2",
      label: t("jobsRemoveModel"),
      onClick: () => host.change(current => ({ ...current, [role]: { engine: { kind: "unset" }, effort: null } })),
    });
    const update = () => {
      const has = settings()[role].engine.kind !== "unset";
      remove.button.disabled = !host.enabled() || !has;
      remove.setLabel(t(has ? "jobsRemoveModel" : "jobsRemoveModelNone"));
    };
    return { root: remove.root, update };
  };

  // --- Live text (format) --------------------------------------------------------------------------------------------

  const formatWords = choiceWords();
  const formatChoose = actionButton({ icon: "sliders-horizontal", label: formatWords, onClick: () => {
    const engine = settings().format.engine;
    if (roleProblem("format") === "problemSignedOut" && engine.kind === "plan") host.signIn(formatChoose, engine.plan);
    else host.chooseRole("format", formatChoose);
  } });
  const formatSwitch = switchControl({ attributes: { "aria-label": t("meetingsTaskFormat") } });
  formatSwitch.input.addEventListener("change", () => {
    const formatEnabled = formatSwitch.input.checked;
    host.change(current => ({ ...current, formatEnabled, firstUseDone: true }));
  });
  const formatRemove = removeButton("format");
  const format = row({
    id: "format", glyph: "type", title: "meetingsTaskFormat", info: "jobsInfoFormat",
    all: () => [],
    active: () => [],
    line: () => {
      const problem = settings().formatEnabled ? roleProblem("format") : undefined;
      if (problem) return t(problem);
      return profileLine("format", settings().formatEnabled ? "jobsUnchosen" : "meetingsEngineNone");
    },
    warn: () => settings().formatEnabled && (settings().format.engine.kind === "unset" || Boolean(roleProblem("format"))),
    idle: () => {
      if (!settings().formatEnabled) return { text: t("off"), tone: "dim" };
      if (roleProblem("format")) return { text: t("statusAttention"), tone: "warn" };
      const engine = settings().format.engine;
      if (engine.kind === "unset") return { text: "" };
      return { text: t(engine.kind === "plan" ? "meetingsPlanConnected" : "jobsReadyPlain"), tone: "good" };
    },
    control: h("span", { class: "meetings-job-controls" }, formatChoose, formatSwitch.root),
    endAction: formatRemove.root,
    draw: () => {
      const on = settings().formatEnabled;
      const has = settings().format.engine.kind !== "unset";
      const signedOut = on && roleProblem("format") === "problemSignedOut";
      formatSwitch.input.checked = on;
      formatSwitch.input.disabled = !host.enabled();
      formatSwitch.input.setAttribute("aria-label", t("meetingsTaskFormat"));
      setText(formatWords, t(signedOut ? "meetingsPlanSignIn" : has ? "jobsChange" : "statusChoose"));
      formatChoose.toggleAttribute("data-attention", signedOut || (on && !has));
      formatChoose.disabled = !host.enabled();
      format.root.toggleAttribute("data-unset", on && (!has || Boolean(roleProblem("format"))));
      formatRemove.update();
    },
  });

  // --- Summaries -----------------------------------------------------------------------------------------------------

  const summaryWords = choiceWords();
  const summaryChoose = actionButton({ icon: "sliders-horizontal", label: summaryWords });
  summaryChoose.addEventListener("click", () => {
    const engine = settings().summary.engine;
    // A plan whose sign-in ended asks for it again where the person is, without a list in between.
    if (roleProblem("summary") === "problemSignedOut" && engine.kind === "plan") host.signIn(summaryChoose, engine.plan);
    else if (chosen()) host.chooseRole("summary", summaryChoose);
    else pick("summary", summaryChoose);
  });
  const summarySwitch = switchControl({ attributes: { "aria-label": t("jobsSummary") } });
  summarySwitch.input.addEventListener("change", () => {
    const summariesEnabled = summarySwitch.input.checked;
    host.change(current => ({ ...current, summariesEnabled, firstUseDone: true }));
  });
  const summaryRemove = removeButton("summary");
  /** The plan that writes the summaries has less left than the limit of the person. */
  const lowPlan = () => {
    const engine = settings().summary.engine;
    return settings().summariesEnabled && engine.kind === "plan" && isLow(host.state()?.plans[engine.plan].usage, settings().planLimit);
  };
  const summary = row({
    id: "summary", glyph: "sparkles", title: "jobsSummary", info: "jobsInfoSummary",
    all: () => [],
    active: () => [],
    line: () => {
      const on = settings().summariesEnabled;
      const problem = on ? roleProblem("summary") : undefined;
      if (problem) return t(problem);
      return profileLine("summary", on ? "jobsUnchosen" : "meetingsEngineNone", true);
    },
    warn: () => lowPlan() || (settings().summariesEnabled && Boolean(roleProblem("summary"))),
    idle: () => {
      if (!settings().summariesEnabled) return { text: t("off"), tone: "dim" };
      if (roleProblem("summary") || lowPlan()) return { text: t("statusAttention"), tone: "warn" };
      if (!chosen()) return { text: "" };
      return { text: t(settings().summary.engine.kind === "plan" ? "meetingsPlanConnected" : "jobsReadyPlain"), tone: "good" };
    },
    control: h("span", { class: "meetings-job-controls" }, summaryChoose, summarySwitch.root),
    endAction: summaryRemove.root,
    draw: () => {
      const on = settings().summariesEnabled;
      const signedOut = on && roleProblem("summary") === "problemSignedOut";
      summarySwitch.input.checked = on;
      summarySwitch.input.disabled = !host.enabled();
      summarySwitch.input.setAttribute("aria-label", t("jobsSummary"));
      setText(summaryWords, t(signedOut ? "meetingsPlanSignIn" : chosen() ? "jobsChange" : "statusChoose"));
      summaryChoose.toggleAttribute("data-attention", signedOut || (on && !chosen()));
      summaryChoose.disabled = !host.enabled();
      summary.root.toggleAttribute("data-unset", on && (!chosen() || Boolean(roleProblem("summary"))));
      summaryRemove.update();
    },
  });

  /** What an extra says while it is off: what it would take, or what it still keeps here. */
  const off = (kind: MeetingModelKind) => {
    const model = models()?.[kind];
    return { text: fill(t(model?.status === "ready" ? "jobsOffKept" : "jobsOffSize"), { size: size(model?.status === "ready" ? model.disk : model?.bytes ?? 0) }), tone: "dim" as const };
  };

  // --- Shared slides -------------------------------------------------------------------------------------------------

  const slidesSwitch = switchControl({ attributes: { "aria-label": t("needScreens") } });
  slidesSwitch.input.addEventListener("change", () => {
    const sharedScreens = slidesSwitch.input.checked;
    host.change(current => ({ ...current, sharedScreens, firstUseDone: true }));
  });
  // The model that looks at the frames is the person's choice, as the summaries' is.
  const slidesWords = choiceWords();
  const slidesChoose = actionButton({ icon: "sliders-horizontal", label: slidesWords, onClick: () => {
    const engine = settings().slides.engine;
    if (roleProblem("slides") === "problemSignedOut" && engine.kind === "plan") host.signIn(slidesChoose, engine.plan);
    else host.chooseRole("slides", slidesChoose);
  } });
  const slidesRemove = removeButton("slides");
  const slidesUnchosen = () => settings().sharedScreens && settings().slides.engine.kind === "unset";
  const slides = row({
    id: "slides", glyph: "monitor", title: "needScreens", info: "jobsInfoSlides",
    all: () => [],
    active: () => (settings().sharedScreens ? ["screens"] : []),
    line: () => {
      const problem = settings().sharedScreens ? roleProblem("slides") : undefined;
      if (problem) return t(problem);
      const who = settings().slides.engine.kind === "unset"
        ? (settings().sharedScreens ? t("jobsSlidesUnchosen") : "")
        : profileLine("slides", "jobsSlidesUnchosen");
      return [who, fill(t("jobsSlidesLine"), { model: names(["screens"]) })].filter(Boolean).join(" · ");
    },
    warn: () => slidesUnchosen() || (settings().sharedScreens && Boolean(roleProblem("slides"))),
    idle: () => off("screens"),
    control: h("span", { class: "meetings-job-controls" }, slidesChoose, slidesSwitch.root),
    endAction: slidesRemove.root,
    draw: () => {
      const on = settings().sharedScreens;
      const has = settings().slides.engine.kind !== "unset";
      const signedOut = on && roleProblem("slides") === "problemSignedOut";
      slidesSwitch.input.checked = on;
      slidesSwitch.input.disabled = !host.enabled();
      slidesSwitch.input.setAttribute("aria-label", t("needScreens"));
      setText(slidesWords, t(signedOut ? "meetingsPlanSignIn" : has ? "jobsChange" : "statusChoose"));
      slidesChoose.toggleAttribute("data-attention", signedOut || slidesUnchosen());
      slidesChoose.disabled = !host.enabled();
      slides.root.toggleAttribute("data-unset", on && (!has || Boolean(roleProblem("slides"))));
      slidesRemove.update();
    },
  });

  // Search by topic offers no choice: its model comes by itself, as the voices do.
  const search = row({
    id: "search", glyph: "search", title: "needSearch", info: "jobsInfoSearch",
    all: () => [], active: () => ["embedding"],
    line: () => fill(t("jobsSearchLine"), { model: names(["embedding"]) }),
    idle: () => ({ text: "" }),
  });

  // Local slide detector (YuNet) row inside Advanced mode so users can see downloads and delete local model files without crowding the AI model row.
  const screensLocal = row({
    id: "slides", glyph: "monitor", title: "needScreens", info: "jobsInfoSlides",
    all: () => ["screens"],
    active: () => (settings().sharedScreens ? ["screens"] : []),
    line: () => fill(t("jobsSlidesLine"), { model: names(["screens"]) }),
    idle: () => off("screens"),
  });

  // What the person decides shows at once; what needs no decision (the models that come by themselves) sits under the
  // advanced mode, where it can be seen and where another speech model is chosen.
  const shown = layout === "full" ? [format, summary, slides] : [];
  const folded = [speech, voices, search, screensLocal];
  const rows = [...shown, ...folded];
  const advancedNote = h("span", { class: "setting-note" });
  const advanced = disclosure({ label: [h("span", { class: "meetings-jobs-advanced-words" }, bind(h("span", { class: "setting-label" }), "jobsAdvanced"), advancedNote)] },
    h("div", { class: "meetings-jobs-rows" }, ...folded.map(entry => entry.root)));

  // --- The head and the foot: the whole of it --------------------------------------------------------------------------

  const headState = h("span", { class: "meetings-jobs-state" });
  const head = h("div", { class: "meetings-jobs-head" },
    h("span", { class: "meetings-jobs-names" }, bind(h("h3", { class: "meetings-jobs-title", tabindex: "-1" }), "jobsTitle"), bind(h("span", { class: "setting-note" }), "jobsLead")),
    headState);
  // How far the whole of it is, in one bar: a person who opens nothing else still sees it move.
  const overall = progressBar();
  const overallBox = collapse(h("div", { class: "meetings-jobs-bar" }, overall.root));

  const list = () => needs(settings(), models());
  const withStatus = (...statuses: MeetingsModelState["status"][]) => list().filter(need => statuses.includes(need.model.status)).map(need => need.kind);
  const footNote = h("p", { class: "setting-note meetings-jobs-note" });
  const prepareWords = h("span");
  const prepare = actionButton({ icon: "download", label: prepareWords, tone: "primary", class: "meetings-fade" });
  prepare.addEventListener("click", () => {
    host.change(current => ({ ...current, firstUseDone: true }));
    send(withStatus("missing"), desktop.downloadMeetingModel);
  });
  const pauseAll = iconButton({ icon: "pause", label: t("setupPauseAll"), onClick: () => send(withStatus("downloading"), desktop.pauseMeetingModel) });
  const resumeAll = iconButton({ icon: "play", label: t("setupResumeAll"), onClick: () => send(withStatus("paused"), desktop.downloadMeetingModel) });
  for (const control of [pauseAll.root, resumeAll.root]) control.classList.add("meetings-fade");
  const askAllWords = h("span");
  const askAllYes = h("span");
  const askAll = confirmCard({
    question: askAllWords, yes: askAllYes, yesIcon: "circle-x",
    onYes: () => send(withStatus("downloading", "paused"), desktop.cancelMeetingModel),
  });
  const cancelAll = iconButton({ icon: "x", label: t("setupCancelAll"), onClick: () => {
    const done = list().filter(need => need.model.status === "downloading" || need.model.status === "paused").reduce((sum, need) => sum + need.model.done, 0);
    setText(askAllWords, fill(t("setupCancelAllAsk"), { size: size(done) }));
    setText(askAllYes, t("setupCancelAllYes"));
    askAll.open(cancelAll.button);
  } });
  const running = h("span", { class: "meetings-job-run meetings-fade" }, h("span", { class: "meetings-stack" }, pauseAll.root, resumeAll.root), cancelAll.root);
  // Prepare starts what still waits, also while other downloads run; pause, resume and cancel of them all sit before it.
  const foot = collapse(h("div", { class: "meetings-jobs-foot" }, footNote, running, prepare));

  const root = layout === "full"
    ? h("section", { class: "meetings-jobs" }, head, overallBox.root, h("div", { class: "meetings-jobs-rows" }, ...shown.map(entry => entry.root)), advanced.trigger, advanced.root, foot.root)
    : h("section", { class: "meetings-jobs meetings-jobs-advanced" }, overallBox.root, advanced.trigger, advanced.root, foot.root);

  function render(): void {
    if (!models()) return;
    for (const entry of rows) entry.render();
    const all = list();
    const progress = progressOf(all);
    const percent = `${Math.floor(100 * progress.share)}%`;
    const problem = host.engineProblem();
    setText(headState, progress.moving ? fill(t("statusPreparing"), { percent }) : progress.paused ? fill(t("statusPaused"), { percent })
      : progress.open.length ? fill(t("jobsHeadMissing"), { size: size(progress.left) }) : problem ? t("statusAttention")
      : fill(t("jobsAllReady"), { size: size(all.reduce((sum, need) => sum + need.model.disk, 0)) }));
    headState.dataset.tone = progress.open.length || problem ? "warn" : "good";
    const essentials = all.some(need => need.essential && need.model.status !== "ready");
    setText(footNote, [progress.started ? `${fill(t("statusLeftNote"), { size: size(progress.left) })}.` : fill(t("jobsFoot"), { size: size(progress.left) }),
      essentials ? t("jobsFootRecord") : ""].filter(Boolean).join(" "));
    const missing = all.filter(need => need.model.status === "missing");
    setText(prepareWords, fill(t("jobsPrepareSize"), { size: size(missing.reduce((sum, need) => sum + need.model.bytes, 0)) }));
    foot.set(progress.open.length > 0);
    overall.set(progress.share);
    overall.paused(progress.paused);
    overallBox.set(progress.started);
    // Closed, the advanced mode still says what is here: the models by their names.
    setText(advancedNote, fill(t("jobsAdvancedNote"), { model: names(speech.kinds()) }));
    setSlot(prepare, missing.length > 0);
    setSlot(running, progress.started);
    setSlot(pauseAll.root, progress.moving);
    setSlot(resumeAll.root, progress.paused);
    if (!progress.started) askAll.close();
    prepare.disabled = !host.enabled();
    for (const button of [pauseAll.button, resumeAll.button, cancelAll.button]) button.disabled = !host.enabled();
    pauseAll.setLabel(t("setupPauseAll"));
    resumeAll.setLabel(t("setupResumeAll"));
    cancelAll.setLabel(t("setupCancelAll"));
    host.refreshIcons();
  }

  return {
    root,
    render,
    /** Lights the row of a job, once it is in view. */
    show(job: Job): void {
      const entry = rows.find(item => item.id === job);
      if (entry && folded.includes(entry)) advanced.set(true);
      if (entry) spotlight(entry.root);
    },
    retranslate(): void { retranslate(); render(); },
  };
}

/** One line of the list: who may do a job, with what it means for the person. Every option declares the same. */
/** The provider templates that run a model on this device, which the person loads there: the app recommends none. */
const OWN_SERVERS = ["ollama", "lmstudio"];

type Option = {
  id: string; group: Message; glyph: string; name: string; note: string;
  tags: { text: string; tone?: "good" }[];
  chosen: boolean;
  /** What a press does first, when it is not yet a choice: a sign-in, or the models of a plan. */
  end?: string;
  endIcon?: string;
  pick(from: HTMLElement): void;
};

/**
 * Who does a job: one list for every job, in groups by where the work happens (on this device, with an account the
 * person has, with their key), each option with what it takes and what it sends. A press chooses and the list closes
 * once the choice is saved; a sign-in or a new provider opens over it and comes back here.
 */
function mountPicker(host: Host) {
  const t = host.translate;
  const size = (bytes: number) => formatBytes(bytes, host.language());
  const shell = document.getElementById("meetings-pick-window")!;
  const body = document.getElementById("meetings-pick-body")!;
  const title = document.getElementById("meetings-pick-title")!;
  const filter = textField({ class: "meetings-pick-filter", attributes: { type: "search" } }) as HTMLInputElement;
  const listBox = h("div", { class: "meetings-pick-list", role: "radiogroup" });
  body.append(filter, listBox);
  const dialog = mountWindow(shell, document.getElementById("meetings-pick-close") ?? undefined);
  filter.addEventListener("input", () => render());

  let job: "speech" | "summary" = "summary";
  /** What was chosen when the list opened: the list closes once that changes. */
  let before = "";
  let drawn = "";
  const settings = () => host.settings();
  const models = () => host.state()?.models;
  const choice = () => job === "speech" ? settings().transcriptionEngine ?? "whisper"
    : JSON.stringify(settings().summary.engine) + summariesChosen(settings());

  function speechOptions(): Option[] {
    const all = models();
    if (!all) return [];
    const now = settings().transcriptionEngine ?? "whisper";
    const option = (engine: MeetingsSettings["transcriptionEngine"], kind: MeetingModelKind, note: Message): Option => ({
      id: engine ?? "whisper", group: "jobsGroupDevice", glyph: "audio-lines", name: all[kind].name, note: t(note),
      tags: [{ text: size(all[kind].bytes) }], chosen: now === engine,
      pick: () => (now === engine ? dialog.close() : host.change(current => ({ ...current, transcriptionEngine: engine }))),
    });
    return [option("whisper", "transcription", "jobsWhisperNote"), option("cohereNano", "cohereNano", "jobsNanoNote")];
  }

  function summaryOptions(): Option[] {
    const state = host.state();
    if (!state) return [];
    const engine = settings().summary.engine;
    const options: Option[] = [];
    for (const plan of Object.keys(state.plans) as MeetingPlan[]) {
      const mine = state.plans[plan];
      if (!mine) continue;
      const on = engine.kind === "plan" && engine.plan === plan;
      options.push({
        id: plan, group: "jobsGroupAccount", glyph: planGlyph[plan], name: planName(plan, t),
        note: mine.signedIn ? [t("meetingsPlanConnected"), on ? modelName((engine.model ?? state.suggested.summary[plan]) || "") : "", usageText(mine.usage, t, host.language())].filter(Boolean).join(" · ") : t("jobsPlanNote"),
        end: mine.signedIn ? t("meetingsModelChange") : t("meetingsPlanSignIn"), endIcon: mine.signedIn ? "box" : "log-in",
        tags: plan === "chatgpt" ? [{ text: t("setupTagRecommended"), tone: "good" }] : [], chosen: on && mine.signedIn,
        // A plan that is signed in opens its models, also the one in use: that is where its model and effort change.
        // A sign-in leads there by itself once it ends.
        // The page takes the whole view: the list closes first, so nothing stays over it.
        pick: from => {
          if (!mine.signedIn) return host.signIn(from, plan);
          dialog.close();
          host.chooseModels(from, plan);
        },
      });
    }
    // A server of AI apps, in its group: one on this device (Ollama, LM Studio) runs the model that the person loads there.
    const servers = host.servers().filter(host.usable);
    const serverOption = (server: ProviderServerState, group: Message): Option => {
      const on = engine.kind === "provider" && engine.server === server.id;
      return {
        id: `server:${server.id}`, group, glyph: server.icon || "key-round", name: server.name, note: on ? modelName(engine.model) : t("jobsKeyNote"), tags: [], chosen: on,
        pick: from => (on ? dialog.close() : host.useEngine({ kind: "provider", server: server.id }, from)),
      };
    };
    // A template with no server yet opens its form straight away.
    const addOption = (template: string, group: Message, name: string, note: Message): Option => ({
      id: `add:${template}`, group, glyph: template, name, note: t(note), tags: [], chosen: false, end: t("jobsAddShort"), endIcon: "plus",
      pick: from => host.addProvider(from, template),
    });
    const own = (server: ProviderServerState) => OWN_SERVERS.includes(server.template);
    options.push(...servers.filter(server => !own(server)).map(server => serverOption(server, "jobsGroupKey")));
    if (!servers.some(server => server.template === "openrouter")) options.push(addOption("openrouter", "jobsGroupKey", "OpenRouter", "jobsOpenRouterNote"));
    options.push({
      id: "add", group: "jobsGroupKey", glyph: "plus", name: t("jobsAddProvider"), note: t("jobsAddProviderNote"), tags: [], chosen: false,
      pick: from => host.addProvider(from),
    });
    for (const [template, name] of [["ollama", "Ollama"], ["lmstudio", "LM Studio"]] as const) {
      const mine = servers.filter(server => server.template === template);
      options.push(...(mine.length ? mine.map(server => serverOption(server, "jobsGroupOwnServer")) : [addOption(template, "jobsGroupOwnServer", name, "jobsOwnServerNote")]));
    }
    return options;
  }

  function render(): void {
    if (!dialog.isOpen()) return;
    // The choice was saved: the list has done its job. It waits a moment, so a window over it closes first.
    if (choice() !== before) {
      before = choice();
      window.setTimeout(() => dialog.close(), 160);
    }
    const every = job === "speech" ? speechOptions() : summaryOptions();
    const typed = filter.value.trim().toLowerCase();
    const options = typed ? every.filter(option => option.name.toLowerCase().includes(typed)) : every;
    setText(title, t(job === "speech" ? "jobsPickSpeech" : "jobsPickSummary"));
    filter.placeholder = t("jobsPickFilter");
    filter.setAttribute("aria-label", t("jobsPickFilter"));
    // A short list needs no search: it comes once a job has more options than fit in view.
    setHidden(filter, every.length <= 6);
    const locked = !host.enabled() || (job === "speech" && !host.canChooseSpeech());
    const signature = JSON.stringify([options.map(option => [option.id, option.name, option.note, option.tags, option.chosen, option.end, option.endIcon]), locked, host.language()]);
    if (signature === drawn) return;
    drawn = signature;
    const focused = (document.activeElement as HTMLElement | null)?.dataset.option;
    const nodes: HTMLElement[] = [];
    let group: Message | undefined;
    for (const option of options) {
      if (option.group !== group) {
        group = option.group;
        nodes.push(h("h4", { class: "meetings-pick-group" }, t(group)));
      }
      const button = h("button", { type: "button", class: "meetings-pick-option", role: "radio", "aria-checked": String(option.chosen), "data-option": option.id },
        anyIcon(option.glyph),
        h("span", { class: "meetings-pick-text" },
          h("span", { class: "meetings-pick-name" }, h("span", {}, option.name), ...option.tags.map(tag => h("span", { class: "meetings-pick-tag", "data-tone": tag.tone }, tag.text))),
          h("span", { class: "setting-note" }, option.note)),
        h("span", { class: "meetings-pick-end" }, option.chosen && icon("check"), option.end && !option.chosen ? h("span", { class: "meetings-pick-action" }, icon(option.endIcon ?? "log-in"), option.end) : undefined));
      button.disabled = locked;
      button.addEventListener("click", () => option.pick(button));
      nodes.push(button);
    }
    listBox.replaceChildren(...nodes);
    if (focused) listBox.querySelector<HTMLElement>(`[data-option="${CSS.escape(focused)}"]`)?.focus({ preventScroll: true });
    host.refreshIcons();
  }

  return {
    open(which: "speech" | "summary", from: HTMLElement): void {
      job = which;
      filter.value = "";
      drawn = "";
      before = choice();
      dialog.open(from);
      render();
    },
    render,
    retranslate(): void { drawn = ""; render(); },
  };
}
