import type { MeetingModelKind, MeetingsSettings } from "./desktop-types";

/** The same files as ModelStore.open_for. Whisper guards the allowed languages when there is more than one. */
export function speechModels(settings: Pick<MeetingsSettings, "transcriptionEngine" | "spokenLanguage">): MeetingModelKind[] {
  if (settings.transcriptionEngine !== "cohereNano") return ["transcription"];
  return settings.spokenLanguage === "es" || settings.spokenLanguage === "en"
    ? ["cohereNano"] : ["cohereNano", "transcription"];
}
