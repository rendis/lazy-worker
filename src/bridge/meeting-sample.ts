/** Sample speech for browser previews and the floating window test. No recorded content. */
import type { FormattedLine, LiveItem, LiveSegment, LiveSummary, LiveTopic, LiveVoices } from "./meeting-types";

/** A line and the second of the meeting at which it arrives. `you` is the microphone, `v1` and the rest are voices. */
const script: { at: number; speaker: string | null; text: string }[] = [
  { at: 1, speaker: "v1", text: "Buenas, ¿empezamos? Hoy toca cerrar el plan del primer trimestre." },
  { at: 4, speaker: "v2", text: "Sí. Antes de nada, ¿confirmamos la fecha de lanzamiento?" },
  { at: 7, speaker: "v1", text: "El 15 de enero, si los precios están listos." },
  { at: 10, speaker: "you", text: "Perfecto, lo anoto." },
  { at: 13, speaker: "v3", text: "Reviso los precios antes del diez y les aviso." },
  { at: 17, speaker: "v2", text: "Queda una duda: ¿quién presenta la demo al cliente?" },
  { at: 21, speaker: "v1", text: "Lo vemos en la próxima, no es urgente." },
  { at: 25, speaker: "v3", text: "Entonces dejo anotado el precio de la licencia anual para mañana." },
  { at: 29, speaker: "you", text: "Yo envío las notas de hoy esta tarde." },
  { at: 34, speaker: "v2", text: "Genial. Una cosa más: el equipo de soporte necesita el guion nuevo la semana que viene." },
  { at: 40, speaker: "v1", text: "Lo prepara Laura. Gracias a todos." },
];

const item = (text: string, sources: number[], extra: Partial<LiveItem> = {}): LiveItem => ({ text, owner: null, due: null, sources, unsourced: false, ...extra });

/** How long after a line is final that the formatting writes its text (the sample plays the three layers of a live transcript). */
export const FORMAT_DELAY_MS = 2500;

/** The phrase as the model writes it down: no punctuation, no leading capital. The formatting gives the script text back. */
const raw = (text: string): string => text.replace(/[¿?¡!,.]/g, "").replace(/^\p{Lu}/u, letter => letter.toLowerCase());

const segmentOf = (line: (typeof script)[number], index: number, text: string): LiveSegment =>
  ({ id: index + 1, startMs: (line.at - 1) * 1000 + 200, endMs: line.at * 1000 + 2400, speaker: line.speaker, text });

/**
 * `?speech=chunks` plays the chunks of the app (`transcribe::chunker`): the lines of one channel in a row are one chunk
 * (three at most), its provisional text grows over all of them, and its final lines arrive together when it ends.
 */
const chunks: number[][] = (() => {
  const out: number[][] = [];
  for (const [index, line] of script.entries()) {
    const open = out[out.length - 1];
    const last = open && script[open[open.length - 1]];
    if (open && last && (last.speaker === "you") === (line.speaker === "you") && open.length < 3) open.push(index);
    else out.push([index]);
  }
  return out;
})();

/** When the line at `index` is final: when it ends, or with `chunked` when its chunk ends. */
const finalAt = (index: number, chunked: boolean): number => {
  const chunk = chunked ? chunks.find(group => group.includes(index))! : [index];
  const last = chunk[chunk.length - 1];
  return segmentOf(script[last], last, "").endMs;
};

/** The lines that have arrived by `seconds`, with the ids that the app gives them. A line is final when it ends, as the model wrote it. */
export function sampleSegments(seconds: number, marker = "", chunked = false): LiveSegment[] {
  return script
    .map((line, index) => ({ segment: segmentOf(line, index, raw(line.text) + marker), at: finalAt(index, chunked) }))
    .filter(({ at }) => at <= seconds * 1000)
    .map(({ segment }) => segment);
}

/** The formatted text of the lines, `FORMAT_DELAY_MS` after each one was final. */
export function sampleFormatted(seconds: number, marker = "", chunked = false): FormattedLine[] {
  return script
    .map((line, index) => ({ id: index + 1, text: line.text + marker, endMs: finalAt(index, chunked) }))
    .filter(line => line.endMs + FORMAT_DELAY_MS <= seconds * 1000)
    .map(({ id, text }) => ({ id, text }));
}

