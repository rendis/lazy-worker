import { desktop, type MeetingsState } from "../bridge/desktop";
import { formatBytes } from "../bridge/files";
import type { MeetingSource } from "../bridge/meeting-types";
import type { Message } from "../i18n/messages";
import { fill, h, icon, labels, setText } from "../ui/dom";
import { setHidden } from "../ui/motion";
import { askKnown } from "../ui/permission";
import { actionButton, iconButton, notice, progressBar, setTone, textLink } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { canRecord, progressOf, setSlot, type Need } from "./meeting-readiness";

type Host = {
  translate(key: Message): string;
  state(): MeetingsState | undefined;
  /** What is chosen needs on this device, from `meeting-readiness.ts`. */
  needs(): Need[];
  refresh(): Promise<void>;
  sources(): Promise<MeetingSource[]>;
  /** Starts a recording. `watched` says the source has a window whose shared slides and names the settings may read. */
  start(source: string, watched: boolean, from: HTMLElement): Promise<void>;
  notes(from: HTMLElement): Promise<void>;
  test(from: HTMLElement): Promise<void>;
  language(): string;
  /** The summary or the live text is set to the model of this device, which is not here yet. */
  /** Nobody writes the summaries yet: the recording goes on, and its summary waits. */
  engineUnset(): boolean;
  /** Opens the table of jobs, where that model downloads. */
  openJobs(from: HTMLElement): void;
  fail(error: unknown): void;
};

/**
 * Record: with one call in progress and everything here, it starts at once (that call and the microphone), with no step
 * in between. Otherwise a small window asks the one thing it cannot know: which call, or, with none, what sounds on this
 * device and the microphone (chosen) or the microphone alone. The same window says what a recording still waits for (the
 * models, the microphone permission) and Record turns on by itself. It names no model and asks nothing else: shared
 * slides and voice names follow the settings.
 */
