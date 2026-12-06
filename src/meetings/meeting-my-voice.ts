import { desktop, type VoiceInput, type VoiceReading } from "../bridge/desktop";
import { collapse, fill, h, labels, note, setText, tipped } from "../ui/dom";
import { messages, type Message } from "../i18n/messages";
import { actionButton, confirmInline, iconButton, notice as noticeWash, settingRow } from "../ui/ui";
import { startingInput } from "./voice-input";
import { mountWindow } from "../ui/windows";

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

/** How often the window asks the app how the reading goes. It is also how the app knows the window is still there. */
const WATCH_EVERY = 150;
/** Where this viewer keeps the input it chose last (its id and its name, to say so when it is gone). */
const INPUT_STORE = "lw-my-voice-input";
const emptyReading: VoiceReading = { state: "idle", level: 0, seconds: 0, speech: 0, total: 30, enough: 10, error: null, inputs: [], device: null, gone: false };

export function mountMyVoice(host: Host) {
  const t = host.translate;
  const { bind, retranslate } = labels(t);
  let enrolled = false;
  let reading: VoiceReading | undefined;
  let timer = 0;

  // --- The row -------------------------------------------------------------------------------------------------------

  const label = bind(h("span"), "meetingsMyVoice");
  const noteText = h("span", { class: "setting-note" });
  const record = actionButton({ icon: "mic", label: h("span") });
  const removeControl = iconButton({ icon: "trash-2", label: t("meetingsMyVoiceDelete") });
  const remove = removeControl.button;
  const row = settingRow({
    icon: "user-round", class: "meetings-row", label, note: noteText,
    control: h("span", { class: "meetings-end" }, record, removeControl.root),
  });

  // The question sits under the row, so the row keeps its place and its words.
  const question = h("span");
  const yesWord = h("span");
  const noWord = h("span");
  const ask = confirmInline({
    question, yes: yesWord, no: noWord, class: "meetings-confirm",
    onYes: () => {
      confirm.set(false);
      desktop.deleteMyMeetingVoice().then(() => load()).catch((error: unknown) => host.fail(error));
    },
    onNo: () => {
      confirm.set(false);
      remove.focus({ preventScroll: true });
    },
  });
  const { no } = ask;
  const confirm = collapse(ask.root);
  remove.addEventListener("click", () => {
    confirm.set(true);
    no.focus({ preventScroll: true });
  });
  const root = h("div", { class: "meetings-my-voice" }, row, confirm.root);

  const words = () => {
    setText(question, t("meetingsMyVoiceDeleteAsk"));
    setText(noWord, t("cancel"));
    setText(yesWord, t("meetingsMyVoiceDelete"));
    setText(noteText, t(enrolled ? "meetingsMyVoiceDone" : "meetingsMyVoiceNote"));
    setText(record.querySelector("span")!, t(enrolled ? "meetingsMyVoiceAgain" : "meetingsMyVoiceRecord"));
    removeControl.setLabel(t("meetingsMyVoiceDelete"));
  };

  // --- The window ----------------------------------------------------------------------------------------------------

  const shell = document.getElementById("meetings-myvoice-window")!;
  const intro = document.getElementById("meetings-myvoice-intro")!;
  const text = document.getElementById("meetings-myvoice-text")!;
  const input = document.getElementById("meetings-myvoice-input") as HTMLSelectElement;
  const level = document.getElementById("meetings-myvoice-level")!;
  const meter = document.getElementById("meetings-myvoice-meter")!;
  const cancel = document.getElementById("meetings-myvoice-cancel") as HTMLButtonElement;
  const finish = document.getElementById("meetings-myvoice-finish") as HTMLButtonElement;
  const start = document.getElementById("meetings-myvoice-start") as HTMLButtonElement;
  const done = document.getElementById("meetings-myvoice-done") as HTMLButtonElement;
  const startText = start.querySelector<HTMLElement>("span")!;
  // The tip says why Start is off while no microphone is chosen, so the button sits in a wrapper that carries it.
  const startParent = start.parentElement!;
  const startNext = start.nextSibling;
  const startTip = tipped(start, "");
  startParent.insertBefore(startTip, startNext);

  // One place of one height for how the reading stands, so the window never changes size: an icon of the state, one line,
  // the seconds, and a bar that turns green when there is enough speech to finish (the mark is where that happens), or
  // sweeps while the voice is measured. A failure takes the same place as a notice.
  const marks = h("span", { class: "meetings-myvoice-icon", "aria-hidden": "true" },
    h("span", { "data-for": "asking connecting working" }, h("span", { class: "meetings-myvoice-spinner" })),
    h("span", { "data-for": "ready" }, h("i", { "data-lucide": "audio-lines" })),
    h("span", { "data-for": "recording", class: "meetings-myvoice-rec" }),
    h("span", { "data-for": "done" }, h("i", { "data-lucide": "circle-check" })));
  const lineText = h("span", { class: "meetings-myvoice-say" });
  const count = h("strong", { class: "meetings-myvoice-count" });
  const track = h("span", { class: "meetings-myvoice-track", "aria-hidden": "true" }, h("span", {}), h("i", {}));
  const progress = h("div", { class: "meetings-myvoice-progress", role: "status" },
    h("div", { class: "meetings-myvoice-line" }, marks, lineText, count), track);
  const failText = h("span");
  const failure = noticeWash({ icon: "triangle-alert", text: failText, class: "meetings-myvoice-failure", role: "alert" });
  const stateBox = h("div", { class: "meetings-myvoice-state" }, progress, failure);
  document.getElementById("meetings-myvoice-state")!.replaceWith(stateBox);
  const notice = note(true);
  document.getElementById("meetings-myvoice-notice")!.replaceWith(notice.root);

  /** The input the person chose last, kept on this device for the next reading. */
  const remembered = (): VoiceInput | null => {
    try {
      const value: unknown = JSON.parse(localStorage.getItem(INPUT_STORE) ?? "null");
      const entry = value as { id?: unknown; name?: unknown } | null;
      return entry && typeof entry.id === "string" && typeof entry.name === "string" ? { id: entry.id, name: entry.name } : null;
    } catch {
      return null;
    }
  };
  const remember = (choice: VoiceInput | null): void => {
    try {
      if (choice) localStorage.setItem(INPUT_STORE, JSON.stringify(choice));
      else localStorage.removeItem(INPUT_STORE);
    } catch {
      // Without storage the choice only lasts for this window.
    }
  };

  let listed = "";
  let goneName = "";
  /** The remembered input was already missing when the window opened (no microphone was open to say so). */
  let goneStated = false;
  /** The inputs the app listed when the window opened, before any microphone is open. */
  let known: VoiceInput[] = [];
  /** Shows the inputs that can record, and the one in use (none: the placeholder). The list changes only when an input comes or goes. */
  function showInputs(now: VoiceReading): void {
    const inputs = now.inputs.length > 0 ? now.inputs : known;
    const key = JSON.stringify(inputs) + t("meetingsVoiceChoose");
    if (key !== listed) {
      listed = key;
      const placeholder = h("option", { value: "", disabled: "", hidden: "" }, t("meetingsVoiceChoose"));
      input.replaceChildren(placeholder, ...inputs.map(entry => h("option", { value: entry.id }, entry.name)));
    }
    const wanted = now.device ?? "";
    if (input.value !== wanted && [...input.options].some(option => option.value === wanted)) input.value = wanted;
  }

  /** Shows how the window stands: the text stays, the level and the bar move, and the buttons follow the state. */
  function show(): void {
    const now: VoiceReading = reading ?? { state: "idle", level: 0, seconds: 0, speech: 0, total: 30, enough: 10, error: null, inputs: [], device: null, gone: false };
    const { state, total, enough } = now;
    const recording = state === "recording";
    const working = state === "working";
    const busy = recording || working;
    setText(intro, t("meetingsVoiceIntro"));
    setText(text, t("meetingsVoiceText"));
    showInputs(now);
    input.disabled = busy || state === "done" || !host.enabled();
    text.toggleAttribute("data-live", recording);
    const listening = state === "ready" || recording;
    level.style.setProperty("--level", String(listening ? Math.min(1, Math.max(0, now.level)) : 0));
    meter.setAttribute("aria-valuenow", String(Math.round((listening ? now.level : 0) * 100)));

    // The chosen input is gone: say so once, and forget the choice so nothing is preselected next time.
    if (now.gone && goneName === "") {
      const last = remembered();
      goneName = last?.name ?? "";
      // Only a choice that is not in the list is forgotten, never one the person just made.
      if (last && !now.inputs.some(entry => entry.id === last.id)) remember(null);
    }
    if (!now.gone && !goneStated) goneName = "";
    notice.set(now.gone || goneStated ? fill(t("meetingsVoiceGone"), { name: goneName || "?" }) : "");

    const chosenName = input.selectedOptions[0]?.textContent ?? "";
    const failed = state === "failed" || (state === "ready" && now.error !== null);
    const seconds = Math.min(total, Math.floor(now.seconds));
    const line =
      state === "asking" ? t("meetingsVoiceAsking")
      : state === "connecting" ? fill(t("meetingsVoiceConnecting"), { name: chosenName })
      : recording ? (now.speech >= enough ? t("meetingsVoiceEnough") : fill(t("meetingsVoiceNeedMore"), { seconds: Math.max(1, Math.ceil(enough - now.speech)) }))
      : working ? t("meetingsVoiceWorking")
      : state === "done" ? t("meetingsVoiceSaved")
      : state === "ready" ? t("meetingsVoiceReady")
      : "";
    stateBox.dataset.state = failed ? "failed" : state;
    if (line !== "") setText(lineText, line);
    if (failed) {
      const key = now.error && now.error in messages.en ? now.error as Message : "meetingAudioFailed";
      setText(failText, fill(t(key), { name: chosenName || t("meetingsVoiceInput") }));
    }
    setText(count, recording ? fill(t("meetingsVoiceCount"), { seconds, total }) : "");
    track.style.setProperty("--progress", String(recording ? Math.min(1, now.seconds / total) : 0));
    track.style.setProperty("--mark", `${(enough / total) * 100}%`);
    track.toggleAttribute("data-enough", recording && now.speech >= enough);

    const visible = { start: ["idle", "asking", "connecting", "ready", "failed"], cancel: ["recording"], finish: ["recording"], done: ["done"] };
    for (const [button, states] of [[start, visible.start], [cancel, visible.cancel], [finish, visible.finish], [done, visible.done]] as const) {
      const on = states.includes(state);
      button.toggleAttribute("data-off", !on);
      button.inert = !on;
    }
    const unchosen = input.value === "";
    start.disabled = state === "asking" || state === "connecting" || !host.enabled() || unchosen;
    // The tip only exists while Start is off for want of a microphone.
    if (unchosen && visible.start.includes(state)) startTip.setAttribute("data-tip", t("meetingsVoiceChooseFirst"));
    else startTip.removeAttribute("data-tip");
    startTip.toggleAttribute("data-off", !visible.start.includes(state));
    finish.disabled = !(recording && now.speech >= enough);
    setText(startText, t(failed ? "meetingsVoiceAgain" : "meetingsVoiceStart"));
  }

  const stopWatching = (): void => window.clearInterval(timer);

  async function watch(): Promise<void> {
    try {
      reading = await desktop.watchMyMeetingVoice();
    } catch (error) {
      stopWatching();
      host.fail(error);
      return;
    }
    show();
    // The microphone closes by itself when a reading is saved or cannot go on: nothing more to watch.
    if (reading.state === "done" || reading.state === "failed") {
      stopWatching();
      if (reading.state === "done") void load();
    }
  }

  /** Opens the microphone on this input and watches it until the window closes. */
  function listen(device: string): void {
    desktop.openMyMeetingVoice(device).then(() => {
      stopWatching();
      timer = window.setInterval(() => void watch(), WATCH_EVERY);
      void watch();
    }).catch((error: unknown) => {
      // A recording that runs, or a vault that is locked, tells the person in the window itself.
      reading = { ...(reading ?? emptyReading), state: "failed", error: typeof error === "string" ? error : null };
      show();
    });
  }

  const dialog = mountWindow(shell, document.getElementById("meetings-myvoice-close") ?? undefined, {
    // Closing the window closes the microphone: nothing of a reading that runs is kept.
    onClose: () => {
      stopWatching();
      void desktop.closeMyMeetingVoice().catch(() => {});
      reading = undefined;
      void load();
    },
    // Escape drops a reading that runs and stays; with nothing to drop it closes the window.
    escape: () => {
      if (reading?.state === "recording") {
        void desktop.cancelMyMeetingVoice().catch(() => {});
        return true;
      }
      return reading?.state === "working";
    },
  });

  input.addEventListener("change", () => {
    if (input.value === "") return;
    remember({ id: input.value, name: input.selectedOptions[0]?.textContent ?? "" });
    goneName = "";
    goneStated = false;
    // Also after a microphone that failed: it opens again on the new input, and the window watches it again.
    listen(input.value);
  });
  cancel.addEventListener("click", () => void desktop.cancelMyMeetingVoice().catch((error: unknown) => host.fail(error)));
  finish.addEventListener("click", () => void desktop.finishMyMeetingVoice().catch((error: unknown) => host.fail(error)));
  done.addEventListener("click", () => dialog.close());
  start.addEventListener("click", () => {
    // A microphone that failed is opened again; one that is open starts the reading.
    if (!reading || reading.state === "failed" || reading.state === "idle") {
      if (input.value !== "") listen(input.value);
      return;
    }
    desktop.startMyMeetingVoice().catch((error: unknown) => {
      reading = { ...reading!, state: "failed", error: typeof error === "string" ? error : null };
      show();
    });
  });

  record.addEventListener("click", () => openWindow(record));

  /** Opens the window, the microphone closed until an input is chosen. Focus goes back to `from` when it closes. */
  function openWindow(from: HTMLElement): void {
    reading = undefined;
    goneName = "";
    goneStated = false;
    known = [];
    input.value = "";
    show();
    dialog.open(from, input);
    // The inputs are listed without opening one. Only the input the person chose before, if it is still there, opens.
    desktop.listMyMeetingVoiceInputs().then(list => {
      if (!dialog.isOpen()) return;
      known = list;
      const first = startingInput(list, remembered());
      if (first.kind === "gone") {
        goneName = first.name;
        goneStated = true;
        remember(null);
      }
      show();
      if (first.kind === "use") {
        input.value = first.input.id;
        listen(first.input.id);
      }
    }).catch((error: unknown) => {
      reading = { ...emptyReading, state: "failed", error: typeof error === "string" ? error : null };
      show();
    });
  }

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
    open: openWindow,
    enrolled: () => enrolled,
    retranslate(): void {
      retranslate();
      words();
      if (dialog.isOpen()) show();
    },
  };
}
