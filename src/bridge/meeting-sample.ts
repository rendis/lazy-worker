/** Sample speech for browser previews and the floating window test. No recorded content. */
import type { FormattedLine, LiveItem, LiveSegment, LiveSummary, LiveVoices } from "./meeting-types";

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

/** The lines that have arrived by `seconds`, with the ids that the app gives them. A line is final when it ends, as the model wrote it. */
export function sampleSegments(seconds: number, marker = ""): LiveSegment[] {
  return script
    .map((line, index) => segmentOf(line, index, raw(line.text) + marker))
    .filter(segment => segment.endMs <= seconds * 1000);
}

/** The formatted text of the lines, `FORMAT_DELAY_MS` after each one was final. */
export function sampleFormatted(seconds: number, marker = ""): FormattedLine[] {
  return script
    .map((line, index) => ({ id: index + 1, text: line.text + marker, endMs: line.at * 1000 + 2400 }))
    .filter(line => line.endMs + FORMAT_DELAY_MS <= seconds * 1000)
    .map(({ id, text }) => ({ id, text }));
}

/** The phrase that is being said at `seconds`: the words so far, provisional (as the model writes them), or null between phrases. */
export function samplePartial(seconds: number, marker = ""): { channel: "you" | "others"; speaker: string | null; text: string; sinceMs: number } | null {
  const now = seconds * 1000;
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
  const summary: LiveSummary = { live: true, title: null, decisions: [], tasks: [], questions: [], keyPoints: [], droppedSources: 0, updatedAt: Math.floor(Date.now() / 1000) };
  summary.decisions.push(item("Lanzamiento el 15 de enero, si los precios están listos", [2, 3]));
  if (seconds >= 16) summary.tasks.push(item("Pedro revisa los precios", [5], { owner: "Persona 3", due: "10 ene" }));
  if (seconds >= 22) summary.questions.push(item("¿Quién presenta la demo al cliente?", [6, 7]));
  if (seconds >= 32) summary.tasks.push(item("Enviar las notas de la reunión", [9], { owner: "Tú" }));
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
