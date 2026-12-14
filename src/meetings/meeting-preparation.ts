import { desktop, type MeetingModelKind, type MeetingsModelState, type MeetingsState } from "../bridge/desktop";
import { formatBytes } from "../bridge/files";
import type { MeetingSource } from "../bridge/meeting-types";
import type { Message } from "../i18n/messages";
import { fill, h, icon, labels, setText } from "../ui/dom";
import { setHidden } from "../ui/motion";
import { actionButton, confirmInline, iconButton, notice, setTone, settingRow, switchControl, tip } from "../ui/ui";
import { setSlot } from "./meetings-models";

type Host = {
  translate(key: Message): string;
  state(): MeetingsState | undefined;
  refresh(): Promise<void>;
  sources(): Promise<MeetingSource[]>;
  start(source: string, capture: { screens: boolean; names: boolean } | null, from: HTMLElement): Promise<void>;
  notes(from: HTMLElement): Promise<void>;
  initialCapture(): { screens: boolean; names: boolean };
  speechModels(): MeetingModelKind[];
  test(from: HTMLElement): Promise<void>;
  /** Opens the guided setup of Meetings, or its settings. */
  configure(from: HTMLElement): void;
  language(): string;
  fail(error: unknown): void;
};

export function mountPreparation(host: Host) {
  const t = host.translate;
  const { bind, retranslate, track } = labels(t);
  let sources: MeetingSource[] = [];
  const windowAvailable = () => sources.some(item => item.key === selected && item.shares);
  let selected = "";
  let loading = false;
  let didLoad = false;
  let busy = false;
  let generation = 0;

  const title = bind(h("h2", { class: "meeting-page-title", tabindex: "-1", id: "meeting-prep-title" }), "meetingPrepTitle");
  const intro = bind(h("p", { class: "meeting-page-intro" }), "meetingPrepIntro");
  const sourceLabel = bind(h("span", { id: "meeting-prep-source" }), "meetingPrepAudio");
  const sourceNote = h("span", { class: "setting-note" });
  const source = h("select", { "aria-labelledby": sourceLabel.id });
  const sourceRow = settingRow({
    icon: "mic", label: sourceLabel, note: sourceNote, class: "meetings-row",
    control: h("span", { class: "group-by-control meeting-prep-select" }, source, icon("chevron-down")),
  });
  source.addEventListener("change", () => {
    selected = source.value;
    if (!windowAvailable()) {
      screens.input.checked = false;
      names.input.checked = false;
    }
    render();
  });

  const screenLabel = bind(h("span", { id: "meeting-prep-screen" }), "meetingsSharedScreens");
  const screens = switchControl({ attributes: { "aria-labelledby": screenLabel.id } });
  const screensRow = settingRow({
    icon: "monitor", label: screenLabel, class: "meetings-row",
    note: bind(h("span", { class: "setting-note" }), "meetingPrepScreensNote"),
    control: screens.root,
  });
  screens.input.addEventListener("change", render);
  const namesLabel = bind(h("span", { id: "meeting-prep-names" }), "meetingsVoiceNames");
  const names = switchControl({ attributes: { "aria-labelledby": namesLabel.id } });
  const namesRow = settingRow({
    icon: "users", label: namesLabel, class: "meetings-row",
    note: bind(h("span", { class: "setting-note" }), "meetingsVoiceNamesNote"),
    control: names.root,
  });

  function check(glyph: string, word: Message, control?: HTMLElement, note?: HTMLElement) {
    const value = h("span", { class: "meeting-check-state" });
    const state = h("span", { class: "meeting-check", role: "status" }, value);
    return {
      row: settingRow({
        icon: glyph, label: bind(h("span"), word), note, class: "meetings-row",
        control: h("span", { class: "meetings-end" }, state, control),
      }),
      value,
      state,
    };
  }

  const allow = actionButton({ label: bind(h("span"), "primerAllow") });
  const microphoneSettings = actionButton({ label: bind(h("span"), "primerOpenSettings") });
  const permission = bind(h("span", { class: "setting-note", hidden: true }), "meetingPrepMicPermission");
  const microphone = check("mic", "primerMicrophone", h("span", {}, allow, microphoneSettings), permission);

  /**
   * One model the meeting uses: what it does and how big it is, and its own way to download, pause or resume, so the
   * person chooses what to fetch. `skip` turns off the option that needs it (only Shared screens does).
   */
  function modelRow(glyph: string, word: Message, kinds: () => MeetingModelKind[], noteKey: Message, skip?: () => void) {
    const note = h("span", { class: "setting-note" });
    const value = h("span", { class: "meeting-check-state" });
    const state = h("span", { class: "meeting-check", role: "status" }, value);
    const getWords = bind(h("span"), "meetingsDownload");
    const get = actionButton({ label: getWords, icon: "download", class: "meetings-fade" });
    // As everywhere a model downloads: Download, then pause (or resume) and cancel in one place that only crossfades,
    // and cancel asks over the whole row.
    const pause = iconButton({ icon: "pause", label: t("meetingPrepPause") });
    const resume = iconButton({ icon: "play", label: t("meetingsModelResume") });
    for (const control of [pause.root, resume.root]) control.classList.add("meetings-fade");
    const askWords = h("span");
    const yesWords = h("span");
    const ask = confirmInline({
      question: askWords, yes: yesWords, yesIcon: "circle-x", class: "meetings-row-ask meetings-fade",
      onYes: () => {
        setSlot(ask.root, false);
        run(async () => {
          await Promise.all(models().filter(([, model]) => model.status === "downloading" || model.status === "paused").map(([kind]) => desktop.cancelMeetingModel(kind)));
          await host.refresh();
        });
      },
      onNo: () => setSlot(ask.root, false),
    });
    setSlot(ask.root, false);
    const cancel = iconButton({ icon: "x", label: t("meetingsModelCancel"), onClick: () => {
      const came = models().reduce((sum, [, model]) => sum + (model.status === "ready" ? 0 : model.done), 0);
      setText(askWords, fill(t("meetingsModelCancelAsk"), { size: formatBytes(came, host.language()) }));
      setText(yesWords, t("meetingsModelCancelYes"));
      setSlot(ask.root, true);
      ask.no.focus();
    } });
    const running = h("span", { class: "meetings-fade meetings-setup-running" }, h("span", { class: "meetings-stack" }, pause.root, resume.root), cancel.root);
    const skipButton = skip ? actionButton({ label: bind(h("span"), "meetingPrepSkipScreens"), icon: "x" }) : undefined;
    const skipTip = skipButton ? tip({ textKey: "meetingPrepSkipScreensTip" }, skipButton) : undefined;
    const row = settingRow({
      icon: glyph, label: bind(h("span"), word), note, class: "meetings-row meeting-prep-model",
      control: h("span", { class: "meetings-end" }, state, h("span", { class: "meetings-stack" }, get, running), skipTip, ask.root),
    });
    const models = () => kinds().map(kind => [kind, host.state()?.models[kind]] as const)
      .filter((entry): entry is readonly [MeetingModelKind, MeetingsModelState] => entry[1] !== undefined);
    get.addEventListener("click", () => run(async () => {
      await Promise.all(models().filter(([, model]) => model.status === "missing" || model.status === "paused").map(([kind]) => desktop.downloadMeetingModel(kind)));
      await host.refresh();
    }));
    pause.button.addEventListener("click", () => run(async () => {
      await Promise.all(models().filter(([, model]) => model.status === "downloading").map(([kind]) => desktop.pauseMeetingModel(kind)));
      await host.refresh();
    }));
    resume.button.addEventListener("click", () => run(async () => {
      await Promise.all(models().filter(([, model]) => model.status === "paused").map(([kind]) => desktop.downloadMeetingModel(kind)));
      await host.refresh();
    }));
    skipButton?.addEventListener("click", () => skip?.());
    return {
      row,
      draw(): void {
        const list = models().map(([, model]) => model);
        const bytes = list.reduce((sum, model) => sum + model.bytes, 0);
        const done = list.reduce((sum, model) => sum + (model.status === "ready" ? model.bytes : model.done), 0);
        const percent = Math.floor(100 * done / Math.max(1, bytes));
        const ready = list.length > 0 && list.every(model => model.status === "ready");
        const moving = list.some(model => model.status === "downloading");
        const paused = !moving && list.some(model => model.status === "paused");
        setText(note, fill(t(noteKey), { name: list.map(model => model.name).join(" · "), size: formatBytes(bytes, host.language()) }));
        setText(value, !list.length ? t("meetingPrepChecking") : ready ? t("meetingPrepReady")
          : fill(t(moving ? "meetingPrepProgress" : paused ? "meetingPrepPaused" : "meetingPrepMissing"), { percent }));
        state.dataset.ready = String(ready);
        setHidden(value, !ready && !moving && !paused && list.length > 0);
        setSlot(get, !ready && !moving && !paused && list.length > 0);
        setSlot(running, moving || paused);
        setSlot(pause.root, moving);
        setSlot(resume.root, paused);
        if (!moving && !paused) setSlot(ask.root, false);
        if (skipTip) setHidden(skipTip, ready);
        for (const button of [get, pause.button, resume.button, cancel.button]) button.disabled = busy;
        pause.setLabel(t("meetingPrepPause"));
        resume.setLabel(t("meetingsModelResume"));
        cancel.setLabel(t("meetingsModelCancel"));
      },
      ready: () => models().length > 0 && models().every(([, model]) => model.status === "ready"),
      missing: () => models().filter(([, model]) => model.status !== "ready").reduce((sum, [, model]) => sum + model.bytes - model.done, 0),
      moving: () => models().some(([, model]) => model.status === "downloading"),
    };
  }
  const speech = modelRow("audio-lines", "meetingPrepSpeech", () => host.speechModels(), "meetingPrepSpeechNote");
  const voices = modelRow("users", "meetingPrepVoices", () => ["voices"], "meetingPrepVoicesNote");
  const screenModel = modelRow("monitor", "meetingPrepScreenModels", () => ["screens"], "meetingPrepScreensModelNote", () => {
    screens.input.checked = false;
    render();
  });
  const download = actionButton({ label: bind(h("span"), "meetingPrepDownloadAll"), icon: "download" });
  const modelMessage = h("span");
  const modelNotice = notice({ icon: "info", text: modelMessage, action: download, class: "meeting-prep-notice" });
  const withoutScreens = bind(h("p", { class: "setting-note meeting-prep-status" }), "meetingPrepWithoutScreens");
  const test = actionButton({ label: bind(h("span"), "meetingPrepTest"), icon: "mic" });
  const notes = actionButton({ label: bind(h("span"), "meetingPrepNotes"), icon: "notebook-pen" });
  const configure = actionButton({ label: bind(h("span"), "meetingPrepConfigure"), icon: "sliders-horizontal" });
  const start = actionButton({ label: bind(h("span"), "meetingsRecord"), icon: "circle-dot", tone: "primary" });
  configure.addEventListener("click", () => host.configure(configure));

  const status = h("p", { class: "setting-note meeting-prep-status", role: "status" });
  const panel = h("div", { class: "meeting-paper meeting-prep" }, title, intro,
    h("section", { class: "meeting-page-section" }, bind(h("h3"), "meetingPrepCapture"), sourceRow, screensRow, namesRow),
    h("section", { class: "meeting-page-section" }, bind(h("h3"), "meetingPrepChecks"), microphone.row, speech.row, voices.row, screenModel.row),
    modelNotice, withoutScreens, status,
    h("div", { class: "meeting-paper-actions" }, notes, h("span", { class: "meeting-paper-spacer" }), configure, test, start));
  const root = h("div", { class: "meeting-paper-scroll", "aria-label": t("meetingPrepTitle") }, panel);
  bind(root, "meetingPrepTitle", "aria-label");

  function run(action: () => Promise<void>): void {
    if (busy) return;
    busy = true;
    render();
    void action().catch(host.fail).finally(() => {
      busy = false;
      render();
    });
  }

  allow.addEventListener("click", () => run(async () => {
    await desktop.askMeetingMicrophone();
    await host.refresh();
    if (host.state()?.microphone === "allowed") start.focus({ preventScroll: true });
  }));
  microphoneSettings.addEventListener("click", () => run(() => desktop.openMeetingPrivacySettings("microphone")));
  test.addEventListener("click", () => run(() => host.test(test)));
  notes.addEventListener("click", () => run(() => host.notes(notes)));
  download.addEventListener("click", () => run(async () => {
    const models = host.state()?.models;
    if (!models) return;
    const missing = requiredKinds()
      .filter(kind => models[kind].status === "missing" || models[kind].status === "paused");
    await Promise.all(missing.map(kind => desktop.downloadMeetingModel(kind)));
    await host.refresh();
  }));
  // Shared screens wait for their model only: without it this meeting records with no pictures, and says so.
  start.addEventListener("click", () => run(async () => {
    const pictures = screens.input.checked && screenModel.ready();
    await host.start(selected, windowAvailable() ? { screens: pictures, names: names.input.checked } : null, start);
  }));

  function showSources(): void {
    source.replaceChildren(
      ...(!selected ? [h("option", { value: "", disabled: true }, t(loading ? "meetingPrepChecking" : "meetingPrepChooseSource"))] : []),
      ...sources.map(({ key, name }) => h("option", { value: key }, fill(t("meetingPrepAppSource"), { name }))),
      h("option", { value: "microphone" }, t("meetingPrepMicSource")),
      h("option", { value: "everything" }, t("meetingPrepAllSource")),
    );
    source.value = selected;
  }
  track(showSources, false);

  /** What recording needs: the speech models and the voices (their voice detector feeds the transcription). */
  function requiredKinds(): MeetingModelKind[] {
    return [...host.speechModels(), "voices"];
  }

  function render(): void {
    const state = host.state();
    const mic = state?.microphone;
    const models = state?.models;
    const required = requiredKinds().map(kind => models?.[kind]);
    const ready = required.every(model => model?.status === "ready");
    const anyMissing = required.some(model => model?.status === "missing" || model?.status === "paused");
    const toFetch = speech.missing() + voices.missing();
    const needsPermission = mic === "notAsked" || mic === "denied";

    function show(check: { value: HTMLElement; state: HTMLElement }, value: Message, done: boolean, percent?: number): void {
      setText(check.value, percent === undefined ? t(value) : fill(t(value), { percent }));
      check.state.dataset.ready = String(done);
    }


    setText(sourceNote, t(selected === "everything" ? "meetingPrepAllNote" : selected === "microphone" ? "meetingPrepMicNote"
      : sources.some(item => item.key === selected && item.browser) ? "meetingPrepBrowserNote"
      : !selected ? "meetingPrepChooseNote" : windowAvailable() ? "meetingPrepAppNote" : "meetingPrepNoWindow"));
    show(microphone, mic === "allowed" ? "primerAllowed" : needsPermission ? "meetingPrepNeedsAccess" : "meetingPrepChecking", mic === "allowed");
    speech.draw();
    voices.draw();
    screenModel.draw();
    setHidden(screenModel.row, !screens.input.checked);
    setText(modelMessage, fill(t("meetingPrepRequiredMissing"), { size: formatBytes(toFetch, host.language()) }));
    setHidden(withoutScreens, !(screens.input.checked && windowAvailable() && !screenModel.ready()));
    setHidden(allow, mic !== "notAsked");
    setHidden(permission, mic !== "notAsked");
    setHidden(microphoneSettings, mic !== "denied");
    setHidden(modelNotice, !anyMissing);
    source.disabled = loading || busy;
    const canWatch = windowAvailable();
    screens.input.disabled = busy || !canWatch;
    names.input.disabled = busy || !canWatch;
    setHidden(namesRow, !canWatch);
    setHidden(screensRow, !canWatch);
    allow.disabled = busy;
    microphoneSettings.disabled = busy;
    download.disabled = busy;
    test.disabled = busy || !ready || mic !== "allowed";
    notes.disabled = busy || !state?.supported;
    start.disabled = busy || !didLoad || !selected || !ready || mic !== "allowed" || !state?.supported;
    setTone(notes, start.disabled ? "primary" : "secondary");
    setTone(start, start.disabled ? "secondary" : "primary");
    setText(status, t(busy ? "meetingPrepOpening" : loading ? "meetingPrepChecking" : !selected ? "meetingPrepChooseSource"
      : !ready && !anyMissing ? "meetingPrepWaiting" : "meetingPrepEmpty"));
  }

  return {
    root, title, render,
    async open(): Promise<void> {
      const open = ++generation;
      loading = true;
      didLoad = false;
      selected = "";
      sources = [];
      screens.input.checked = false;
      names.input.checked = false;
      showSources();
      render();
      try {
        const [found] = await Promise.all([host.sources(), host.refresh()]);
        if (open !== generation) return;
        sources = found;
        selected = found.length === 1 ? found[0].key : found.length === 0 ? "microphone" : "";
        const initial = host.initialCapture();
        screens.input.checked = windowAvailable() && initial.screens;
        names.input.checked = windowAvailable() && initial.names;
        didLoad = true;
      } catch (error) {
        if (open === generation) host.fail(error);
      } finally {
        if (open === generation) {
          loading = false;
          showSources();
          render();
        }
      }
    },
    retranslate(): void { retranslate(); render(); },
  };
}
