import { desktop, type MeetingModelKind, type MeetingsModelState, type MeetingsSettings } from "../bridge/desktop";
import { fill, h, note, setText } from "../ui/dom";
import { actionButton, confirmInline, iconButton, infoTip, progressBar, settingRow } from "../ui/ui";
import { formatBytes } from "../bridge/files";
import type { Language, Message } from "../i18n/messages";
import { setHidden } from "../ui/motion";

/**
 * The "Modelos en este dispositivo" section of the Meetings settings: every model that Meetings downloads, with what it is
 * for and its size, and at the end its state and actions (download, pause, resume, cancel, delete). A model on this list is
 * a public file, and its name comes from the catalog of the app, so every text here is set as text.
 *
 * It sends only `downloadMeetingModel`, `pauseMeetingModel`, `cancelMeetingModel` and `deleteMeetingModel`, which only
 * the person at the device may send. Cancel and Delete ask in the row before they act.
 */
export type ModelsHost = {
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
const kinds: readonly { kind: MeetingModelKind; glyph: string; job: Message; detail: Message }[] = [
  { kind: "transcription", glyph: "mic", job: "meetingsJobTranscription", detail: "meetingsDetailTranscription" },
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
  if (kind === "transcription" || kind === "voices") return true;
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
  // The primary action of the section: teal, and only while something that Meetings needs is missing.

  const rows = kinds.map(({ kind, glyph, job, detail }) => {
    // A row is named for the job it does. Its size stands apart from the words, and the model's own name and what it does
    // sit behind the info icon.
    const name = h("span", { class: "meetings-job" });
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
    const progress = h("span", { class: "meetings-slot meetings-progress" }, bar.root, percentText);
    const ready = h("span", { class: "meetings-slot meetings-model-status", "data-status": "ready" }, h("span", { class: "meetings-state-dot", "aria-hidden": "true" }), h("span", {}));

    const download = actionButton({ icon: "download", label: t("meetingsDownload") });
    download.addEventListener("click", () => send(kind, () => desktop.downloadMeetingModel(kind)));
    const pauseIcon = iconButton({ icon: "pause", label: t("meetingsModelPause"), onClick: () => send(kind, () => desktop.pauseMeetingModel(kind)) });
    const resumeIcon = iconButton({ icon: "play", label: t("meetingsModelResume"), onClick: () => send(kind, () => desktop.downloadMeetingModel(kind)) });
    const cancelIcon = iconButton({ icon: "x", label: t("meetingsModelCancel"), onClick: () => ask("cancel") });
    const removeIcon = iconButton({ icon: "trash-2", label: t("meetingsModelDelete"), onClick: () => ask("delete") });
    const [pause, resume, cancel, remove] = [pauseIcon, resumeIcon, cancelIcon, removeIcon].map(control => control.button);
    const [pauseTip, resumeTip, cancelTip, removeTip] = [pauseIcon, resumeIcon, cancelIcon, removeIcon].map(control => control.root);

    // The question of Cancel and Delete takes the place of the controls at the end of the row, so nothing opens under it.
    const question = h("span");
    const yesWord = h("span");
    const noWord = h("span");
    const ask_ = confirmInline({
      question, yes: yesWord, no: noWord, class: "meetings-confirm",
      onYes: () => {
        const what = asking;
        stopAsking();
        if (what === "delete") send(kind, () => desktop.deleteMeetingModel(kind));
        if (what === "cancel") send(kind, () => desktop.cancelMeetingModel(kind));
      },
      onNo: () => {
        stopAsking();
        (asked ?? download).focus();
      },
    });
    const askSlot = h("span", { class: "meetings-ask" }, ask_.root);
    const slots = [progress, ready, download, pauseTip, resumeTip, cancelTip, removeTip, askSlot];
    for (const slot of slots) slot.classList.add("meetings-slot");
    const end = h("span", { class: "meetings-end" }, ...slots);
    const row = settingRow({ icon: glyph, label, plain: true, note: about, class: "meetings-row meetings-model-row", control: end });
    row.querySelector(".option-text")!.append(failure.root, memoryShort.root);

    const { no } = ask_;
    let asking: "cancel" | "delete" | undefined;
    /** The button that asked, which takes the focus back on No. */
    let asked: HTMLButtonElement | undefined;
    function stopAsking(): void {
      asking = undefined;
      render();
    }
    function ask(what: "cancel" | "delete"): void {
      asking = what;
      asked = what === "cancel" ? cancel : remove;
      const model = host.models()?.[kind];
      if (!model) return;
      const uses = usedBy(kind, host.settings());
      if (what === "delete") {
        const consequence = kind === "transcription" ? t("meetingsDeleteTranscription") : uses.length ? fill(t("meetingsDeleteUses"), { uses: list(uses) }) : t("meetingsDeleteNoUse");
        setText(question, `${fill(t("meetingsDeleteConfirm"), { size: size(model.disk) })} ${consequence}`);
      } else {
        setText(question, fill(t("meetingsCancelConfirm"), { size: size(model.disk) }));
      }
      setText(noWord, t(what === "delete" ? "meetingsDeleteNo" : "meetingsCancelNo"));
      setText(yesWord, t(what === "delete" ? "meetingsDeleteYes" : "meetingsCancelYes"));
      render();
      no.focus();
    }

    const item = h("div", { class: "meetings-model" }, row);
    panel.append(item);

    /** The words that do not depend on the state. */
    const words = () => {
      setText(download.querySelector("span")!, t("meetingsDownload"));
      setText(ready.lastElementChild as HTMLElement, t("meetingsModelReady"));
      for (const [button, key] of [[pause, "meetingsModelPause"], [resume, "meetingsModelResume"], [cancel, "meetingsModelCancel"], [remove, "meetingsModelDelete"]] as const) {
        button.setAttribute("aria-label", t(key));
        button.closest(".tip")?.setAttribute("data-tip", t(key));
      }
    };
    const render = () => {
      const model = host.models()?.[kind];
      if (!model) return;
      if (waiting.get(kind) !== undefined && waiting.get(kind) !== model.status) waiting.delete(kind);
      const busy = waiting.has(kind) || !host.enabled();
      setText(name, t(job));
      const said = fill(t(detail), { model: model.name });
      info.setAttribute("data-tip", said);
      info.setAttribute("aria-label", said);
      setText(sizeText, size(model.status === "ready" ? model.disk : model.bytes));
      setHidden(item, !shown(kind));
      setText(about, `${standing(kind, model)} · ${model.name}${model.fit === "compact" || model.fit === "short" ? ` ${t("meetingsModelCompact")}` : ""}`);
      memoryShort.set(model.fit === "short" && !host.only ? t("meetingsModelMemoryShort") : "");
      failure.set(model.status === "missing" && model.error ? t(model.error as Message) : "");
      const moving = model.status === "downloading" || model.status === "paused";
      bar.set(model.done / Math.max(1, model.bytes));
      bar.paused(model.status === "paused");
      // In the first steps a model that waits shows its empty bar, so the row says it will download; the percent comes
      // with the download.
      setText(percentText, moving ? `${percent(model)}%` : "");
      // The question goes when the model it asks about has changed under it.
      if (asking && ((asking === "cancel" && !moving) || (asking === "delete" && model.status !== "ready"))) asking = undefined;
      // In the first steps one button downloads all that is needed, at once, so a row has no Download of its own, and
      // Delete lives in the settings. Pause, resume and stop sit on the line of the bar everywhere.
      const controls = asking === undefined;
      const settingsOnly = controls && !host.only;
      setSlot(askSlot, asking !== undefined);
      setSlot(progress, (moving || (host.only !== undefined && model.status === "missing")) && asking === undefined);
      setSlot(ready, model.status === "ready" && asking === undefined);
      setSlot(download, model.status === "missing" && settingsOnly);
      setSlot(pauseTip, model.status === "downloading" && controls);
      setSlot(resumeTip, model.status === "paused" && controls);
      setSlot(cancelTip, moving && controls);
      setSlot(removeTip, model.status === "ready" && settingsOnly);
      for (const button of [download, pause, resume, cancel, remove]) button.disabled = busy;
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
      setSlot(downloadNeeded, missing);
      const downloading = withStatus("downloading").length > 0;
      setSlot(pauseAll, !missing && downloading);
      setSlot(resumeAll, !missing && !downloading && withStatus("paused").length > 0);
      setText(pauseAll.querySelector("span")!, t("meetingsPauseAll"));
      setText(resumeAll.querySelector("span")!, t("meetingsResumeAll"));
      for (const button of [downloadNeeded, pauseAll, resumeAll]) button.disabled = !host.enabled();
    }
    for (const row of rows) row.render();
    host.refreshIcons();
  }

  return {
    root: panel,
    render,
    retranslate(): void {
      for (const row of rows) row.words();
      render();
    },
  };
}