/** The phrase that is being said at `seconds`: the words so far, provisional (as the model writes them), or null between phrases. */
export function samplePartial(seconds: number, marker = "", chunked = false): { channel: "you" | "others"; speaker: string | null; text: string; sinceMs: number } | null {
  const now = seconds * 1000;
  if (chunked) {
    for (const chunk of chunks) {
      const first = segmentOf(script[chunk[0]], chunk[0], "");
      const end = finalAt(chunk[0], true);
      if (now < first.startMs + 1000 || now >= end) continue;
      // Every word said so far in the chunk, as one quick reading of all its audio gives it.
      const said = chunk.flatMap(index => {
        const { startMs, endMs } = segmentOf(script[index], index, "");
        if (now < startMs) return [];
        const words = raw(script[index].text).split(" ");
        return words.slice(0, Math.max(1, Math.ceil(words.length * Math.min(1, (now - startMs) / (endMs - startMs - 1500)))));
      });
      const speaking = [...chunk].reverse().find(index => segmentOf(script[index], index, "").startMs <= now)!;
      return { channel: script[speaking].speaker === "you" ? "you" : "others", speaker: script[speaking].speaker, text: said.join(" ") + marker, sinceMs: first.startMs };
    }
    return null;
  }
  for (const [index, line] of script.entries()) {
    const { startMs, endMs } = segmentOf(line, index, "");
    // The words show a second after the phrase starts, and a pause of 1.5 s ends it (the final text comes at its end).
    if (now < startMs + 1000 || now >= endMs) continue;
    const words = raw(line.text).split(" ");
    const shown = Math.max(1, Math.ceil(words.length * Math.min(1, (now - startMs - 1000) / (endMs - startMs - 1500))));
    return { channel: line.speaker === "you" ? "you" : "others", speaker: line.speaker, text: words.slice(0, shown).join(" ") + marker, sinceMs: startMs };
  }
  return null;
}

/** The running summary at `seconds`: it grows as the meeting does. */
export function sampleSummary(seconds: number): LiveSummary | null {
  if (seconds < 12) return null;
  const summary: LiveSummary = {
    live: true, version: 2, title: null, overview: null, topics: [], decisions: [], tasks: [], questions: [], keyPoints: [], droppedSources: 0, updatedAt: Math.floor(Date.now() / 1000),
  };
  // Version 2: the people are tokens. The four sections stay (names in place of tokens) as the app writes them for the last stable release.
  const launch: LiveTopic = { title: "Fecha de lanzamiento", startMs: 1000, endMs: 9400, points: [{ text: "@{v1} fija el lanzamiento para el 15 de enero, si los precios están listos.", kind: "decision", sources: [2, 3], unsourced: false }] };
  summary.topics!.push(launch);
  summary.decisions.push(item("Carlos Vega fija el lanzamiento para el 15 de enero, si los precios están listos.", [2, 3]));
  if (seconds >= 16) summary.tasks.push(item("Pedro Ruiz revisa los precios", [5], { owner: "Pedro Ruiz", ownerVoice: "v3", due: "10 ene" }));
  if (seconds >= 22) {
    summary.topics!.push({ title: "Demo al cliente", startMs: 17_000, endMs: 23_400, points: [{ text: "Queda abierto quién presenta la demo al cliente; @{v1} lo deja para la próxima.", kind: "question", sources: [6, 7], unsourced: false }] });
    summary.questions.push(item("Queda abierto quién presenta la demo al cliente; Carlos Vega lo deja para la próxima.", [6, 7]));
  }
  if (seconds >= 28) summary.byPerson = [{ person: "@{you}", items: [{ kind: "waiting", text: "@{v3} confirma el precio de la licencia anual.", sources: [8], unsourced: false }] }];
  if (seconds >= 32) summary.tasks.push(item("Envío las notas de la reunión", [9], { owner: "Yo", ownerVoice: "you" }));
  if (seconds >= 22) summary.overview = "@{v1} cierra el plan del trimestre: lanzamiento el 15 de enero y la demo al cliente sigue abierta.";
  return summary;
}

/** The demo and `?names` start named. Otherwise a compatible call may suggest a name from its window. */
export function sampleVoices(named: boolean, suggest: boolean): LiveVoices {
  return {
    names: named ? { v1: "Carlos Vega", v2: "Laura Méndez", v3: "Pedro Ruiz" } : {},
    proposals: !named && suggest ? { v2: { name: "Laura Méndez", votes: 7, of: 8, program: "zoom" } } : {},
    known: [], merged: {},
  };
}
