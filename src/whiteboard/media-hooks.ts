import { desktop } from "../bridge/desktop";
import { system } from "../bridge/system";
import { uint8ToBase64 } from "./engine/capture-preview";
import type { WhiteboardWorkspaceHooks } from "./engine/workspace-ui";

/** Keep imported bytes in the lifetime of their surface, never in tool preferences. */
export function mediaHooks(screen: boolean): Pick<WhiteboardWorkspaceHooks, "onStoreImageBytes" | "onFetchImage" | "onRecognizeInk"> {
  const preview = desktop.currentWindowLabel() === "preview";
  return {
    onFetchImage: preview ? undefined : desktop.fetchWhiteboardImage,
    onRecognizeInk: preview || !system.can.handwriting ? undefined : (width, height, pixels) =>
      desktop.recognizeWhiteboardInk(width, height, uint8ToBase64(pixels)),
    async onStoreImageBytes(bytes, mime) {
      if (preview) {
        const uri = URL.createObjectURL(new Blob([bytes.slice()], { type: mime }));
        return { id: uri, uri, mime };
      }
      const store = screen ? desktop.storeWhiteboardScreenAsset : desktop.storeWhiteboardAsset;
      return store(uint8ToBase64(bytes));
    },
  };
}
