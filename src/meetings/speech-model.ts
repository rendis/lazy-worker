/** Segment ids are persisted in transcripts, including those written with earlier speech models. */
const NAMES: Record<string, string> = {
  "cohere-transcribe-2.0-q8": "Cohere Transcribe 2.0", "tinyasr-en-es-it-pt": "TinyASR", "whisper-large-v3-turbo": "Large v3 Turbo",
  "parakeet-tdt-0.6b-v3": "Parakeet v3", "cohere-nano": "Cohere Nano",
};

export function speechModelName(id: string): string {
  return NAMES[id] ?? id;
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
