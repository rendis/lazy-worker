import { desktop, type MeetingModelKind, type MeetingsModelState, type MeetingsSettings } from "../bridge/desktop";
import { collapse, fill, h, note, setText } from "../ui/dom";
import { actionButton, confirmInline, iconButton, infoTip, progressBar, settingRow } from "../ui/ui";
import { formatBytes } from "../bridge/files";
import type { Language, Message } from "../i18n/messages";
import { setHidden } from "../ui/motion";
import { speechModels } from "../bridge/meeting-asr";

/**
 * The models that Meetings downloads, each a row with what it is for and its size, and at the end its state and actions
 * (download, pause, resume, cancel, delete). `root` is the line with the total and the actions for all of them; the speech
 * models join `transcription`, and `item` gives every other row to the section where its job is set. A model on this list is
 * a public file, and its name comes from the catalog of the app, so every text here is set as text.
 *
 * It sends only `downloadMeetingModel`, `pauseMeetingModel`, `cancelMeetingModel` and `deleteMeetingModel`, which only
 * the person at the device may send. Cancel and Delete ask in place: the first press arms a bin, the second deletes.
 */
export type ModelsHost = {
  chooseEngine(engine: MeetingsSettings["transcriptionEngine"]): void;
  canChooseEngine(): boolean;
  transcription: HTMLElement;
  translate(key: Message): string;
  language(): Language;
  refreshIcons(): void;
  fail(error: unknown): void;
  /** The saved settings, which say what uses a model. */
  settings(): MeetingsSettings;
  /** The state of each model, as of the last read; `undefined` before the first. */
  models(): Record<MeetingModelKind, MeetingsModelState> | undefined;
  /** Whether the controls take input. */
  enabled(): boolean;
  /** Reads the state of the device again. */
  refresh(): Promise<void>;
  /** Only these models, all of them needed, and none deleted here (the first use). By default every model. */
  only?: () => MeetingModelKind[];
};

/**
 * The models in the order of the section: each with its icon, its job as its name, and what it does behind the info icon
 * beside the name. The line under the name says whether the model is needed or in use, and which model it is.
 */
const kinds: readonly { kind: MeetingModelKind; engine?: MeetingsSettings["transcriptionEngine"]; glyph?: string; job?: Message; detail: Message }[] = [
  { kind: "transcription", engine: "whisper", detail: "meetingsDetailTranscription" },
  { kind: "cohereNano", engine: "cohereNano", detail: "meetingsDetailTranscription" },
  { kind: "voices", glyph: "audio-lines", job: "meetingsJobVoices", detail: "meetingsDetailVoices" },
  { kind: "screens", glyph: "monitor", job: "meetingsJobScreens", detail: "meetingsDetailScreens" },
  { kind: "embedding", glyph: "search", job: "meetingsJobSearch", detail: "meetingsDetailSearch" },
  { kind: "local", glyph: "cpu", job: "meetingsJobLocal", detail: "meetingsDetailLocal" },
];

/**
 * Whether Meetings cannot work without a model now: the transcription and the voices always, and the model of this device
 * while Formatting or Summary uses it. Its use as the fallback alone leaves it optional.
 */
export function neededNow(kind: MeetingModelKind, settings: MeetingsSettings): boolean {
  if (kind === "voices" || speechModels(settings).includes(kind)) return true;
  return kind === "local" && (settings.format.engine.kind === "local" || settings.summary.engine.kind === "local");
}

/** Shows or hides a control that shares a line with others, over a short time and without moving what stays. */
export function setSlot(node: HTMLElement, on: boolean): void {
  node.toggleAttribute("data-hidden", !on);
  node.inert = !on;
}

/** What a percent of a download is, from 0 to 100. */
export const percent = (model: MeetingsModelState) => Math.floor(100 * model.done / Math.max(1, model.bytes));

