import "./meeting-voices.css";
import { desktop, type MeetingVoice } from "./desktop";
import { h, icon, setText, tipped } from "./dom";
import type { Message } from "./messages";
import { mountWindow } from "./windows";

/**
 * "Voces conocidas → Administrar" (storytelling section 9): the voices that this device knows from the names the person
 * gave in earlier meetings. A later meeting gives a voice that sounds like one of them its name. The person renames a voice
 * or deletes it. Nothing of how a voice sounds reaches the page: only its name, as text. They stay on this device.
 * Delete asks in place and cannot be undone.
 */
type Host = {
  translate(key: Message): string;
  refreshIcons(): void;
  fail(error: unknown): void;
  /** The list changed: the count in the settings row is read again. */
  changed(): void;
};

export function mountKnownVoices(host: Host) {
  const t = host.translate;
  const shell = document.getElementById("meetings-voices-window")!;
  const list = document.getElementById("meetings-voices-list")!;
  const dialog = mountWindow(shell, document.getElementById("meetings-voices-close") ?? undefined, { onClose: () => list.replaceChildren() });
  let voices: MeetingVoice[] = [];

  const failed = (error: unknown) => host.fail(error);

  function row(voice: MeetingVoice): HTMLElement {
    const name = h("span", { class: "known-voice-name", title: voice.name }, voice.name);
    const rename = h("button", { type: "button", class: "icon-button", "aria-label": t("knownRename") }, icon("pencil"));
    const remove = h("button", { type: "button", class: "icon-button", "aria-label": t("knownDelete") }, icon("trash-2"));
    const actions = h("span", { class: "known-voice-actions" }, tipped(rename, t("knownRename")), tipped(remove, t("knownDelete")));
    const question = h("span", { class: "known-voice-question", role: "alert" }, t("knownDeleteAsk"));
    const yes = h("button", { type: "button", class: "icon-button" }, icon("check"));
    const no = h("button", { type: "button", class: "icon-button" }, icon("x"));
    const ask = h("span", { class: "known-voice-ask", inert: true }, question, h("span", { class: "menu-ask-buttons" }, tipped(yes, t("docYes")), tipped(no, t("docNo"))));
    const line = h("div", { class: "known-voice" }, icon("user-round"), name, h("span", { class: "known-voice-stack" }, actions, ask));
    const asking = (on: boolean) => {
      line.toggleAttribute("data-asking", on);
      ask.inert = !on;
      actions.inert = on;
      (on ? yes : remove).focus({ preventScroll: true });
    };
    remove.addEventListener("click", () => asking(true));
    no.addEventListener("click", () => asking(false));
    ask.addEventListener("keydown", event => {
      if (event.key === "Escape") {
        event.stopPropagation();
        asking(false);
      }
    });
    yes.addEventListener("click", () => {
      desktop.deleteMeetingVoice(voice.id).then(() => load()).then(() => host.changed()).catch(failed);
    });
    rename.addEventListener("click", () => {
      const input = h("input", { class: "known-voice-input", type: "text", maxlength: "60", value: voice.name, "aria-label": t("knownRename"), spellcheck: "false" });
      const save = () => {
        const next = input.value.trim();
        if (next === "" || next === voice.name) return cancel();
        desktop.renameMeetingVoice(voice.id, next).then(() => load()).catch(failed);
      };
      const cancel = () => {
        input.replaceWith(name);
        rename.focus({ preventScroll: true });
      };
      input.addEventListener("keydown", event => {
        if (event.key === "Enter") save();
        if (event.key === "Escape") {
          event.stopPropagation();
          cancel();
        }
      });
      input.addEventListener("blur", () => {
        if (input.isConnected) save();
      });
      name.replaceWith(input);
      input.focus();
      input.select();
    });
    return line;
  }

  function draw(): void {
    if (voices.length === 0) {
      list.replaceChildren(h("p", { class: "known-voices-empty setting-note" }, t("knownEmpty")));
    } else {
      list.replaceChildren(...voices.map(row));
    }
    host.refreshIcons();
  }

  async function load(): Promise<void> {
    voices = await desktop.listMeetingVoices();
    draw();
  }

  return {
    async open(from?: HTMLElement): Promise<void> {
      await load();
      dialog.open(from, document.getElementById("meetings-voices-close") ?? undefined);
    },
    retranslate(): void {
      const title = document.getElementById("meetings-voices-title");
      if (title) setText(title, t("meetingsKnownVoices"));
      if (dialog.isOpen()) draw();
    },
  };
}
