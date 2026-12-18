import { desktop, type VoiceInput, type VoiceReading } from "../bridge/desktop";
import { collapse, fill, h, labels, note, setText } from "../ui/dom";
import { messages, type Message } from "../i18n/messages";
import { actionButton, confirmInline, iconButton, notice as noticeWash, settingRow } from "../ui/ui";
import { startingInput } from "./voice-input";
import { advance, ENOUGH, heardWords, reachedEnd, readEnough, textWords, type TextWord } from "./voice-reading";
import { mountWindow } from "../ui/windows";

/**
 * "Tu voz" (Ajustes > General): the row that records the person's own voice, and the window where they read a short text
 * to the microphone. The window listens from the first sound: each word of the text is marked when the speech model hears
 * it, Finish opens once most of the text is read, and the reading ends by itself at the last word. The vault opens before
 * the window does (explained first), because the voiceprint is kept there. Once it is recorded, meetings write "Tú" for
 * that voice on any channel, also when several people share one microphone. Only whether a voice is kept reaches the
 * page: the voiceprint stays encrypted in the vault, and the audio is dropped as soon as the app has measured it.
 * Deleting asks in place and cannot be undone.
 */
type Host = {
  translate(key: Message): string;
  refreshIcons(): void;
  fail(error: unknown): void;
  /** Whether the controls may be used (the app is loaded, and this is the device of the person). */
  enabled(): boolean;
  /** The language of the interface, which is the language of the text to read. */
  language(): "es" | "en";
  /** Opens the vault, explaining first what the system asks. False when the person declines. */
  openVault(from: HTMLElement): Promise<boolean>;
  /** The name that copies and exports give the person ("Your name in shared summaries"), and how it is kept. */
  owner: { value(): string | null; save(name: string | null): void };
};
/** The longest name that the settings keep for the person. */
const OWNER_MAX = 60;

/** How often the window asks the app how the reading goes. It is also how the app knows the window is still there. */
const WATCH_EVERY = 150;
/** Where this viewer keeps the input it chose last (its id and its name, to say so when it is gone). */
const INPUT_STORE = "lw-my-voice-input";
const emptyReading: VoiceReading = {
  state: "idle", level: 0, seconds: 0, heard: "", heardCount: 0, hearing: false, error: null, inputs: [], device: null, gone: false,
};

