import { desktop, type MeetingModelKind, type MeetingsState } from "../bridge/desktop";
import type { MeetingSource } from "../bridge/meeting-types";
import type { Message } from "../i18n/messages";
import { fill, h, icon, labels, setText } from "../ui/dom";
import { setHidden } from "../ui/motion";
import { actionButton, notice, setTone, settingRow, switchControl } from "../ui/ui";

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
  const speech = check("audio-lines", "meetingPrepLocalTranscription");
  const voices = check("users", "meetingPrepVoices");
  const screenModel = check("monitor", "meetingPrepScreenModels");
  const download = actionButton({ label: bind(h("span"), "meetingsDownload"), icon: "download" });
  const modelMessage = bind(h("span"), "meetingPrepModelMissing");
  const modelNotice = notice({ icon: "info", text: modelMessage, action: download, class: "meeting-prep-notice" });
  const test = actionButton({ label: bind(h("span"), "meetingPrepTest") });
  const notes = actionButton({ label: bind(h("span"), "meetingPrepNotes") });
  const start = actionButton({ label: bind(h("span"), "meetingsRecord"), tone: "primary" });

  const status = h("p", { class: "setting-note meeting-prep-status", role: "status" });
  const panel = h("div", { class: "meeting-paper meeting-prep" }, title, intro,
    h("section", { class: "meeting-page-section" }, bind(h("h3"), "meetingPrepCapture"), sourceRow, screensRow, namesRow),
    h("section", { class: "meeting-page-section" }, bind(h("h3"), "meetingPrepChecks"), microphone.row, speech.row, voices.row, screenModel.row),
    modelNotice, status,
    h("div", { class: "meeting-paper-actions" }, notes, h("span", { class: "meeting-paper-spacer" }), test, start));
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
  start.addEventListener("click", () => run(async () => {
    await host.start(selected, windowAvailable() ? { screens: screens.input.checked, names: names.input.checked } : null, start);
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

  function requiredKinds(): MeetingModelKind[] {
    return [...host.speechModels(), "voices", ...(screens.input.checked ? ["screens" as const] : [])];
  }

  function render(): void {
    const state = host.state();
    const mic = state?.microphone;
    const models = state?.models;
    const required = requiredKinds().map(kind => models?.[kind]);
    const ready = required.every(model => model?.status === "ready");
    const anyMissing = required.some(model => model?.status === "missing" || model?.status === "paused");
    const needsPermission = mic === "notAsked" || mic === "denied";

    function show(check: { value: HTMLElement; state: HTMLElement }, value: Message, done: boolean, percent?: number): void {
      setText(check.value, percent === undefined ? t(value) : fill(t(value), { percent }));
      check.state.dataset.ready = String(done);
    }

    function modelState(check: { value: HTMLElement; state: HTMLElement }, model: MeetingsState["models"]["voices"] | undefined): void {
      const key = model?.status === "ready" ? "meetingPrepReady" : model?.status === "downloading" ? "meetingPrepProgress"
        : model ? "meetingPrepMissing" : "meetingPrepChecking";
      show(check, key, model?.status === "ready", model?.status === "downloading" ? Math.floor(100 * model.done / Math.max(1, model.bytes)) : undefined);
    }

    setText(sourceNote, t(selected === "everything" ? "meetingPrepAllNote" : selected === "microphone" ? "meetingPrepMicNote"
      : sources.some(item => item.key === selected && item.browser) ? "meetingPrepBrowserNote"
      : !selected ? "meetingPrepChooseNote" : windowAvailable() ? "meetingPrepAppNote" : "meetingPrepNoWindow"));
    show(microphone, mic === "allowed" ? "primerAllowed" : needsPermission ? "meetingPrepNeedsAccess" : "meetingPrepChecking", mic === "allowed");
    const speechModels = host.speechModels().map(kind => models?.[kind]);
    const speechState = speechModels.find(model => model?.status !== "ready") ?? speechModels[0];
    modelState(speech, speechState);
    modelState(voices, models?.voices);
    modelState(screenModel, models?.screens);
    setHidden(screenModel.row, !screens.input.checked);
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
    test.disabled = busy || speechModels.some(model => model?.status !== "ready") || models?.voices.status !== "ready" || mic !== "allowed";
    notes.disabled = busy || !state?.supported;
    start.disabled = busy || !didLoad || !selected || !ready || mic !== "allowed" || !state?.supported;
    setHidden(start, anyMissing);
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