/** The jobs that use a model now, as message keys. */
export function usedBy(kind: MeetingModelKind, settings: MeetingsSettings): Message[] {
  switch (kind) {
    case "transcription":
    case "cohereNano":
      if (!speechModels(settings).includes(kind)) return [];
      return [kind === "transcription" && settings.transcriptionEngine === "cohereNano" ? "asrLanguageGuard" : "asrPrimary"];
    case "voices": return ["meetingsUseTranscription"];
    case "local": return [
      ...(settings.format.engine.kind === "local" ? ["meetingsUseFormat" as const] : []),
      ...(settings.summary.engine.kind === "local" ? ["meetingsUseSummary" as const] : []),
      ...(settings.fallbackLocal ? ["meetingsUseFallback" as const] : []),
    ];
    case "embedding": return ["meetingsUseSearch"];
    case "screens": return settings.sharedScreens ? ["meetingsUseScreens"] : [];
  }
}

export function mountModels(host: ModelsHost) {
  const t = host.translate;
  const size = (bytes: number) => formatBytes(bytes, host.language());
  const list = (uses: Message[]) => uses.map(key => t(key)).join(", ");
  const panel = h("div", { class: "meetings-models" });
  const shown = (kind: MeetingModelKind) => !host.only || host.only().includes(kind);
  const isNeeded = (kind: MeetingModelKind) => host.only ? shown(kind) : neededNow(kind, host.settings());

  /**
   * What the line under a model's name starts with: in use (and by what) or not once it is here, else needed or optional.
   * The person sees which downloads they can delete, and that keeping one costs nothing but space.
   */
  const standing = (kind: MeetingModelKind, model: MeetingsModelState): string => {
    if (host.only) return t("meetingsModelNeeded");
    const uses = usedBy(kind, host.settings());
    if (uses[0] === "asrPrimary" || uses[0] === "asrLanguageGuard") {
      return model.status === "ready" ? t(uses[0]) : fill(t("meetingsModelNeededFor"), { uses: list(uses) });
    }
    if (model.status === "ready") return uses.length ? fill(t("meetingsModelInUse"), { uses: list(uses) }) : t("meetingsModelUnused");
    if (!isNeeded(kind)) return t("meetingsModelOptional");
    return kind === "local" ? fill(t("meetingsModelNeededFor"), { uses: list(uses.filter(use => use !== "meetingsUseFallback")) }) : t("meetingsModelNeeded");
  };

  /** A request of a row that the person sent; the row waits for the state to change before it takes input again. */
  const waiting = new Map<MeetingModelKind, MeetingsModelState["status"]>();
  const send = (kind: MeetingModelKind, run: () => Promise<void>) => {
    waiting.set(kind, host.models()?.[kind].status ?? "missing");
    render();
    run().then(() => host.refresh()).catch((error: unknown) => {
      waiting.delete(kind);
      host.fail(error);
    });
  };

  // The total size, and one button for what Meetings needs to start: the transcription and the voices.
  const totalText = h("span", { class: "setting-note meetings-models-total" });
  const downloadNeeded = actionButton({ tone: "primary", class: "meetings-slot", icon: "download", label: t("meetingsDownloadNeeded") });
  downloadNeeded.addEventListener("click", () => {
    for (const { kind } of kinds) {
      if (isNeeded(kind) && host.models()?.[kind].status === "missing") send(kind, () => desktop.downloadMeetingModel(kind));
    }
  });
  // While downloads run, the same place pauses them all, and resumes them once they are all paused: the button that
  // started them fades into the one that stops them for a while.
  const withStatus = (status: MeetingsModelState["status"]) => kinds.filter(({ kind }) => shown(kind) && host.models()?.[kind].status === status);
  const pauseAll = actionButton({ icon: "pause", label: t("meetingsPauseAll"), onClick: () => {
    for (const { kind } of withStatus("downloading")) send(kind, () => desktop.pauseMeetingModel(kind));
  } });
  const resumeAll = actionButton({ icon: "play", label: t("meetingsResumeAll"), onClick: () => {
    for (const { kind } of withStatus("paused")) send(kind, () => desktop.downloadMeetingModel(kind));
  } });
  for (const button of [pauseAll, resumeAll]) button.classList.add("meetings-slot");
  panel.append(settingRow({ icon: "download", label: totalText, plain: true, class: "meetings-row meetings-models-head", control: h("span", { class: "meetings-end" }, downloadNeeded, pauseAll, resumeAll) }));

  // What downloads now, each with its own progress and its pause or resume, under the total: the notice of the library
  // leads here, so every running download shows where its model sits in the other sections too.
  const nowList = h("div", { class: "meetings-models-now" });
  const nowLines = host.only ? [] : kinds.map(({ kind, engine, glyph, job }) => {
    const name = h("span", { class: "setting-label" });
    const sub = h("span", { class: "setting-note" });
    const bar = progressBar();
    const percentText = h("span", { class: "meetings-percent" });
    const pauseIcon = iconButton({ icon: "pause", label: t("meetingsModelPause"), onClick: () => send(kind, () => desktop.pauseMeetingModel(kind)) });
    const resumeIcon = iconButton({ icon: "play", label: t("meetingsModelResume"), onClick: () => send(kind, () => desktop.downloadMeetingModel(kind)) });
    // Cancel stops the download and deletes what came: it asks in the row first, in place of the controls.
    const cancelIcon = iconButton({ icon: "x", label: t("meetingsModelCancel"), onClick: () => {
      setText(askWords, fill(t("meetingsModelCancelAsk"), { size: size(host.models()?.[kind].done ?? 0) }));
      setSlot(ask.root, true);
      ask.no.focus();
    } });
    // The question fades in over the row, at its end, so the row keeps its height and its controls stay where they are.
    const askWords = h("span");
    const yesWords = h("span");
    const ask = confirmInline({
      question: askWords, yes: yesWords, yesIcon: "circle-x", class: "meetings-row-ask meetings-fade",
      onYes: () => { setSlot(ask.root, false); send(kind, () => desktop.cancelMeetingModel(kind)); },
      onNo: () => setSlot(ask.root, false),
    });
    setSlot(ask.root, false);
    const controls = h("span", { class: "meetings-end" }, h("span", { class: "meetings-progress" }, bar.root, percentText), pauseIcon.root, resumeIcon.root, cancelIcon.root);
    const line = settingRow({
      icon: glyph ?? "audio-lines", label: name, note: sub, class: "meetings-row meetings-models-now-line",
      control: h("span", { class: "meetings-end" }, controls, ask.root),
    });
    const box = collapse(line);
    nowList.append(box.root);
    return {
      render(): void {
        const model = host.models()?.[kind];
        const moving = model?.status === "downloading" || model?.status === "paused";
        box.set(Boolean(moving));
        if (!moving) setSlot(ask.root, false);
        if (!model || !moving) return;
        setText(name, t(job ?? (engine === "cohereNano" ? "asrNano" : "asrWhisper")));
        setText(sub, fill(t(model.status === "paused" ? "meetingsModelNowPaused" : "meetingsModelNowRunning"), { model: model.name, size: size(model.bytes) }));
        const share = model.done / Math.max(1, model.bytes);
        bar.set(share);
        bar.paused(model.status === "paused");
        setText(percentText, `${Math.floor(100 * share)}%`);
        pauseIcon.setLabel(t("meetingsModelPause"));
        resumeIcon.setLabel(t("meetingsModelResume"));
        cancelIcon.setLabel(t("meetingsModelCancel"));
        setText(yesWords, t("meetingsModelCancelYes"));
        setHidden(pauseIcon.root, model.status !== "downloading");
        setHidden(resumeIcon.root, model.status !== "paused");
        for (const control of [pauseIcon.button, resumeIcon.button, cancelIcon.button]) control.disabled = !host.enabled() || waiting.has(kind);
      },
    };
  });
  panel.append(nowList);
  // The primary action of the section: teal, and only while something that Meetings needs is missing.

  const items = new Map<MeetingModelKind, HTMLElement>();
  const rows = kinds.map(({ kind, engine, glyph, job, detail }) => {
    const speech = engine !== undefined;
    const group = host.transcription.id;
    const radio = engine && h("input", { type: "radio", name: group, id: group + "-" + engine, value: engine, class: "meetings-engine-radio" });
    if (radio && engine) radio.addEventListener("change", () => { if (radio.checked) host.chooseEngine(engine); });
    // A row is named for the job it does. Its size stands apart from the words, and the model's own name and what it does
    // sit behind the info icon.
    const name = radio ? h("label", { class: "meetings-job", for: radio.id }) : h("span", { class: "meetings-job" });
    const info = infoTip();
    const sizeText = h("span", { class: "meetings-model-size" });
    const label = h("span", { class: "setting-label meetings-label-line meetings-item-name" }, name, info, sizeText);
    const about = h("span", { class: "setting-note" });
    // Why a download failed, until the next one starts.
    const failure = note(true);
    // A device with little memory hears it before it downloads the model of this device, and while it has it.
    const memoryShort = note(true);
    const bar = progressBar();
    const percentText = h("span", { class: "meetings-percent" });
    const progress = h("span", { class: "meetings-progress" }, bar.root, percentText);
    const ready = h("span", { class: "meetings-model-status", "data-status": "ready" }, h("span", { class: "meetings-state-dot", "aria-hidden": "true" }), h("span", {}));

    const download = actionButton({ icon: "download", label: t("meetingsDownload") });
    download.addEventListener("click", () => send(kind, () => desktop.downloadMeetingModel(kind)));
    const pauseIcon = iconButton({ icon: "pause", label: t("meetingsModelPause"), onClick: () => send(kind, () => desktop.pauseMeetingModel(kind)) });
    const resumeIcon = iconButton({ icon: "play", label: t("meetingsModelResume"), onClick: () => {
      armed = undefined;
      send(kind, () => desktop.downloadMeetingModel(kind));
    } });
    // Cancel asks with the place it was pressed: the download pauses, the cross becomes a bin, and a note under the name
    // says what a second press deletes. Play takes it back. Delete of a model that is here asks the same way.
    const cancelIcon = iconButton({ icon: "x", label: t("meetingsModelCancel"), onClick: () => arm("cancel") });
    const discardIcon = iconButton({ icon: "trash-2", label: t("meetingsModelDiscard"), class: "danger", onClick: () => {
      armed = undefined;
      send(kind, () => desktop.cancelMeetingModel(kind));
    } });
    const removeIcon = iconButton({ icon: "trash-2", label: t("meetingsModelDelete"), onClick: () => {
      if (armed !== "delete") return arm("delete");
      armed = undefined;
      send(kind, () => desktop.deleteMeetingModel(kind));
    } });
    const [pause, resume, cancel, discard, remove] = [pauseIcon, resumeIcon, cancelIcon, discardIcon, removeIcon].map(control => control.button);
    const [pauseTip, resumeTip, cancelTip, discardTip, removeTip] = [pauseIcon, resumeIcon, cancelIcon, discardIcon, removeIcon].map(control => control.root);
    const armedNote = note(true);

    // Every state of the end of the row sits in one place and only fades, so no state moves the others: Download, Ready
    // with its bin, or the bar with its percent, pause or play, and cancel or its bin.
    const stack = (...children: HTMLElement[]) => h("span", { class: "meetings-stack" }, ...children);
    const fades = [download, ready, progress, pauseTip, resumeTip, cancelTip, discardTip, removeTip];
    for (const fade of fades) fade.classList.add("meetings-fade");
    const movingLine = h("span", { class: "meetings-end-line" }, progress, stack(pauseTip, resumeTip), stack(cancelTip, discardTip));
    const here = h("span", { class: "meetings-end-line" }, ready, removeTip);
    const end = h("span", { class: "meetings-end meetings-stack" }, download, here, movingLine);
    const row = settingRow({ icon: radio ?? glyph, label, plain: true, note: about, class: "meetings-row meetings-model-row", control: end });
    row.querySelector(".option-text")!.append(failure.root, memoryShort.root, armedNote.root);

    let armed: "cancel" | "delete" | undefined;
    function arm(what: "cancel" | "delete"): void {
      armed = what;
      if (what === "cancel" && host.models()?.[kind].status === "downloading") send(kind, () => desktop.pauseMeetingModel(kind));
      render();
      (what === "cancel" ? discard : remove).focus();
    }
    // A press anywhere else, or Escape, takes the bin back; a paused download stays paused.
    const disarm = () => {
      if (armed === undefined) return;
      armed = undefined;
      render();
    };
    document.addEventListener("pointerdown", event => {
      if (armed !== undefined && !end.contains(event.target as Node)) disarm();
    });
    end.addEventListener("keydown", event => {
      if (event.key === "Escape" && armed !== undefined) {
        event.stopPropagation();
        disarm();
      }
    });

    const item = h("div", { class: "meetings-model" }, row);
    // A speech model joins the choice of transcription; every other one goes where its job is set.
    if (speech) host.transcription.append(item);
    items.set(kind, item);

    /** The words that do not depend on the state. */
    const words = () => {
      setText(download.querySelector("span")!, t("meetingsDownload"));
      setText(ready.lastElementChild as HTMLElement, t("meetingsModelReady"));
      for (const [control, key] of [[pauseIcon, "meetingsModelPause"], [resumeIcon, "meetingsModelResume"], [cancelIcon, "meetingsModelCancel"], [discardIcon, "meetingsModelDiscard"], [removeIcon, "meetingsModelDelete"]] as const) {
        control.setLabel(t(key));
      }
    };
    const render = () => {
      const model = host.models()?.[kind];
      if (!model) return;
      if (waiting.get(kind) !== undefined && waiting.get(kind) !== model.status) waiting.delete(kind);
      const busy = waiting.has(kind) || !host.enabled();
      setText(name, job ? t(job) : model.name);
      if (radio) {
        radio.checked = (host.settings().transcriptionEngine ?? "whisper") === engine;
        radio.disabled = !host.canChooseEngine();
      }
      const said = engine === "cohereNano" ? t("asrPairHint")
        : engine === "whisper" ? t("asrWhisperHint") : fill(t(detail), { model: model.name });
      info.setAttribute("data-tip", said);
      info.setAttribute("aria-label", said);
      setText(sizeText, size(model.status === "ready" ? model.disk : model.bytes));
      setHidden(item, !shown(kind));
      setText(about, speech ? standing(kind, model) : `${standing(kind, model)} · ${model.name}${model.fit === "compact" || model.fit === "short" ? ` ${t("meetingsModelCompact")}` : ""}`);
      memoryShort.set(model.fit === "short" && !host.only ? t("meetingsModelMemoryShort") : "");
      failure.set(model.status === "missing" && model.error ? t(model.error as Message) : "");
      const moving = model.status === "downloading" || model.status === "paused";
      bar.set(model.done / Math.max(1, model.bytes));
      bar.paused(model.status === "paused");
      // In the first steps a model that waits shows its empty bar, so the row says it will download; the percent comes
      // with the download.
      setText(percentText, moving ? `${percent(model)}%` : "");
      // The bin goes back when the model it asks about has changed under it.
      if ((armed === "cancel" && !moving) || (armed === "delete" && model.status !== "ready")) armed = undefined;
      if (armed === "cancel") {
        armedNote.set(fill(t("meetingsCancelArmed"), { size: size(model.disk) }));
      } else if (armed === "delete") {
        const uses = usedBy(kind, host.settings());
        const consequence = speech && uses.length ? t("meetingsDeleteTranscription") : uses.length ? fill(t("meetingsDeleteUses"), { uses: list(uses) }) : t("meetingsDeleteNoUse");
        armedNote.set(`${fill(t("meetingsDeleteArmed"), { size: size(model.disk) })} ${consequence}`);
      } else {
        armedNote.set("");
      }
      remove.toggleAttribute("data-armed", armed === "delete");
      // In the first steps one button downloads all that is needed, at once, so a row has no Download of its own, and
      // Delete lives in the settings. Pause, resume and stop sit on the line of the bar everywhere.
      const settings = !host.only;
      setSlot(progress, moving || (host.only !== undefined && model.status === "missing"));
      setSlot(ready, model.status === "ready");
      setSlot(download, model.status === "missing" && settings);
      setSlot(pauseTip, model.status === "downloading");
      setSlot(resumeTip, model.status === "paused");
      setSlot(cancelTip, moving && armed !== "cancel");
      setSlot(discardTip, moving && armed === "cancel");
      setSlot(removeTip, model.status === "ready" && settings);
      for (const button of [download, pause, resume, cancel, discard, remove]) button.disabled = busy;
    };
    return { render, words };
  });

  for (const row of rows) row.words();
  function render(): void {
    const models = host.models();
    if (models) {
      const sum = (only: boolean) => kinds.filter(({ kind }) => shown(kind) && (!only || (isNeeded(kind) && models[kind].status === "missing"))).reduce((total, { kind }) => total + models[kind].bytes, 0);
      // What is still to download of what Meetings needs: a model that is ready or on its way no longer counts.
      const need = sum(true);
      // The first steps tell the whole download as one: what it weighs, then how far it is, then that it is done.
      const mine = kinds.filter(({ kind }) => shown(kind)).map(({ kind }) => models[kind]);
      const allReady = mine.every(model => model.status === "ready");
      const moving = mine.some(model => model.status === "downloading" || model.status === "paused");
      const moved = mine.reduce((total, model) => total + (model.status === "ready" ? model.bytes : model.done), 0);
      const share = `${Math.floor(100 * moved / Math.max(1, sum(false)))}%`;
      setText(totalText, host.only
        ? fill(t(allReady ? "primerDownloadsReady" : !moving ? "primerDownloadsTotal"
          : mine.some(model => model.status === "downloading") ? "primerDownloadsRunning" : "primerDownloadsPaused"), { total: size(sum(false)), percent: share })
        : need > 0 ? fill(t("meetingsModelsTotal"), { total: size(sum(false)), need: size(need) }) : fill(t("meetingsModelsTotalReady"), { total: size(sum(false)) }));
      setText(downloadNeeded.querySelector("span")!, fill(t("meetingsDownloadNeededSize"), { size: size(need) }));
      const missing = kinds.some(({ kind }) => isNeeded(kind) && models[kind].status === "missing");
      // While something downloads, its place pauses everything; once all is paused it resumes; else it downloads what is missing.
      const downloading = withStatus("downloading").length > 0;
      const paused = !downloading && withStatus("paused").length > 0;
      setSlot(downloadNeeded, missing && !downloading && !paused);
      setSlot(pauseAll, downloading);
      setSlot(resumeAll, paused);
      setText(pauseAll.querySelector("span")!, t("meetingsPauseAll"));
      setText(resumeAll.querySelector("span")!, t("meetingsResumeAll"));
      for (const button of [downloadNeeded, pauseAll, resumeAll]) button.disabled = !host.enabled();
    }
    for (const row of rows) row.render();
    for (const line of nowLines) line.render();
    host.refreshIcons();
  }

  return {
    root: panel,
    /** The row of each model, for the place that sets its job. */
    item: (kind: MeetingModelKind) => items.get(kind)!,
    /** The lines of what downloads now, for a link that leads to them. */
    downloads: (): HTMLElement[] => [...nowList.querySelectorAll<HTMLElement>(".meetings-models-now-line")].filter(line => !line.closest("[inert]")),
    render,
    retranslate(): void {
      for (const row of rows) row.words();
      render();
    },
  };
}
