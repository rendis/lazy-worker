import "./meeting-voices.css";
import { desktop, type MeetingVoice } from "../bridge/desktop";
import { collapse, h, icon, setText } from "../ui/dom";
import { confirmInline, emptyState, iconButton } from "../ui/ui";
import type { Message } from "../i18n/messages";
import { mountWindow } from "../ui/windows";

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
    const renameControl = iconButton({ icon: "pencil", label: t("knownRename") });
    const removeControl = iconButton({ icon: "trash-2", label: t("knownDelete") });
    const rename = renameControl.button;
    const remove = removeControl.button;
    const actions = h("span", { class: "known-voice-actions" }, renameControl.root, removeControl.root);
    // The question sits under the line, so the line keeps its place and its words.
    const confirm = collapse(confirmInline({
      question: t("knownDeleteAsk"), detail: t("knownDeleteDetail"), yes: t("knownDelete"), class: "known-voice-confirm",
      onYes: () => { desktop.deleteMeetingVoice(voice.id).then(() => load()).then(() => host.changed()).catch(failed); },
      onNo: () => asking(false),
    }).root);
    const line = h("div", { class: "known-voice" }, icon("user-round"), name, actions);
    const asking = (on: boolean) => {
      confirm.set(on);
      actions.inert = on;
      (on ? confirm.root.querySelector<HTMLElement>("[data-confirm-no]")! : remove).focus({ preventScroll: true });
    };
    remove.addEventListener("click", () => asking(true));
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
    return h("div", { class: "known-voice-item" }, line, confirm.root);
  }

  function draw(): void {
    if (voices.length === 0) {
      list.replaceChildren(emptyState({ icon: "users", title: t("knownEmpty"), text: t("knownEmptyHint") }));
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
