import { aiBridge } from "./native/ai";
import { followFaults } from "./native/faults";
import { devicesBridge } from "./native/devices";
import { filesBridge } from "./native/files";
import { mailboxBridge } from "./native/mailbox";
import { meetingsBridge } from "./native/meetings";
import { systemBridge } from "./native/system";
import { whiteboardBridge } from "./native/whiteboard";

export * from "./desktop-types";
export type { MeetingSpeakerTarget } from "./native/meetings";
export type {
  WhiteboardBoardPlan,
  WhiteboardBoardRecord,
  WhiteboardBoardSummary,
  WhiteboardControlsPlan,
  WhiteboardDisplayInfo,
  WhiteboardFolder,
  WhiteboardHostPlan,
  WhiteboardLibrarySnapshot,
  WhiteboardOverlayPlan,
  WhiteboardPoint,
  WhiteboardRect,
  WhiteboardScreenMode,
  WhiteboardSnapshot,
  WhiteboardStoredAsset,
  WhiteboardStrokeOwner,
  WhiteboardSurface,
  WhiteboardWorkspaceState,
} from "./native/whiteboard";

followFaults();

export const desktop = {
  ...systemBridge,
  ...devicesBridge,
  ...filesBridge,
  ...mailboxBridge,
  ...meetingsBridge,
  ...aiBridge,
  ...whiteboardBridge,
};
