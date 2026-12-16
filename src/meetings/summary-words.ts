import { messages, type Message } from "../i18n/messages";

/** The code of a missing local model (`engine::NO_LOCAL_MODEL`). */
export const LOCAL_MISSING = "meetingsLocalMissing";

/** Why a summary failed, in words: the message of the engine's code, or the model of this device that is missing, or the generic line. */
export function failureKey(code: string | null | undefined): Message {
  if (code === LOCAL_MISSING) return "liveSummaryNoModel";
  return code && code !== "meetingsSummaryFailed" && code in messages.en ? code as Message : "liveSummaryFailed";
}

/** The quiet line about the live text correction ("formatting"), or "" when there is nothing to say. */
export function formatWords(format: { working: boolean; code: string | null }, translate: (key: Message) => string): string {
  if (format.working) return translate("liveFormatting");
  if (format.code === LOCAL_MISSING) return translate("liveFormatOff");
  return format.code ? translate("liveFormatFailed") : "";
}
