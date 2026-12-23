import type { SpeechEngine } from "../bridge/desktop-types";

export type { SpeechEngine };

/**
 * The speech models that write a meeting, by the name a person reads. The ids are the ones that Rust writes in each line
 * (`TranscriptionEngine::id`). They are names of products, so they are not translated.
 */
export const SPEECH_MODELS = { whisper: "whisper-large-v3-turbo", parakeet: "parakeet-tdt-0.6b-v3", cohereNano: "cohere-nano" } as const satisfies Record<SpeechEngine, string>;

const NAMES: Record<string, string> = { [SPEECH_MODELS.whisper]: "Large v3 Turbo", [SPEECH_MODELS.parakeet]: "Parakeet v3", [SPEECH_MODELS.cohereNano]: "Cohere Nano" };

export function speechModelName(id: string): string {
  return NAMES[id] ?? id;
}

/** The engine that the live snapshot names (`speechModel`), when it is one that this release knows. */
export function engineOf(id: string | null | undefined): SpeechEngine | undefined {
  return (Object.keys(SPEECH_MODELS) as SpeechEngine[]).find(engine => SPEECH_MODELS[engine] === id);
}

/**
 * The lines where the model changed: each line whose model differs from the nearest line before it that has one. A line
 * from before the models were recorded has none, and neither starts nor ends a change.
 */
export function modelChanges(lines: Iterable<{ id: number; model?: string }>): Set<number> {
  const changed = new Set<number>();
  let before: string | undefined;
  for (const line of lines) {
    if (line.model === undefined) continue;
    if (before !== undefined && line.model !== before) changed.add(line.id);
    before = line.model;
  }
  return changed;
}

/** How long a chosen model may wait for the recording to name it before the page shows the model it really has again. */
export const CHOICE_WAIT_MS = 30_000;

/** A speech model that the person chose, for the recording that was running then, and when. */
export type SpeechChoice = { engine: SpeechEngine; meeting: string; at: number };

/**
 * The choice that still waits after a read of the recording: it ends when the recording names that model, when the recording
 * ends or another one starts, or after `CHOICE_WAIT_MS` (the model failed to load and the old one runs on).
 */
export function pendingChoice(
  choice: SpeechChoice | null,
  recording: { id: string; speechModel?: string | null } | null,
  now: number,
): SpeechChoice | null {
  if (!choice || !recording || recording.id !== choice.meeting) return null;
  if (engineOf(recording.speechModel) === choice.engine) return null;
  return now - choice.at >= CHOICE_WAIT_MS ? null : choice;
}
