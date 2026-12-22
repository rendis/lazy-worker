/** Copy, cut and paste of a board: its objects, pictures, emojis and whole .lwboard files. */
import { fill } from "../../ui/dom";
import { tr } from "../words";
import { cmdLabel } from "./commands";
import type { Editor } from "./editor";
import { emojis } from "./emoji";
import { decodeImage, type ExtrasApi, pastedFiles, pastedImage, readClipboard } from "./extras";
import { readBoardFile } from "./media";
import type { BoardObject, Point2 } from "./types";

export type ClipboardHost = { e: Editor; extrasApi: ExtrasApi; close: () => void };

export function boardClipboard({ e, extrasApi, close }: ClipboardHost) {
  const { toast } = extrasApi;
  let clip: BoardObject[] = [];
  let clipLabel = "";

  function onBoard(event: Event): boolean {
    const target = event.target as HTMLElement | null;
    return (
      !event.defaultPrevented &&
      !e.drag &&
      !e.editing &&
      !document.querySelector("dialog[open]") &&
      !target?.closest?.("input,textarea,select,[contenteditable=true]")
    );
  }

  function copySelection(cut: boolean, data?: DataTransfer | null): void {
    clip = e.copied();
    const label = `${tr("wbSurfaceBoard")} · ${clip.length === 1 ? cmdLabel(clip[0].type) : fill(tr("wbSelectionCount"), { count: clip.length })}`;
    clipLabel = label;
    if (data) data.setData("text/plain", label);
    else navigator.clipboard?.writeText?.(label).catch(() => toast(tr("wbCopiedHere")));
    if (cut) e.remove();
    toast(tr("wbSelectionCopied"));
  }

  async function pasteBoard(data: DataTransfer | null, location?: Point2 | null): Promise<void> {
    const doc = e.log;
    close();
    try {
      const incoming = data ? pastedFiles(data) : [];
      const boards = incoming.filter(file => /\.lwboard$/i.test(file.name));
      if (boards.length > 1) {
        toast(tr("wbPasteOneBoard"));
        return;
      }
      if (boards.length && extrasApi.importLwboardBytes) {
        try {
          await extrasApi.importLwboardBytes(await readBoardFile(boards[0]));
        } catch {
          toast(tr("wbImportInvalid"));
        }
        return;
      }
      const { image, text } = data
        ? { image: pastedImage(data, incoming), text: data.getData("text/plain") }
        : await readClipboard();
      if (doc !== e.log) return;
      if (image) {
        const entry = await decodeImage(image, extrasApi);
        if (entry && doc === e.log && !e.drag && !e.editing && !document.querySelector("dialog[open]")) {
          extrasApi.insertImage(entry.src, entry.w, entry.h, location ?? undefined, entry.animated);
        }
      } else if (doc === e.log) {
        const glyphs = emojis(text ?? "");
        if (glyphs.length) {
          extrasApi.insertEmoji(glyphs, location ?? undefined);
          return;
        }
        if (clip.length && !incoming.length && (!text || text === clipLabel)) {
          e.paste(clip, undefined, location ?? undefined);
        } else {
          toast(tr("wbPasteNothing"));
        }
      }
    } catch (error) {
      toast(
        error instanceof Error && error.message
          ? error.message
          : tr("wbPasteHint"),
      );
    }
  }

  const onCopy = (event: ClipboardEvent) => {
    if (!onBoard(event) || !e.selected.length) return;
    event.preventDefault();
    copySelection(false, event.clipboardData);
  };
  const onCut = (event: ClipboardEvent) => {
    if (!onBoard(event) || !e.selected.length) return;
    event.preventDefault();
    copySelection(true, event.clipboardData);
  };
  const onPaste = (event: ClipboardEvent) => {
    if (!onBoard(event) || !event.clipboardData) return;
    event.preventDefault();
    void pasteBoard(event.clipboardData);
  };
  document.addEventListener("copy", onCopy);
  document.addEventListener("cut", onCut);
  document.addEventListener("paste", onPaste);

  return {
    /** The objects copied last. */
    copied: () => clip,
    copy: copySelection,
    paste: pasteBoard,
    destroy(): void {
      document.removeEventListener("copy", onCopy);
      document.removeEventListener("cut", onCut);
      document.removeEventListener("paste", onPaste);
    },
  };
}
