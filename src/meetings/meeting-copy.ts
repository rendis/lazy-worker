/**
 * Copy and cut in the meeting views go through native code. WebKit's own copy writes rich text (web archive, HTML, RTF)
 * to the general pasteboard, where clipboard managers keep it. The page catches the event, and the app writes the
 * selected text with the concealed marker of nspasteboard.org (`copyMeetingText`). One listener on the view covers the
 * document, the transcript, the live panes, and the notes editor (a text field or Tiptap).
 */

/** The text that the person selected inside `root`: the range of a text field, or the selection of the page. */
function selected(): string {
  const active = document.activeElement;
  if (active instanceof HTMLInputElement || active instanceof HTMLTextAreaElement) {
    const { selectionStart, selectionEnd, value } = active;
    return selectionStart !== null && selectionEnd !== null ? value.slice(selectionStart, selectionEnd) : "";
  }
  return window.getSelection()?.toString() ?? "";
}

/** Sends every copy and cut inside `root` to `write`, and keeps the system's rich copy off the pasteboard. */
export function concealCopies(root: HTMLElement, write: (text: string) => Promise<void>, fail: (error: unknown) => void): void {
  for (const kind of ["copy", "cut"] as const) {
    root.addEventListener(kind, event => {
      const text = selected();
      // An empty selection copies nothing, as it does elsewhere.
      event.preventDefault();
      if (text === "") return;
      write(text).catch(fail);
      // A cut also removes the selection, through the editing command that undo knows.
      if (kind === "cut") document.execCommand("delete");
    });
  }
}