export function mountPreparation(host: Host) {
  const t = host.translate;
  const { bind, retranslate } = labels(t);
  let sources: MeetingSource[] = [];
  let selected = "";
  let loading = false;
  let didLoad = false;
  let busy = false;
  let generation = 0;
  const watched = (key: string) => sources.some(item => item.key === key && item.shares);
  const size = (bytes: number) => formatBytes(bytes, host.language());

  const title = h("h3", { class: "meeting-prep-title", tabindex: "-1", id: "meeting-prep-title" });
  const list = h("div", { class: "meeting-prep-sources", role: "radiogroup", "aria-labelledby": title.id });
  const searching = bind(h("p", { class: "setting-note meeting-prep-searching" }), "meetingPrepChecking");

  // The microphone, only while macOS has not allowed it.
  const allow = actionButton({ icon: "mic", label: bind(h("span"), "primerAllow") });
  const microphoneSettings = actionButton({ icon: "settings", label: bind(h("span"), "primerOpenSettings") });
  const microphoneText = h("span");
  const microphone = notice({ icon: "mic", text: microphoneText, action: h("span", {}, allow, microphoneSettings), class: "meeting-prep-notice" });

  // What a recording still waits for: its jobs, how far, and one way to start, pause or resume them.
  const waitTitle = h("strong");
  const waitFigure = h("span", { class: "meetings-status-figure" });
  const waitNote = h("span", { class: "setting-note" });
  const waitBar = progressBar({ class: "meetings-status-bar" });
  const prepare = actionButton({ icon: "download", label: bind(h("span"), "statusPrepare"), class: "meetings-fade" });
  const pause = iconButton({ icon: "pause", label: t("setupPauseAll") });
  const resume = iconButton({ icon: "play", label: t("setupResumeAll") });
  for (const control of [pause.root, resume.root]) control.classList.add("meetings-fade");
  const waiting = h("div", { class: "meeting-prep-wait" },
    h("span", { class: "meetings-status-text" }, h("span", { class: "meetings-status-line" }, waitTitle, waitFigure), waitBar.root, waitNote),
    h("span", { class: "meetings-stack" }, prepare, pause.root, resume.root));

  // The summary will wait for an engine: recording does not.
  const chooseEngine = actionButton({ icon: "sparkles", label: bind(h("span"), "meetingPrepChooseEngine"), class: "meetings-fade" });
  chooseEngine.addEventListener("click", () => host.openJobs(chooseEngine));
  const engineNotice = notice({ icon: "info", text: bind(h("span"), "meetingPrepNoEngine"), action: chooseEngine, class: "meeting-prep-notice" });

  const notes = textLink({ label: bind(h("span"), "meetingPrepNotesOnly") });
  const test = textLink({ label: bind(h("span"), "meetingPrepTest") });
  const start = actionButton({ label: bind(h("span"), "meetingsRecord"), icon: "circle-dot", tone: "primary" });
  const status = h("p", { class: "setting-note meeting-prep-status", role: "status" });
  document.getElementById("meetings-record-body")!.append(title, list, searching, microphone, engineNotice, waiting);
  // Why Record is off is said above the buttons, where the body never scrolls it away.
  document.getElementById("meetings-record-foot")!.before(status);
  document.getElementById("meetings-record-foot")!.append(notes, test, h("span", { class: "action-spacer" }), start);
  const dialog = mountWindow(document.getElementById("meetings-record-window")!, document.getElementById("meetings-record-close") ?? undefined);

  function run(action: () => Promise<void>): void {
    if (busy) return;
    busy = true;
    render();
    void action().catch(host.fail).finally(() => {
      busy = false;
      render();
    });
  }
  const send = (kinds: Need["kind"][], act: (kind: Need["kind"]) => Promise<void>) => run(async () => {
    await Promise.all(kinds.map(act));
    await host.refresh();
  });
  const essentials = () => host.needs().filter(need => need.essential);
  const kindsWith = (...statuses: string[]) => essentials().filter(need => statuses.includes(need.model.status)).map(need => need.kind);
  prepare.addEventListener("click", () => send(kindsWith("missing", "paused"), desktop.downloadMeetingModel));
  pause.button.addEventListener("click", () => send(kindsWith("downloading"), desktop.pauseMeetingModel));
  resume.button.addEventListener("click", () => send(kindsWith("paused"), desktop.downloadMeetingModel));
  allow.addEventListener("click", () => run(async () => {
    // macOS asks only after the window says what for; closing it asks nothing.
    if (!(await askKnown("microphone", t, allow))) return;
    await desktop.askMeetingMicrophone();
    await host.refresh();
  }));
  microphoneSettings.addEventListener("click", () => run(() => desktop.openMeetingPrivacySettings("microphone")));
  test.addEventListener("click", () => run(() => host.test(test)));
  notes.addEventListener("click", () => run(async () => {
    dialog.close();
    await host.notes(notes);
  }));
  start.addEventListener("click", () => run(async () => {
    await host.start(selected, watched(selected), start);
    dialog.close();
  }));

  /** The calls found, then what sounds on this device with the microphone, and the microphone alone. A press chooses one. */
  function drawSources(): void {
    const entries: [string, string, Message, boolean][] = [
      ...sources.map(item => [item.key, item.name, item.browser ? "meetingPrepBrowserNote" : "meetingPrepAppNote", true] as [string, string, Message, boolean]),
      ["everything", t("meetingPrepAllAudio"), "meetingPrepAllNote", false],
      ["microphone", t("meetingPrepMicOnly"), "meetingPrepMicNote", false],
    ];
    list.replaceChildren(...entries.map(([key, name, note, call]) => {
      const button = h("button", { type: "button", class: "meeting-prep-source", role: "radio", "aria-checked": String(key === selected), "data-call": call ? "" : undefined },
        h("span", { class: "meeting-prep-source-check", "aria-hidden": "true" }, icon("check")),
        h("span", { class: "meeting-prep-source-words" }, h("span", { class: "meeting-prep-source-name" }, name), h("span", { class: "setting-note" }, t(note))));
      button.addEventListener("click", () => {
        selected = key;
        for (const other of list.children) other.setAttribute("aria-checked", String(other === button));
        render();
      });
      return button;
    }));
  }

  function render(): void {
    const state = host.state();
    const mic = state?.microphone;
    const all = host.needs();
    const ready = canRecord(all);
    const open = progressOf(all.filter(need => need.essential));
    setHidden(searching, !loading);
    setHidden(list, loading);
    setText(title, t(sources.length ? "meetingPrepWhich" : "meetingPrepNoCall"));

    setText(microphoneText, t(mic === "denied" ? "meetingPrepMicDenied" : "meetingPrepMicPermission"));
    setHidden(microphone, mic !== "notAsked" && mic !== "denied");
    setHidden(allow, mic !== "notAsked");
    setHidden(microphoneSettings, mic !== "denied");
    allow.disabled = microphoneSettings.disabled = busy;

    setHidden(engineNotice, !host.engineUnset());
    setHidden(waiting, ready || !state);
    if (!ready) {
      const missing = open.open;
      setText(waitTitle, fill(t("meetingPrepWaitsFor"), { jobs: [...new Set(missing.map(need => t(need.job)))].join(t("meetingPrepAnd")) }));
      setText(waitFigure, open.started ? `${Math.floor(100 * open.share)}%` : "");
      setText(waitNote, `${size(open.left)} · ${t("meetingPrepTurnsOn")}`);
      waitBar.set(open.share);
      waitBar.paused(open.paused);
      setSlot(prepare, !open.started);
      setSlot(pause.root, open.moving);
      setSlot(resume.root, open.paused);
      pause.setLabel(t("setupPauseAll"));
      resume.setLabel(t("setupResumeAll"));
      prepare.disabled = pause.button.disabled = resume.button.disabled = busy;
    }
    test.disabled = busy || !ready || mic !== "allowed";
    notes.disabled = busy || !state?.supported;
    start.disabled = busy || !didLoad || !selected || !ready || mic !== "allowed" || !state?.supported;
    setTone(start, "primary");
    // Record is off only for a reason that the page states: nothing chosen yet, the models, or the microphone.
    const reason: Message = busy ? "meetingPrepOpening" : loading ? "meetingPrepChecking" : !selected ? "meetingPrepChooseSource"
      : !ready ? "meetingPrepNeedModels" : mic !== "allowed" ? "meetingPrepNeedMic" : "meetingPrepEmpty";
    setText(status, t(reason));
  }

  return {
    render,
    isOpen: () => dialog.isOpen(),
    /** Record was pressed: starts at once when one call is in progress and nothing is missing, else opens the window. */
    async open(from: HTMLElement): Promise<void> {
      const open = ++generation;
      loading = true;
      didLoad = false;
      selected = "";
      sources = [];
      try {
        const [found] = await Promise.all([host.sources(), host.refresh()]);
        if (open !== generation) return;
        sources = found;
        // With no call in sight the microphone alone is chosen (all audio stays one press away); several calls need a choice.
        selected = found.length === 1 ? found[0].key : found.length === 0 ? "microphone" : "";
        didLoad = true;
      } catch (error) {
        if (open === generation) host.fail(error);
      } finally {
        if (open === generation) loading = false;
      }
      if (open !== generation) return;
      const state = host.state();
      if (didLoad && sources.length === 1 && canRecord(host.needs()) && state?.microphone === "allowed" && state.supported && !dialog.isOpen()) {
        await host.start(selected, watched(selected), from);
        return;
      }
      drawSources();
      render();
      if (!dialog.isOpen()) dialog.open(from);
    },
    close: () => dialog.close(),
    retranslate(): void { retranslate(); drawSources(); render(); },
  };
}
