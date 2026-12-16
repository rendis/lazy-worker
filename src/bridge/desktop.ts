import { aiBridge } from "./native/ai";
import { devicesBridge } from "./native/devices";
import { filesBridge } from "./native/files";
import { mailboxBridge } from "./native/mailbox";
import { meetingsBridge } from "./native/meetings";
import { systemBridge } from "./native/system";

export * from "./desktop-types";
export type { MeetingSpeakerTarget } from "./native/meetings";

export const desktop = {
  ...systemBridge,
  ...devicesBridge,
  ...filesBridge,
  ...mailboxBridge,
  ...meetingsBridge,
  ...aiBridge,
};
