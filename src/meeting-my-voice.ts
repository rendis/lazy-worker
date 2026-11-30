import { desktop, type VoiceReading } from "./desktop";
import { collapse, fill, h, icon, labels, setText, tipped } from "./dom";
import { messages, type Message } from "./messages";
import { mountWindow } from "./windows";

/**
 * "Tu voz" (Ajustes > General): the row that records the person's own voice, and the window where they read a short text
 * to the microphone. Once it is recorded, meetings write "Tú" for that voice on any channel, also when several people
 * share one microphone. Only whether a voice is kept reaches the page: the voiceprint stays encrypted in the vault, and
 * the audio is dropped as soon as the app has measured it. Deleting asks in place and cannot be undone.
 */
type Host = {
  translate(key: Message): string;
  refreshIcons(): void;
  fail(error: unknown): void;
  /** Whether the controls may be used (the app is loaded, and this is the device of the person). */
  enabled(): boolean;
};

/** How often the window asks the app how the reading goes. */
const WATCH_EVERY = 150;

export function mountMyVoice(host: Host) {
  const t = host.translate;
  const { bind, retranslate } = labels(t);
  let enrolled = false;
  let reading: VoiceReading | undefined;
  let timer = 0;

  // --- The row -------------------------------------------------------------------------------------------------------

  const label = bind(h("span", { class: "setting-label" }), "meetingsMyVoice");
  const noteText = h("span", { class: "setting-note" });
  const record = h("button", { type: "button", class: "access-action outline" }, icon("mic"), h("span"));
  const remove = h("button", { type: "button", class: "icon-button" }, icon("trash-2"));
  const removeTip = tipped(remove, t("meetingsMyVoiceDelete"));
  const row = h("div", { class: "setting-row meetings-row" }, icon("user-round"), h("span", { class: "option-text" }, label, noteText),
    h("span", { class: "meetings-end" }, record, removeTip));

  // The question sits under the row, so the row keeps its place and its words.
  const question = h("span", { class: "setting-note meetings-confirm-text", role: "alert" });
  const no = h("button", { type: "button", class: "access-action outline" }, h("span"));
  const yes = h("button", { type: "button", class: "access-action outline meetings-confirm-yes" }, icon("trash-2"), h("span"));
  const confirm = collapse(h("div", { class: "meetings-confirm", role: "alertdialog" }, icon("triangle-alert"), question, no, yes));
  remove.addEventListener("click", () => {
    confirm.set(true);
    no.focus({ preventScroll: true });
  });
  no.addEventListener("click", () => {
    confirm.set(false);
    remove.focus({ preventScroll: true });
  });
  confirm.root.addEventListener("keydown", event => {
    if (event.key === "Escape") {
      event.stopPropagation();
      no.click();
    }
  });
  yes.addEventListener("click", () => {
    confirm.set(false);
    desktop.deleteMyMeetingVoice().then(() => load()).catch((error: unknown) => host.fail(error));
  });
  const root = h("div", { class: "meetings-my-voice" }, row, confirm.root);

  const words = () => {
    setText(question, t("meetingsMyVoiceDeleteAsk"));
    setText(no.querySelector("span")!, t("docNo"));
    setText(yes.querySelector("span")!, t("meetingsMyVoiceDelete"));
    setText(noteText, t(enrolled ? "meetingsMyVoiceDone" : "meetingsMyVoiceNote"));
    setText(record.querySelector("span")!, t(enrolled ? "meetingsMyVoiceAgain" : "meetingsMyVoiceRecord"));
    removeTip.setAttribute("data-tip", t("meetingsMyVoiceDelete"));
    remove.setAttribute("aria-label", t("meetingsMyVoiceDelete"));
  };

  // --- The window ----------------------------------------------------------------------------------------------------

  const shell = document.getElementById("meetings-myvoice-window")!;
  const intro = document.getElementById("meetings-myvoice-intro")!;
  const text = document.getElementById("meetings-myvoice-text")!;
  const level = document.getElementById("meetings-myvoice-level")!;
  const meter = document.getElementById("meetings-myvoice-meter")!;
  const progress = document.getElementById("meetings-myvoice-progress")!;
  const status = document.getElementById("meetings-myvoice-status")!;
  const start = document.getElementById("meetings-myvoice-start") as HTMLButtonElement;
  const startText = start.querySelector<HTMLElement>("span")!;
  const dialog = mountWindow(shell, document.getElementById("meetings-myvoice-close") ?? undefined, {
    // Closing while it listens stops the reading: nothing of it is kept.
    onClose: () => {
      window.clearInterval(timer);
      if (reading && ["asking", "listening"].includes(reading.state)) void desktop.cancelMyMeetingVoice().catch(() => {});
      reading = undefined;
      void load();
    },
  });

  /** Shows how the reading goes: the text stays, the meter and the bar move, and the button follows the state. */
  function show(): void {
    const total = reading?.total ?? 30;
    setText(intro, fill(t("meetingsVoiceIntro"), { seconds: total }));
    setText(text, t("meetingsVoiceText"));
    const state = reading?.state ?? "idle";
    const busy = state === "asking" || state === "listening" || state === "working";
    level.style.setProperty("--level", String(state === "listening" ? Math.min(1, Math.max(0, reading?.level ?? 0)) : 0));
    progress.style.setProperty("--progress", String(Math.min(1, (reading?.seconds ?? 0) / total)));
    meter.setAttribute("aria-valuenow", String(Math.round((reading?.level ?? 0) * 100)));
    const line =
      state === "asking" ? t("meetingsVoiceAsking")
      : state === "listening" ? fill(t("meetingsVoiceListening"), { seconds: Math.floor(reading?.seconds ?? 0), total })
      : state === "working" ? t("meetingsVoiceWorking")
      : state === "done" ? t("meetingsVoiceSaved")
      : state === "failed" ? t(reading?.error && reading.error in messages.en ? reading.error as Message : "meetingAudioFailed")
      : "";
    setText(status, line);
    status.dataset.state = state;
    start.disabled = busy || !host.enabled();
    start.hidden = state === "done";
    setText(startText, t(state === "failed" ? "meetingsVoiceAgain" : "meetingsVoiceStart"));
  }

  async function watch(): Promise<void> {
    try {
      reading = await desktop.watchMyMeetingVoice();
    } catch (error) {
      window.clearInterval(timer);
      host.fail(error);
      return;
    }
    show();
    if (reading.state === "done" || reading.state === "failed") {
      window.clearInterval(timer);
      if (reading.state === "done") void load();
    }
  }

  start.addEventListener("click", () => {
    desktop.startMyMeetingVoice().then(() => {
      reading = { state: "asking", level: 0, seconds: 0, total: reading?.total ?? 30, error: null };
      show();
      window.clearInterval(timer);
      timer = window.setInterval(() => void watch(), WATCH_EVERY);
    }).catch((error: unknown) => {
      // A recording that runs, or a vault that is locked, tells the person in the window itself.
      reading = { state: "failed", level: 0, seconds: 0, total: reading?.total ?? 30, error: typeof error === "string" ? error : null };
      show();
    });
  });

  record.addEventListener("click", () => {
    reading = undefined;
    show();
    dialog.open(record, start);
  });

  // --- The state -----------------------------------------------------------------------------------------------------

  function render(): void {
    const on = host.enabled();
    record.disabled = !on;
    remove.disabled = !on || !enrolled;
    if (!enrolled) confirm.set(false);
    words();
    if (dialog.isOpen()) show();
  }

  /** Reads whether a voice is kept. A vault that is locked answers an error: the row then offers to record. */
  async function load(): Promise<void> {
    enrolled = await desktop.getMyMeetingVoice().catch(() => false);
    render();
    host.refreshIcons();
  }

  words();
  return {
    root,
    render,
    load,
    retranslate(): void {
      retranslate();
      words();
      if (dialog.isOpen()) show();
    },
  };
}
