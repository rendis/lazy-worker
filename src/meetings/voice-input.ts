import type { VoiceInput } from "../bridge/desktop";

/**
 * Which input "Tu voz" opens with. The system's default is never assumed: only an input the person chose before, and
 * that is still connected, is used. One that is gone is said so and nothing is opened.
 */
export type StartingInput = { kind: "none" } | { kind: "use"; input: VoiceInput } | { kind: "gone"; name: string };

export function startingInput(listed: VoiceInput[], remembered: VoiceInput | null): StartingInput {
  if (!remembered) return { kind: "none" };
  const found = listed.find(entry => entry.id === remembered.id);
  return found ? { kind: "use", input: found } : { kind: "gone", name: remembered.name };
}
