/** The pictures of a board: the export panel, the capture of a selection, the marks of the Screen and the preview of the library. */
import { Camera } from "lucide";
import { tr } from "../words";
import { fitScale, rasterPngBytes } from "./drawing";
import type { Editor } from "./editor";
import type { NarrationSession } from "./narration";
import { button } from "./panel-parts";
import { bounds } from "./selection";
import type { stylePickers } from "./style-pickers";
import type { BoardState, Box } from "./types";
import type { WhiteboardWorkspaceHooks } from "./workspace-ui";

export type BoardExportHost = Pick<WhiteboardWorkspaceHooks, "transparent" | "onExportPng" | "onCaptureSelection"> &
  Pick<ReturnType<typeof stylePickers>, "heading" | "choose"> & {
    e: Editor;
    narration: NarrationSession;
    menu: HTMLElement;
    close: () => void;
    toast: (text: string) => void;
  };

export function boardExport({ e, narration, transparent, onExportPng, onCaptureSelection, menu, heading, choose, close, toast }: BoardExportHost) {
  let previewed: BoardState | null = null;

  async function capture(mode: "view" | "all" | "selection", scale = 2): Promise<void> {
    close();
    const objects = narration.project(e.objects);
    let box: Box | null =
      mode === "view" ? e.viewport : mode === "selection" ? e.selectionFrame : bounds(objects);
    if (!box) {
      toast(tr("wbNothingToCapture"));
      return;
    }
    if (mode === "all") {
      box = { x: box.x - 18, y: box.y - 18, w: box.w + 36, h: box.h + 36 };
    }
    const wanted = mode === "view" ? scale * e.v.zoom : scale;
    const effectiveScale = fitScale(box, wanted);
    if (effectiveScale < wanted) {
      toast(tr("wbExportReduced"));
    }
    try {
      const png = await rasterPngBytes({ ...e.log.state, objects }, box, effectiveScale, { includePaper: !transparent, anchorScene: e.objects });
      if (mode === "selection" && onCaptureSelection) {
        onCaptureSelection(png, box);
      } else if (onExportPng) {
        onExportPng(png);
      } else if (onCaptureSelection) {
        onCaptureSelection(png, box);
      }
    } catch {
      toast(tr("wbExportFailed"));
    }
  }

  function panel(): void {
    heading(tr("wbExportPng"));
    const choices: Record<string, string> = {
      view: tr("wbExportView"),
      ...(e.objects.length ? { all: tr("wbExportAll") } : {}),
      ...(e.ids.length ? { selection: tr("wbExportSelection") } : {}),
    };
    let mode: "view" | "all" | "selection" = e.ids.length ? "selection" : "view";
    let scale = 2;
    choose(tr("wbExportRegion"), mode, choices, v => {
      mode = v as "view" | "all" | "selection";
    });
    choose(
      tr("wbScale"),
      String(scale),
      { "0.25": "25 %", "0.5": "50 %", "1": "100 %", "2": "200 %", "4": "400 %" },
      v => {
        scale = Number(v);
      },
    );
    menu.append(button(tr("wbPreview"), Camera, () => void capture(mode, scale), true));
  }

  async function marksPng(box: Box, scale = 2): Promise<Uint8Array> {
    return rasterPngBytes({ ...e.log.state, objects: narration.project(e.objects) }, box, scale, { includePaper: false, anchorScene: e.objects });
  }

  /** Null when the picture could not change, such as after moving the view. */
  async function previewPng(): Promise<Uint8Array | null> {
    const state = e.log.state;
    if (state === previewed) return null;
    const content = bounds(e.objects);
    const target: Box = content
      ? (() => {
          const pad = Math.max(36, Math.min(90, Math.max(content.w, content.h) * 0.14));
          let w = Math.max(320, content.w + pad * 2);
          let h = Math.max(200, content.h + pad * 2);
          const ratio = 16 / 10;
          if (w / h > ratio) h = w / ratio;
          else w = h * ratio;
          const cx = content.x + content.w / 2;
          const cy = content.y + content.h / 2;
          return { x: cx - w / 2, y: cy - h / 2, w, h };
        })()
      : { x: 0, y: 0, w: 640, h: 400 };
    try {
      const png = await rasterPngBytes(state, target, Math.min(1.2, 480 / target.w), { includePaper: true });
      previewed = state;
      return png;
    } catch {
      return null;
    }
  }

  return { capture, panel, marksPng, previewPng };
}