export function mountMyVoice(host: Host) {
  const t = host.translate;
  const { bind, retranslate } = labels(t);
  let enrolled = false;
  let reading: VoiceReading | undefined;
  let timer = 0;
  let testOnly = false;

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
  const detail = h("span");
  const yesWord = h("span");
  const ask = confirmInline({
    question, detail, yes: yesWord, class: "meetings-confirm",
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

  // The name that shared summaries (copies, exports) give the person where the summary says them. In the app they see "Tú".
  const ownerInput = h("input", {
    type: "text", class: "meetings-glossary-input meetings-owner-input", maxlength: String(OWNER_MAX), spellcheck: "false", autocomplete: "off",
    "aria-labelledby": "meetings-owner-label",
  });
  const ownerLabel = bind(h("span", { id: "meetings-owner-label" }), "meetingsOwnerName");
  const ownerNote = h("span", { class: "setting-note" });
  const ownerRow = settingRow({ icon: "pencil", class: "meetings-row", label: ownerLabel, note: ownerNote, control: ownerInput });
  ownerInput.addEventListener("change", () => {
    const name = ownerInput.value.trim().slice(0, OWNER_MAX);
    ownerInput.value = name;
    host.owner.save(name === "" ? null : name);
  });
  const root = h("div", { class: "meetings-my-voice" }, row, confirm.root, ownerRow);

  const words = () => {
    setText(question, t("meetingsMyVoiceDeleteAsk"));
    setText(detail, t("meetingsMyVoiceDeleteDetail"));
    setText(yesWord, t("meetingsMyVoiceDelete"));
    setText(noteText, t(enrolled ? "meetingsMyVoiceDone" : "meetingsMyVoiceNote"));
    setText(record.querySelector("span")!, t(enrolled ? "meetingsMyVoiceAgain" : "meetingsMyVoiceRecord"));
    removeControl.setLabel(t("meetingsMyVoiceDelete"));
    setText(ownerNote, t("meetingsOwnerNameNote"));
    ownerInput.placeholder = t("meetingsOwnerNamePlaceholder");
  };

  // --- The window ----------------------------------------------------------------------------------------------------

  const shell = document.getElementById("meetings-myvoice-window")!;
  const intro = document.getElementById("meetings-myvoice-intro")!;
  const text = document.getElementById("meetings-myvoice-text")!;
  const input = document.getElementById("meetings-myvoice-input") as HTMLSelectElement;
  const level = document.getElementById("meetings-myvoice-level")!;
  const meter = document.getElementById("meetings-myvoice-meter")!;
  const over = document.getElementById("meetings-myvoice-over") as HTMLButtonElement;
  const finish = document.getElementById("meetings-myvoice-finish") as HTMLButtonElement;
  const retry = document.getElementById("meetings-myvoice-retry") as HTMLButtonElement;
  const done = document.getElementById("meetings-myvoice-done") as HTMLButtonElement;
  const unlock = document.getElementById("meetings-myvoice-unlock") as HTMLButtonElement;

  // The text, one element per word, so a word that is heard is marked in place. It is built again only when the
  // language changes.
  let shownText = "";
  let textList: TextWord[] = [];
  let wordNodes: HTMLElement[] = [];
  /** How many words of the text were read, from the start. It only goes forward while a reading lasts. */
  let place = 0;
  /** The last quick reading that moved the place, so the same words are never counted twice. */
  let heardSeen = 0;
  /** The end was heard, or Finish pressed: the window asked to finish once for this reading. */
  let finishAsked = false;
  /** The error shown last, so a new one starts the marks over (the app dropped the audio of that reading). */
  let errorSeen: string | null = null;

  function showText(): void {
    const value = t("meetingsVoiceText");
    if (value === shownText) return;
    shownText = value;
    textList = textWords(value);
    wordNodes = textList.map(word => h("span", { class: "meetings-myvoice-word" }, word.shown));
    const parts: (HTMLElement | string)[] = [];
    wordNodes.forEach((node, index) => parts.push(...(index > 0 ? [" ", node] : [node])));
    text.replaceChildren(...parts);
    place = 0;
  }

  /** Starts the marks over: a new input, Start over, or a reading the app could not keep. */
  function restart(): void {
    place = 0;
    heardSeen = 0;
    finishAsked = false;
  }

  // One place of one height for how the reading stands, so the window never changes size: an icon of the state, one line,
  // the words read, and a bar of the text read that turns green once Finish opens (the mark is where that happens), or
  // sweeps while the voice is measured. A failure takes the same place as a notice.
  const marks = h("span", { class: "meetings-myvoice-icon", "aria-hidden": "true" },
    h("span", { "data-for": "asking connecting working" }, h("span", { class: "meetings-myvoice-spinner" })),
    h("span", { "data-for": "ready" }, h("i", { "data-lucide": "audio-lines" })),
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

  // The window uses the same input, meter and model for enrollment and a non-persistent microphone test.
  const section = intro.parentElement!;
  const body = h("div", { class: "meetings-myvoice-body" }, ...[...section.children].filter(child => child.tagName !== "HEADER"));
  section.append(body);
  const isOpen = (): boolean => dialog.isOpen();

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

  /** Shows how the window stands: the words read so far are marked, the level moves, and the buttons follow the state. */
  function show(): void {
    const now: VoiceReading = reading ?? emptyReading;
    const { state } = now;
    const working = state === "working";
    setText(intro, t(testOnly ? "meetingPrepTestIntro" : "meetingsVoiceIntro"));
    showText();
    showInputs(now);
    input.disabled = working || state === "done" || !host.enabled();

    // A reading the app could not keep drops its audio and its words: the marks start over with it.
    if (now.error !== errorSeen) {
      errorSeen = now.error;
      if (now.error !== null) restart();
    }
    // Each new quick reading moves the place on; the same one is never counted twice.
    if (state === "ready" && now.heardCount !== heardSeen) {
      heardSeen = now.heardCount;
      place = advance(textList, place, heardWords(now.heard));
    }
    if (state === "done") place = textList.length;
    wordNodes.forEach((node, index) => node.toggleAttribute("data-read", index < place));
    const listening = state === "ready";
    const live = listening && now.hearing;
    text.toggleAttribute("data-live", live);
    // While the speech model loads, the text waits dimmed, so the person does not read words nobody hears yet.
    text.toggleAttribute("data-wait", listening && !now.hearing);
    level.style.setProperty("--level", String(listening ? Math.min(1, Math.max(0, now.level)) : 0));
    meter.setAttribute("aria-valuenow", String(Math.round((listening ? now.level : 0) * 100)));

    // The chosen input is gone: say so once, and forget the choice so nothing is preselected next time.
    if (now.gone && goneName === "") {
      const last = remembered();
      goneName = last?.name ?? "";
      // Only a choice that is not in the list is forgotten, never one the person just made.
      if (!testOnly && last && !now.inputs.some(entry => entry.id === last.id)) remember(null);
    }
    if (!now.gone && !goneStated) goneName = "";
    notice.set(now.gone || goneStated ? fill(t("meetingsVoiceGone"), { name: goneName || "?" }) : "");

    const chosenName = input.selectedOptions[0]?.textContent ?? "";
    const failed = state === "failed" || (state === "ready" && now.error !== null);
    const enough = readEnough(textList, place);
    const line =
      state === "idle" ? t("meetingsVoiceChooseFirst")
      : state === "asking" ? t("meetingsVoiceAsking")
      : state === "connecting" ? fill(t("meetingsVoiceConnecting"), { name: chosenName })
      : working ? t("meetingsVoiceWorking")
      : state === "done" ? t("meetingsVoiceSaved")
      : state === "failed" ? ""
      : !now.hearing ? t("meetingsVoicePreparing")
      : place === 0 ? t("meetingsVoiceReady")
      : enough ? t("meetingsVoiceEnough")
      : t("meetingsVoiceKeepReading");
    // A reading that could not be kept shows its notice until the person reads again.
    const showFailure = state === "failed" || (failed && place === 0);
    stateBox.dataset.state = showFailure ? "failed" : state;
    if (line !== "") setText(lineText, testOnly && live ? t("meetingPrepTestListening") : line);
    if (failed) {
      const key = now.error && now.error in messages.en ? now.error as Message : "meetingAudioFailed";
      setText(failText, fill(t(key), { name: chosenName || t("meetingsVoiceInput") }));
    }
    setText(count, live && place > 0 ? fill(t("meetingsVoiceCount"), { read: place, total: textList.length }) : "");
    track.style.setProperty("--progress", String(textList.length > 0 ? Math.min(1, place / textList.length) : 0));
    track.style.setProperty("--mark", `${ENOUGH * 100}%`);
    track.toggleAttribute("data-enough", enough);

    // Start over and Finish while a reading goes on, Try again after the microphone failed, Done once the voice is kept.
    // A locked vault offers Open in place of Try again, so the person opens it here and reads on.
    const going = state === "ready" || working;
    const locked = state === "failed" && now.error === "meetingsLocked";
    for (const [button, on] of [[over, going && !testOnly], [finish, going && !testOnly], [retry, state === "failed" && !locked], [unlock, locked], [done, state === "done" || testOnly && going]] as const) {
      button.toggleAttribute("data-off", !on);
      button.inert = !on;
    }
    over.disabled = working || place === 0;
    finish.disabled = working || !enough || finishAsked || !host.enabled();

    // The last word was heard: the reading ends by itself, once.
    if (!testOnly && live && reachedEnd(textList, place) && !finishAsked) {
      finishAsked = true;
      void desktop.finishMyMeetingVoice().catch((error: unknown) => host.fail(error));
    }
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
    // A measure that ended (kept or refused) lets the next reading finish again.
    if (reading.state !== "working" && reading.error !== null) finishAsked = false;
    show();
    // The microphone closes by itself when a reading is saved or cannot go on: nothing more to watch.
    if (reading.state === "done" || reading.state === "failed") {
      stopWatching();
      if (reading.state === "done") void load();
    }
  }

  /** Opens the microphone on this input and watches it until the window closes. */
  function listen(device: string): void {
    restart();
    desktop.openMyMeetingVoice(device, host.language(), testOnly).then(() => {
      stopWatching();
      timer = window.setInterval(() => void watch(), WATCH_EVERY);
      void watch();
    }).catch((error: unknown) => {
      // A recording that runs, or a vault that is locked, tells the person in the window itself; the input stays chosen.
      stopWatching();
      reading = { ...(reading ?? emptyReading), state: "failed", device, error: typeof error === "string" ? error : null };
      show();
    });
  }

  /** Closing the window stops listening and clears the samples. */
  function teardown(): void {
    stopWatching();
    void desktop.closeMyMeetingVoice().catch(() => {});
    reading = undefined;
    void load();
  }

  const dialog = mountWindow(shell, document.getElementById("meetings-myvoice-close") ?? undefined, {
    onClose: teardown,
    // Escape waits while the voice is measured; otherwise it closes the window.
    escape: () => reading?.state === "working",
  });

  input.addEventListener("change", () => {
    if (input.value === "") return;
    if (!testOnly) remember({ id: input.value, name: input.selectedOptions[0]?.textContent ?? "" });
    goneName = "";
    goneStated = false;
    // Also after a microphone that failed: it opens again on the new input, and the window watches it again.
    listen(input.value);
  });
  over.addEventListener("click", () => {
    restart();
    show();
    desktop.cancelMyMeetingVoice().catch((error: unknown) => host.fail(error));
  });
  finish.addEventListener("click", () => {
    if (testOnly) return;
    finishAsked = true;
    show();
    desktop.finishMyMeetingVoice().catch((error: unknown) => host.fail(error));
  });
  done.addEventListener("click", () => dialog.close());
  // A microphone that failed (no sound, or gone) opens again on the input that is chosen.
  retry.addEventListener("click", () => {
    if (input.value !== "") listen(input.value);
  });
  // The vault locked (by the screen lock, or before the window): open it here, then listen on the chosen input.
  unlock.addEventListener("click", () => {
    host.openVault(unlock).then(opened => {
      if (opened && input.value !== "") listen(input.value);
    }).catch((error: unknown) => host.fail(error));
  });

  record.addEventListener("click", () => void openWindow(record));

  /**
   * Opens the window, the microphone closed until an input is chosen. The vault opens first, because the voice is kept
   * there, so a reading never ends in "locked" (a test keeps nothing and skips it). Focus goes back to `from` when it closes.
   */
  async function openWindow(from: HTMLElement, mode: "enroll" | "test" = "enroll"): Promise<void> {
    // Trying the microphone keeps nothing (no voice is measured), so it never opens the vault.
    if (mode !== "test" && !(await vaultOpen(from))) return;
    testOnly = mode === "test";
    shell.toggleAttribute("data-test-only", testOnly);
    begin();
    dialog.open(from, input);
    listInputs();
  }

  /** Opens the vault, explained first. False when the person declines, or when it fails (said by the host). */
  async function vaultOpen(from: HTMLElement): Promise<boolean> {
    try {
      return await host.openVault(from);
    } catch (error) {
      host.fail(error);
      return false;
    }
  }

  /** A new reading: the microphone closed until an input is chosen. */
  function begin(): void {
    reading = undefined;
    restart();
    goneName = "";
    goneStated = false;
    known = [];
    input.value = "";
    show();
  }

  /** Lists the inputs without opening one. Only the input the person chose before, if it is still there, opens. */
  function listInputs(): void {
    desktop.listMyMeetingVoiceInputs().then(list => {
      if (!isOpen()) return;
      known = list;
      const first = startingInput(list, remembered());
      if (first.kind === "gone") {
        goneName = first.name;
        goneStated = true;
        if (!testOnly) remember(null);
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
    ownerInput.disabled = !on;
    if (document.activeElement !== ownerInput) ownerInput.value = host.owner.value() ?? "";
    if (!enrolled) confirm.set(false);
    words();
    if (isOpen()) show();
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
      if (isOpen()) show();
    },
  };
}
