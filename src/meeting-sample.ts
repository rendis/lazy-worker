/** A sample meeting for the browser preview of the floating window and the live view. The app never reads this. */
import type { LiveItem, LiveSegment, LiveSummary } from "./meeting-live";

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

/** The lines that have arrived by `seconds`, with the ids that the app gives them. */
export function sampleSegments(seconds: number, marker = ""): LiveSegment[] {
  return script
    .map((line, index): LiveSegment => ({ id: index + 1, startMs: (line.at - 1) * 1000 + 200, endMs: line.at * 1000 + 2400, speaker: line.speaker, text: line.text + marker }))
    .filter(segment => segment.endMs <= seconds * 1000);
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

/** The names that S7 will give voices. The preview shows them with `?names`. */
export const sampleNames: ReadonlyMap<string, string> = new Map([["v1", "Carlos Vega"], ["v2", "Laura Méndez"], ["v3", "Pedro Ruiz"]]);
