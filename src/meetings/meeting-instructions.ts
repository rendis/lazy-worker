import { mountWindow } from "../ui/windows";

/**
 * "Instrucciones del resumen" (Ajustes > Inteligencia): the window where the person edits the instructions part of the
 * prompt that the summary engine receives. The app adds the rest itself (the transcript as data, the output format, the
 * citations of the lines), so an edit never breaks the sources. Saving a text equal to the original stores `null`.
 */
type Host = {
  /** The saved text, or `null` for the original. */
  saved(): string | null;
  /** The original text, as the app ships it. */
  original(): string;
  save(text: string | null): void;
};

export function mountInstructions(host: Host) {
  const shell = document.getElementById("meetings-instructions-window")!;
  const text = document.getElementById("meetings-instructions-text") as HTMLTextAreaElement;
  const reset = document.getElementById("meetings-instructions-reset") as HTMLButtonElement;
  const save = document.getElementById("meetings-instructions-save") as HTMLButtonElement;
  const dialog = mountWindow(shell, document.getElementById("meetings-instructions-close") ?? undefined);
  const changed = () => {
    reset.disabled = text.value.trim() === host.original().trim();
  };
  text.addEventListener("input", changed);
  reset.addEventListener("click", () => {
    text.value = host.original();
    changed();
  });
  save.addEventListener("click", () => {
    const next = text.value.trim();
    host.save(next === "" || next === host.original().trim() ? null : next);
    dialog.close();
  });
  return {
    open(from?: HTMLElement): void {
      text.value = host.saved() ?? host.original();
      changed();
      dialog.open(from, text);
    },
  };
}
