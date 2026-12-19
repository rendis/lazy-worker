import { messages, type Message } from "../i18n/messages";

/** The code of a summary that waits: nobody writes the summaries yet (`engine::UNSET`). */
export const ENGINE_UNSET = "meetingsEngineUnset";

/** Why a summary failed, in words: the message of the engine's code, the engine that is not chosen yet, or the generic line. */
export function failureKey(code: string | null | undefined): Message {
  if (code === ENGINE_UNSET) return "liveSummaryNoEngine";
  return code && code !== "meetingsSummaryFailed" && code in messages.en ? code as Message : "liveSummaryFailed";
}

/** The quiet line about the live text correction ("formatting"), or "" when there is nothing to say. */
export function formatWords(format: { working: boolean; code: string | null }, translate: (key: Message) => string): string {
  if (format.working) return translate("liveFormatting");
  if (format.code === ENGINE_UNSET) return translate("liveFormatOff");
  return format.code ? translate("liveFormatFailed") : "";
}
