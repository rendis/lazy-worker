import { desktop, type MeetingModelKind, type MeetingsModelState, type MeetingsSettings } from "../bridge/desktop";
import { collapse, fill, h, note, setText } from "../ui/dom";
import { actionButton, confirmInline, iconButton, settingRow, tip } from "../ui/ui";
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

/** The models in the order of the section, each with its icon and the one line that says what it is for. */
const kinds: readonly { kind: MeetingModelKind; glyph: string; job: Message; purpose: Message; needed: boolean }[] = [
  { kind: "transcription", glyph: "mic", job: "meetingsJobTranscription", purpose: "meetingsPurposeTranscription", needed: true },
  { kind: "voices", glyph: "audio-lines", job: "meetingsJobVoices", purpose: "meetingsPurposeVoices", needed: true },
  { kind: "screens", glyph: "monitor", job: "meetingsJobScreens", purpose: "meetingsPurposeScreens", needed: false },
  { kind: "embedding", glyph: "search", job: "meetingsJobSearch", purpose: "meetingsPurposeSearch", needed: false },
  { kind: "local", glyph: "cpu", job: "meetingsJobLocal", purpose: "meetingsPurposeLocal", needed: false },
];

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
  const isNeeded = (kind: MeetingModelKind, needed: boolean) => host.only ? shown(kind) : needed;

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
    for (const { kind, needed } of kinds) {
      if (isNeeded(kind, needed) && host.models()?.[kind].status === "missing") send(kind, () => desktop.downloadMeetingModel(kind));
    }
  });
  panel.append(settingRow({ icon: "download", label: totalText, plain: true, class: "meetings-row meetings-models-head", control: downloadNeeded }));
  // The primary action of the section: teal, and only while something that Meetings needs is missing.

  const rows = kinds.map(({ kind, glyph, job, purpose, needed }) => {
    // A row is named for the job it does; the model's own name is small and grey after it, and the tip of the row.
    const name = h("span", { class: "meetings-job" });
    const tech = h("span", { class: "meetings-model-tech" });
    const nameTip = tip({ class: "meetings-name-tip" }, h("span", { class: "setting-label meetings-item-name" }, name, tech));
    const about = h("span", { class: "setting-note" });
    // Why a download failed, until the next one starts.
    const failure = note(true);
    const bar = h("span", { class: "meetings-bar", role: "progressbar", "aria-valuemin": "0", "aria-valuemax": "100" }, h("span", {}));
    const percentText = h("span", { class: "meetings-percent" });
    const progress = h("span", { class: "meetings-slot meetings-progress" }, bar, percentText);
    const ready = h("span", { class: "meetings-slot meetings-model-status", "data-status": "ready" }, h("span", { class: "meetings-state-dot", "aria-hidden": "true" }), h("span", {}));

    const download = actionButton({ icon: "download", label: t("meetingsDownload") });
    download.addEventListener("click", () => send(kind, () => desktop.downloadMeetingModel(kind)));
    const pauseIcon = iconButton({ icon: "pause", label: t("meetingsModelPause"), onClick: () => send(kind, () => desktop.pauseMeetingModel(kind)) });
    const resumeIcon = iconButton({ icon: "play", label: t("meetingsModelResume"), onClick: () => send(kind, () => desktop.downloadMeetingModel(kind)) });
    const cancelIcon = iconButton({ icon: "x", label: t("meetingsModelCancel"), onClick: () => ask("cancel") });
    const removeIcon = iconButton({ icon: "trash-2", label: t("meetingsModelDelete"), onClick: () => ask("delete") });
    const [pause, resume, cancel, remove] = [pauseIcon, resumeIcon, cancelIcon, removeIcon].map(control => control.button);
    const [pauseTip, resumeTip, cancelTip, removeTip] = [pauseIcon, resumeIcon, cancelIcon, removeIcon].map(control => control.root);

    const slots = [progress, ready, download, pauseTip, resumeTip, cancelTip, removeTip];
    for (const slot of slots) slot.classList.add("meetings-slot");
    const end = h("span", { class: "meetings-end" }, ...slots);
    const row = settingRow({ icon: glyph, label: nameTip, plain: true, note: about, class: "meetings-row meetings-model-row", control: end });
    row.querySelector(".option-text")!.append(failure.root);

    // The question of Cancel and Delete sits under the row, so the row keeps its place and its words.
    const question = h("span");
    const yesWord = h("span");
    const noWord = h("span");
    const ask_ = confirmInline({
      question, yes: yesWord, no: noWord, class: "meetings-confirm",
      onYes: () => {
        const what = asking;
        asking = undefined;
        confirm.set(false);
        if (what === "delete") send(kind, () => desktop.deleteMeetingModel(kind));
        if (what === "cancel") send(kind, () => desktop.cancelMeetingModel(kind));
      },
      onNo: () => {
        asking = undefined;
        confirm.set(false);
      },
    });
    const { no } = ask_;
    const confirm = collapse(ask_.root);
    let asking: "cancel" | "delete" | undefined;
    function ask(what: "cancel" | "delete"): void {
      asking = what;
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
      confirm.set(true);
      no.focus();
    }

    const item = h("div", { class: "meetings-model" }, row, confirm.root);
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
      setText(tech, model.name);
      nameTip.setAttribute("data-tip", model.name);
      setHidden(item, !shown(kind));
      setText(about, `${t(isNeeded(kind, needed) ? "meetingsModelNeeded" : "meetingsModelOptional")} · ${t(purpose)} · ${size(model.status === "ready" ? model.disk : model.bytes)}`);
      failure.set(model.status === "missing" && model.error ? t(model.error as Message) : "");
      const moving = model.status === "downloading" || model.status === "paused";
      bar.setAttribute("aria-valuenow", String(percent(model)));
      bar.dataset.paused = String(model.status === "paused");
      bar.style.setProperty("--progress", String(model.done / Math.max(1, model.bytes)));
      setText(percentText, `${percent(model)}%`);
      setSlot(progress, moving);
      setSlot(ready, model.status === "ready");
      setSlot(download, model.status === "missing");
      setSlot(pauseTip, model.status === "downloading");
      setSlot(resumeTip, model.status === "paused");
      setSlot(cancelTip, moving);
      setSlot(removeTip, model.status === "ready" && !host.only);
      for (const button of [download, pause, resume, cancel, remove]) button.disabled = busy;
      // The question goes when the model it asks about has changed under it.
      if (asking && ((asking === "cancel" && !moving) || (asking === "delete" && model.status !== "ready"))) {
        asking = undefined;
        confirm.set(false);
      }
    };
    return { render, words };
  });

  for (const row of rows) row.words();
  function render(): void {
    const models = host.models();
    if (models) {
      const sum = (only: boolean) => kinds.filter(({ kind, needed }) => shown(kind) && (!only || (isNeeded(kind, needed) && models[kind].status === "missing"))).reduce((total, { kind }) => total + models[kind].bytes, 0);
      // What is still to download of what Meetings needs: a model that is ready or on its way no longer counts.
      const need = sum(true);
      setText(totalText, host.only ? fill(t("primerDownloadsTotal"), { total: size(sum(false)) })
        : need > 0 ? fill(t("meetingsModelsTotal"), { total: size(sum(false)), need: size(need) }) : fill(t("meetingsModelsTotalReady"), { total: size(sum(false)) }));
      setText(downloadNeeded.querySelector("span")!, fill(t("meetingsDownloadNeededSize"), { size: size(need) }));
      const missing = kinds.some(({ kind, needed }) => isNeeded(kind, needed) && models[kind].status === "missing");
      setSlot(downloadNeeded, missing);
      downloadNeeded.disabled = !host.enabled();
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
