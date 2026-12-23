import type { MeetingModelKind, MeetingsSettings, MeetingsState, SpeechEngine } from "./desktop-types";

/** The files of each speech model. */
export const SPEECH_FILES: Record<SpeechEngine, MeetingModelKind> = { whisper: "transcription", parakeet: "parakeet", cohereNano: "cohereNano" };

/** The same files as `needed` in `meetings/models.rs`. Whisper guards the allowed languages of Cohere when there is more than one. */
export function speechModels(settings: Pick<MeetingsSettings, "transcriptionEngine" | "spokenLanguage">): MeetingModelKind[] {
  const own = SPEECH_FILES[settings.transcriptionEngine ?? "whisper"];
  const alone = settings.transcriptionEngine !== "cohereNano" || settings.spokenLanguage === "es" || settings.spokenLanguage === "en";
  return alone ? [own] : [own, "transcription"];
}

/** The speech models that this system offers and whose files are on this device. */
export function readySpeech(state: Pick<MeetingsState, "models" | "speechModels">): SpeechEngine[] {
  return state.speechModels.filter(engine => state.models[SPEECH_FILES[engine]].status === "ready");
}
