import type { Message } from "../i18n/messages";
import { h } from "../ui/dom";
import { fadeText } from "../ui/motion";
import type { Bridge } from "./meeting-bridge";

/** Load the editor only on demand. Keep a dirty draft until the vault accepts the exact value we submitted. */
export function floatWriting(t: (key: Message) => string, bridge: Bridge, demo: boolean, draw: () => void) {
  const status = h("span", { class: "float-note-state", role: "status" });
  const root = h("section", { class: "float-column", id: "float-pane-notes", role: "tabpanel", "aria-labelledby": "float-tab-notes", hidden: true }, status);
  let editor: ReturnType<typeof import("./float-notes").floatNotes> | undefined;
  let current: { id: string; base: string; value: string } | undefined;
  let writing: Promise<boolean> | undefined;
  let timer = 0;
  let version = 0;
  const report = (text: string) => fadeText(status, text);

  function flush(): Promise<boolean> {
    clearTimeout(timer);
    if (writing) return writing;
    const draft = current;
    if (!draft || draft.base === draft.value) return Promise.resolve(true);
    writing = (async () => {
      try {
        while (draft.base !== draft.value) {
          const value = draft.value;
          await bridge.saveNotes(draft.id, draft.base, value);
          draft.base = value;
        }
        report(demo ? "" : t("liveNotesSaved"));
        return true;
      } catch (error) {
        report(t(error === "meetingNotesConflict" ? "meetingNotesConflict" : "meetingNotesUnsaved"));
        return false;
      } finally {
        writing = undefined;
      }
    })();
    return writing;
  }

  async function enter() {
    const request = ++version;
    try {
      const [{ floatNotes }, state] = await Promise.all([import("./float-notes"), bridge.live()]);
      if (request !== version || !state.recording) return;
      if (!editor) {
        editor = floatNotes(t, value => {
          if (!current) return;
          current.value = value;
          report(demo || current.base === value ? "" : t("floatSaving"));
          clearTimeout(timer);
          timer = window.setTimeout(() => void flush(), 350);
        });
        root.prepend(editor.root);
        draw();
      }
      if (!current || current.id !== state.recording.id || (!writing && current.base === current.value)) {
        current = { id: state.recording.id, base: state.notes, value: state.notes };
        editor.set(state.notes);
        report("");
      }
      editor.setEditable(true);
    } catch {
      if (request === version) report(t("floatActionFailed"));
    }
  }

  let editing = false;
  root.addEventListener("pointerdown", event => {
    if (editing || !(event.target instanceof Element) || !event.target.closest(".float-note-editor")) return;
    editing = true;
    void bridge.editNotes(true).then(() => {
      if (editing) root.querySelector<HTMLElement>('[contenteditable="true"]')?.focus({ preventScroll: true });
    }).catch(() => {
      editing = false;
      report(t("floatActionFailed"));
    });
  });
  function release() {
    if (!editing) return;
    editing = false;
    editor?.blur();
    void bridge.editNotes(false).catch(() => {});
    void flush();
  }
  window.addEventListener("blur", release);
  root.addEventListener("keydown", event => { if (event.key === "Escape") release(); });
  function finish() {
    editor?.setEditable(false);
    leave();
  }
  function leave() {
    ++version;
    release();
    void flush();
  }
  return { root, enter, leave, finish, flush };
}
