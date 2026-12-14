import { desktop, type MeetingsState } from "../bridge/desktop";
import { formatBytes } from "../bridge/files";
import type { MeetingSource } from "../bridge/meeting-types";
import type { Message } from "../i18n/messages";
import { disclosure, fill, h, labels, setText } from "../ui/dom";
import { setHidden } from "../ui/motion";
import { actionButton, iconButton, notice, progressBar, setTone, settingRow, switchControl, textLink } from "../ui/ui";
import { canRecord, progressOf, type Need } from "./meeting-readiness";
import { setSlot } from "./meetings-models";

type Host = {
  translate(key: Message): string;
  state(): MeetingsState | undefined;
  /** What is chosen needs on this device, from `meeting-readiness.ts`. */
  needs(): Need[];
  refresh(): Promise<void>;
  sources(): Promise<MeetingSource[]>;
  start(source: string, capture: { screens: boolean; names: boolean } | null, from: HTMLElement): Promise<void>;
  notes(from: HTMLElement): Promise<void>;
  initialCapture(): { screens: boolean; names: boolean };
  test(from: HTMLElement): Promise<void>;
  language(): string;
  fail(error: unknown): void;
};

/**
 * The page before a recording: which call to record, as a list where a single call in progress is already chosen, the
 * options of this meeting folded under it, and Grabar. It asks nothing about models: while the speech and voice models
 * are not here it says what is missing in one place, how far it is, and Grabar turns on by itself once they are. What is
 * not essential never holds a recording back.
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
  const windowAvailable = () => sources.some(item => item.key === selected && item.shares);
  const size = (bytes: number) => formatBytes(bytes, host.language());

  const title = bind(h("h2", { class: "meeting-page-title", tabindex: "-1", id: "meeting-prep-title" }), "meetingPrepWhich");
  const list = h("div", { class: "meeting-prep-sources", role: "radiogroup", "aria-labelledby": title.id });
  const searching = bind(h("p", { class: "setting-note meeting-prep-searching" }), "meetingPrepChecking");

  // The options of this meeting only: shared slides and the names of the voices, while the call has a window to read.
  const screenLabel = bind(h("span", { id: "meeting-prep-screen" }), "setupSlides");
  const screens = switchControl({ attributes: { "aria-labelledby": screenLabel.id } });
  const screensRow = settingRow({ icon: "monitor", label: screenLabel, class: "meetings-row", note: bind(h("span", { class: "setting-note" }), "meetingPrepScreensNote"), control: screens.root });
  const namesLabel = bind(h("span", { id: "meeting-prep-names" }), "meetingsVoiceNames");
  const names = switchControl({ attributes: { "aria-labelledby": namesLabel.id } });
  const namesRow = settingRow({ icon: "users", label: namesLabel, class: "meetings-row", note: bind(h("span", { class: "setting-note" }), "meetingsVoiceNamesNote"), control: names.root });
  const optionsWords = h("span", { class: "setting-note" });
  const options = disclosure({ label: [bind(h("span"), "meetingPrepThisMeeting"), optionsWords], chevron: "start" },
    h("div", { class: "meetings-rows" }, screensRow, namesRow));
  const optionsBox = h("div", { class: "meeting-prep-options" }, options.trigger, options.root);
  screens.input.addEventListener("change", render);
  names.input.addEventListener("change", render);

  // The microphone, only while macOS has not allowed it.
  const allow = actionButton({ icon: "mic", label: bind(h("span"), "primerAllow") });
  const microphoneSettings = actionButton({ icon: "settings", label: bind(h("span"), "primerOpenSettings") });
  const microphone = notice({ icon: "mic", text: bind(h("span"), "meetingPrepMicPermission"), action: h("span", {}, allow, microphoneSettings), class: "meeting-prep-notice" });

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
  const withoutScreens = bind(h("p", { class: "setting-note meeting-prep-status" }), "meetingPrepWithoutScreens");

  const notes = textLink({ label: bind(h("span"), "meetingPrepNotesOnly") });
  const test = textLink({ label: bind(h("span"), "meetingPrepTest") });
  const start = actionButton({ label: bind(h("span"), "meetingsRecord"), icon: "circle-dot", tone: "primary" });
  const status = h("p", { class: "setting-note meeting-prep-status", role: "status" });
  const panel = h("div", { class: "meeting-paper meeting-prep" }, title, list, searching, optionsBox, microphone, waiting, withoutScreens, status,
    h("div", { class: "meeting-paper-actions" }, notes, test, h("span", { class: "meeting-paper-spacer" }), start));
  const root = h("div", { class: "meeting-paper-scroll" }, panel);
  bind(root, "meetingPrepWhich", "aria-label");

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
    await desktop.askMeetingMicrophone();
    await host.refresh();
  }));
  microphoneSettings.addEventListener("click", () => run(() => desktop.openMeetingPrivacySettings("microphone")));
  test.addEventListener("click", () => run(() => host.test(test)));
  notes.addEventListener("click", () => run(() => host.notes(notes)));
  start.addEventListener("click", () => run(async () => {
    const screensReady = host.state()?.models.screens.status === "ready";
    await host.start(selected, windowAvailable() ? { screens: screens.input.checked && screensReady, names: names.input.checked } : null, start);
  }));

  /** The calls found, then this microphone alone and all the audio of the device. A press chooses one. */
  function drawSources(): void {
    const entries: [string, string, Message, boolean][] = [
      ...sources.map(item => [item.key, item.name, item.browser ? "meetingPrepBrowserNote" : "meetingPrepAppNote", true] as [string, string, Message, boolean]),
      ["microphone", t("meetingPrepMicOnly"), "meetingPrepMicNote", false],
      ["everything", t("meetingPrepAllAudio"), "meetingPrepAllNote", false],
    ];
    list.replaceChildren(...entries.map(([key, name, note, call]) => {
      const button = h("button", { type: "button", class: "meeting-prep-source", role: "radio", "aria-checked": String(key === selected), "data-call": call ? "" : undefined },
        h("span", { class: "meeting-prep-source-dot", "aria-hidden": "true" }),
        h("span", { class: "meeting-prep-source-words" }, h("span", { class: "meeting-prep-source-name" }, name), h("span", { class: "setting-note" }, t(note))));
      button.addEventListener("click", () => {
        selected = key;
        if (!windowAvailable()) {
          screens.input.checked = false;
          names.input.checked = false;
        }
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

    const canWatch = windowAvailable();
    setHidden(optionsBox, !canWatch);
    setText(optionsWords, [screens.input.checked ? t("setupSlides") : "", names.input.checked ? t("meetingsVoiceNames") : ""].filter(Boolean).join(" · ") || t("meetingPrepNothingMore"));
    screens.input.disabled = busy || !canWatch;
    names.input.disabled = busy || !canWatch;

    setHidden(microphone, mic !== "notAsked" && mic !== "denied");
    setHidden(allow, mic !== "notAsked");
    setHidden(microphoneSettings, mic !== "denied");
    allow.disabled = microphoneSettings.disabled = busy;

    setHidden(waiting, ready || !state);
    if (!ready) {
      const missing = open.open;
      setText(waitTitle, fill(t("meetingPrepWaitsFor"), { jobs: [...new Set(missing.map(need => t(need.job)))].join(t("meetingPrepAnd")) }));
      setText(waitFigure, open.started ? `${Math.floor(100 * open.share)}%` : "");
      setText(waitNote, `${missing.map(need => need.model.name).join(" · ")} · ${size(open.left)} · ${t("meetingPrepTurnsOn")}`);
      waitBar.set(open.share);
      waitBar.paused(open.paused);
      setSlot(prepare, !open.started);
      setSlot(pause.root, open.moving);
      setSlot(resume.root, open.paused);
      pause.setLabel(t("setupPauseAll"));
      resume.setLabel(t("setupResumeAll"));
      prepare.disabled = pause.button.disabled = resume.button.disabled = busy;
    }
    setHidden(withoutScreens, !(screens.input.checked && canWatch && state?.models.screens.status !== "ready"));

    test.disabled = busy || !ready || mic !== "allowed";
    notes.disabled = busy || !state?.supported;
    start.disabled = busy || !didLoad || !selected || !ready || mic !== "allowed" || !state?.supported;
    setTone(start, "primary");
    setText(status, t(busy ? "meetingPrepOpening" : loading ? "meetingPrepChecking" : !selected ? "meetingPrepChooseSource" : "meetingPrepEmpty"));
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
      options.set(false);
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
          drawSources();
          render();
        }
      }
    },
    retranslate(): void { retranslate(); drawSources(); render(); },
  };
}
