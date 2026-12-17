/** A sample library for the browser preview of the Meetings section. The app never reads this. */
import type { MeetingChange, MeetingDocument, MeetingFilter, MeetingFolder, MeetingItem, MeetingLibrary, MeetingSpeakerTarget, MeetingVoices, SearchAnswer, SearchHit } from "./desktop";
import type { LiveItem, LivePoint, LiveReport, LiveSummary, PointKind, ReportKind } from "./meeting-types";

const item = (text: string, sources: number[], extra: Partial<LiveItem> = {}): LiveItem => ({ text, owner: null, due: null, sources, unsourced: false, ...extra });
const point = (kind: PointKind, text: string, sources: number[], people: string[]): LivePoint => ({ text, kind, sources, unsourced: false, people });
const report = (kind: ReportKind, text: string, sources: number[], people: string[]): LiveReport => ({ kind, text, sources, unsourced: false, people });

const summary = (parts: Partial<LiveSummary>): LiveSummary => ({
  live: false, title: null, decisions: [], tasks: [], questions: [], keyPoints: [], droppedSources: 0, updatedAt: 0, ...parts,
});

type Line = [speaker: string, text: string, tentative?: boolean];

/** Lines of a meeting, one every 20 seconds. A line marked `true` has a first-guess speaker (a voice the diarization may still change). */
const lines = (script: Line[]) =>
  script.map(([speaker, text, tentative], index) => ({ id: index + 1, startMs: index * 20_000 + 400, endMs: index * 20_000 + 6_000, speaker, text, ...(tentative ? { tentative: true } : {}) }));

const DAY = 86_400;

/** The meetings of the sample library. `now` is when the page started, in seconds. Ids are 16 hex digits, as the vault makes them. */
export function sampleMeetings(now: number): MeetingDocument[] {
  const today = new Date(now * 1000);
  today.setHours(0, 0, 0, 0);
  const at = (days: number, hour: number, minute = 0) => Math.floor(today.getTime() / 1000) - days * DAY + hour * 3600 + minute * 60;
  const make = (n: number, meeting: Partial<MeetingDocument> & Pick<MeetingDocument, "title" | "startedAt" | "seconds">): MeetingDocument => ({
    id: n.toString(16).padStart(16, "0"), app: "zoom", folder: null, tags: [], people: [], waiting: false, unnamed: 0, tasks: [],
    summaryOnly: false, segments: [], summary: null, summaryDoc: null, edited: false, notes: "", pictures: [], marks: [], marked: [], usage: [],
    voices: { names: {}, known: [], proposals: {}, merged: {} }, ...meeting,
  });
  const planLines = lines([
    ["v1", "Buenas, ¿empezamos? Hoy toca cerrar el plan del primer trimestre."],
    ["v2", "Sí. Antes de nada, ¿confirmamos la fecha de lanzamiento?"],
    ["v1", "El lanzamiento queda para el 15 de enero, si los precios están listos."],
    ["you", "Perfecto, lo dejo anotado."],
    ["v3", "Reviso los precios antes del diez y les aviso."],
    ["v2", "Queda una duda: ¿quién presenta la demo al cliente?"],
    ["v1", "Lo vemos en la próxima, no es urgente."],
    ["you", "Yo envío el acta al equipo esta tarde."],
    ["v4", "Si hace falta, yo presento la demo.", true],
  ]);
  return [
    make(1, {
      title: "Revisión del plan Q1", kind: "planning", favorite: true, startedAt: at(0, 10), seconds: 45 * 60, folder: "f-launch", tags: ["producto", "q1"], people: ["Carlos Vega", "Laura Méndez", "Pedro Ruiz"],
      notes: "Revisar con finanzas el margen del plan básico antes del viernes.", segments: planLines, waiting: true, unnamed: 2,
      // What its calls used: the correction ran once at the end (three calls), and the summary on Copilot with its price list.
      usage: [
        { job: "format", engine: "copilot", model: "claude-haiku-5.5", calls: 3, failed: 0, measured: 3, input: 21_400, output: 6_900, cached: 0, credits: 0.56 },
        { job: "summary", engine: "copilot", model: "claude-sonnet-5.5", calls: 4, failed: 1, measured: 3, input: 38_200, output: 2_100, cached: 0, credits: 9.74 },
      ],
      // Zoom showed Laura's name on v2 seven of the eight times it spoke; the person named the other two voices.
      voices: { names: { v1: "Carlos Vega", v3: "Pedro Ruiz" }, known: ["v3"], merged: {}, proposals: { v2: { name: "Laura Méndez", votes: 7, of: 8, program: "zoom" } } },
      pictures: [
        { id: 1, atMs: 30_000, mime: "image/webp", width: 640, height: 360 },
        { id: 2, atMs: 100_000, mime: "image/webp", width: 640, height: 360 },
        { id: 3, atMs: 140_000, mime: "image/webp", width: 640, height: 360 },
      ],
      // A summary of version 2: the people are tokens, so the names show as they are now (confirmed, proposed, or "Persona 4"
      // for the voice that nobody named and whose speaker is still a guess). The four sections hold the same text with names,
      // as the app writes them for the last stable release.
      summary: summary({
        version: 2,
        overview: "@{v1} cierra el plan del primer trimestre: el lanzamiento queda para el 15 de enero si los precios llegan a tiempo, y falta decidir quién presenta la demo.",
        topics: [
          { title: "Fecha de lanzamiento", startMs: 400, endMs: 46_000, points: [
            { text: "La fecha de lanzamiento era lo primero por confirmar del plan del trimestre.", kind: "point", sources: [1, 2], unsourced: false },
            { text: "El lanzamiento queda para el 15 de enero, si los precios están listos.", kind: "decision", sources: [3], unsourced: false },
          ] },
          { title: "Precios", startMs: 40_400, endMs: 86_000, points: [
            { text: "Los precios del plan anual siguen en revisión y sin ellos no se confirma la fecha.", kind: "blocker", sources: [3, 5], unsourced: false },
            { text: "@{v3} los revisa antes del diez y avisa al equipo.", kind: "point", sources: [5], unsourced: false },
          ] },
          { title: "Demo al cliente", startMs: 100_400, endMs: 166_000, points: [
            { text: "Sigue abierto quién presenta la demo; @{v1} lo deja para la próxima reunión.", kind: "question", sources: [6, 7], unsourced: false },
            { text: "@{v4} se ofrece a presentarla si hace falta.", kind: "point", sources: [9], unsourced: false },
          ] },
        ],
        decisions: [item("El lanzamiento queda para el 15 de enero, si los precios están listos.", [3])],
        questions: [item("Sigue abierto quién presenta la demo; Carlos Vega lo deja para la próxima reunión.", [6, 7])],
        keyPoints: [item("Carlos Vega cierra el plan del primer trimestre: el lanzamiento queda para el 15 de enero si los precios llegan a tiempo, y falta decidir quién presenta la demo.", [])],
        // Tasks are shared with the last stable release: names in the text and the owner, and the voice of the owner beside.
        tasks: [
          item("Revisar los precios y avisar al equipo", [5], { owner: "Pedro Ruiz", ownerVoice: "v3", due: "10 ene" }),
          item("Enviar el acta al equipo esta tarde", [8], { owner: "Yo", ownerVoice: "you" }),
          item("Presentar la demo al cliente", [9], { owner: "Persona 4", ownerVoice: "v4" }),
        ],
      }),
      tasks: [
        { text: "Revisar los precios y avisar al equipo", owner: "Pedro Ruiz", ownerVoice: "v3", due: "10 ene", done: false, sources: [5], unsourced: false },
        { text: "Enviar el acta al equipo esta tarde", owner: "Yo", ownerVoice: "you", due: null, done: true, sources: [8], unsourced: false },
        { text: "Presentar la demo al cliente", owner: "Persona 4", ownerVoice: "v4", due: null, done: false, sources: [9], unsourced: false },
      ],
    }),
    make(2, {
      title: "Meet 2026-11-30 11:30", titleAuto: true, suggested: { kind: "client", tags: ["precios", "soporte"], folder: { id: "f-clients", path: ["Clientes"], kind: "client" } }, suggestedTitle: "Revisión de precios del plan básico", startedAt: at(0, 11, 30), seconds: 25 * 60, folder: "f-launch", tags: ["producto"], people: ["Laura Méndez", "Pedro Ruiz"], app: "meet",
      segments: lines([
        ["v1", "El plan básico cuesta nueve dólares al mes y el anual tiene un descuento del veinte por ciento."],
        ["v2", "La competencia cobra más, pero ofrece soporte telefónico."],
        ["v1", "Podemos sumar soporte por chat sin subir el precio."],
      ]),
      summary: summary({
        decisions: [item("El plan anual lleva un descuento del veinte por ciento", [1])],
        keyPoints: [item("La competencia cobra más y ofrece soporte telefónico", [2]), item("Se suma soporte por chat sin subir el precio", [3])],
        tasks: [item("Enviar propuesta a Andes Logística", [], { due: "mañana", owner: "Laura" })],
      }),
      tasks: [{ text: "Enviar propuesta a Andes Logística", owner: "Laura", due: "mañana", done: false, sources: [], unsourced: true }],
    }),
    make(3, {
      title: "Auditoría de seguridad", startedAt: at(1, 16), seconds: 52 * 60, folder: "f-team", tags: ["equipo"], people: ["Marta Ríos", "Joaquín Paz"], app: "teams",
      segments: lines([
        ["v1", "La auditoría encontró dos problemas: contraseñas sin caducidad y un servicio expuesto."],
        ["v2", "El servicio expuesto se cierra esta semana; las contraseñas necesitan una política nueva."],
      ]),
      summary: summary({
        decisions: [item("Cerrar el servicio expuesto esta semana", [2])],
        keyPoints: [item("Dos hallazgos: contraseñas sin caducidad y un servicio expuesto", [1])],
      }),
    }),
    make(4, {
      title: "Cliente Andes Logística", kind: "client", startedAt: at(2, 9), seconds: 38 * 60, folder: "f-andes", tags: ["clientes"], people: ["Andrés Soto", "Laura Méndez"],
      segments: lines([
        ["v1", "Necesitamos que la entrega de los reportes sea semanal, no mensual."],
        ["v2", "Podemos automatizarlo; queda pendiente definir el formato."],
        ["you", "Les mando una propuesta con tres formatos posibles."],
      ]),
      voices: { names: { v1: "Andrés Soto", v2: "Laura Méndez" }, known: [], merged: {}, proposals: {} },
      // A summary by topic as this release writes it: who spoke in each topic and point comes from the lines they cite.
      summary: summary({
        version: 2,
        overview: "Andes Logística pasa sus reportes a semanales y @{v2} los automatiza; falta que el cliente elija el formato. Marta, su responsable de sistemas, no pudo venir.",
        absent: [{ name: "Marta", reason: "de vacaciones hasta el lunes", sources: [1] }],
        topics: [
          { title: "Entrega de reportes", startMs: 400, endMs: 26_000, people: ["@{v1}", "@{v2}"], points: [
            point("decision", "Los reportes pasan de mensuales a semanales.", [1], ["@{v1}"]),
            point("point", "@{v2} puede automatizar la entrega cada semana.", [2], ["@{v2}"]),
          ] },
          { title: "Formato", startMs: 20_400, endMs: 46_000, people: ["@{v2}", "@{you}"], points: [
            point("question", "Queda por definir el formato que prefiere el cliente.", [2], ["@{v2}"]),
            point("point", "Se le mandan tres formatos posibles para que elija.", [3], ["@{you}"]),
          ] },
        ],
        decisions: [item("Los reportes pasan de mensuales a semanales.", [1])],
        questions: [item("Queda por definir el formato que prefiere el cliente.", [2])],
        tasks: [item("Mandar propuesta con tres formatos", [3], { owner: "Tú", ownerVoice: "you", due: "viernes" })],
      }),
      tasks: [
        { text: "Mandar propuesta con tres formatos", owner: "Tú", ownerVoice: "you", due: "viernes", done: false, sources: [3], unsourced: false },
        { text: "Confirmar con sistemas la entrega automática", owner: null, due: null, done: false, sources: [2], unsourced: false },
      ],
    }),
    make(5, {
      title: "Entrevista de diseño", kind: "interview", favorite: true, startedAt: at(4, 12), seconds: 30 * 60, tags: ["equipo"], people: ["Sofía León"], app: "zoom", waiting: false,
      segments: [], summaryOnly: true,
      summary: summary({
        keyPoints: [item("Sofía tiene cinco años de experiencia en producto y busca un rol con más investigación", [], { unsourced: true })],
        decisions: [item("Pasa a la segunda ronda", [], { unsourced: true })],
      }),
    }),
    make(6, {
      title: "Jornada del equipo", suggested: { kind: "other", tags: ["equipo", "jornada"], folder: null }, startedAt: at(9, 15), seconds: 61 * 60, folder: "f-team", tags: ["equipo"], people: ["Marta Ríos", "Joaquín Paz", "Carlos Vega"], app: null,
      segments: lines([["v1", "Proponemos hacer la jornada fuera de la oficina, a mediados de febrero."], ["v2", "Prefiero un lugar con montaña y espacio para trabajar."]]),
      summary: summary({ decisions: [item("La jornada será a mediados de febrero, fuera de la oficina", [1])], keyPoints: [item("Se busca un lugar con montaña", [2])] }),
    }),
    make(7, {
      title: "Daily SOS · 15 dic", startedAt: at(1, 9, 30), seconds: 14 * 60, folder: "f-daily", kind: "daily", series: "daily sos", tags: ["sprint"], people: ["Carlos Vega", "Pedro Ruiz"], app: "teams",
      segments: lines([["v1", "Ayer cerré el endpoint de pagos."], ["v2", "Hoy reviso la migración de datos."]]),
      summary: summary({ keyPoints: [item("El endpoint de pagos está cerrado", [1]), item("La migración de datos se revisa hoy", [2])] }),
    }),
    make(8, {
      title: "Daily SOS · 16 dic", startedAt: at(0, 9, 30), seconds: 12 * 60, folder: "f-daily", kind: "daily", series: "daily sos", tags: ["sprint", "migración"], app: "teams",
      organized: { at: Math.floor(Date.now() / 1000), kind: "daily", tags: ["migración"], folder: "f-daily", created: [] },
      people: ["Jorge Luis Matta Hernandez", "Gonzalo", "Ricardo"],
      voices: { names: { v1: "Gonzalo", v2: "Jorge Luis Matta Hernandez", v3: "Ricardo" }, known: [], merged: {}, proposals: {} },
      segments: lines([
        ["v1", "Ayer habilité el control de salida en una tienda con red inestable y sin DHCP: antenas por USB con IP fija y repetidores."],
        ["v1", "La baja potencia la resolví con el PoE de las propias antenas. Lo que no funciona es que el POS no alcanza la API."],
        ["you", "Lo confirmo: las lecturas llegan a los servicios, pero ningún evento de esa tienda llegó a la base de datos ayer."],
        ["you", "La conexión RFID por base de datos ya funciona en la VM y empecé las pruebas UAT. Sigo con los logs de los microservicios."],
        ["v3", "La app ya revisa el stock en la web de Falabella antes de mostrar el QR. Espero el correo con los cambios para sacar la versión."],
        ["v2", "Llevé la antena y el POS a la demo en Hotel Marina Las Condes. El dispositivo del Demo Day apunta a producción; necesito un APK que apunte a UAT."],
        ["you", "Acordemos instrumentar ya todos los microservicios, junto con Pili. Y David hoy no está, tiene una entrevista con su hija."],
        ["v1", "Sara y Pili le mandan a Ricardo el correo con el detalle de los cambios."],
        ["you", "Falta ver si hoy nos reunimos con Pili para cerrar el sprint."],
      ]),
      // A daily as this release writes it: the box comes from the kinds of the points, then each person's updates.
      summary: summary({
        version: 2,
        overview: "La prueba de control de salida en tienda avanzó: las lecturas RFID ya llegan a los servicios, pero el POS no alcanza la API. Se acordó instrumentar ya todos los microservicios y mandar a @{v3} el detalle de cambios para la nueva versión de la app.",
        absent: [{ name: "David", reason: "en una entrevista con su hija", sources: [7] }],
        topics: [
          { title: "Control de salida en tienda", startMs: 400, endMs: 66_000, people: ["@{v1}", "@{you}"], points: [
            point("point", "La red de la tienda es inestable y no tiene DHCP: las antenas van por USB con IP fija y repetidores.", [1], ["@{v1}"]),
            point("blocker", "El POS no alcanza la API, aunque las lecturas RFID llegan a los servicios.", [2, 3], ["@{v1}", "@{you}"]),
          ] },
          { title: "Logs y pruebas UAT", startMs: 60_400, endMs: 126_000, people: ["@{you}"], points: [
            point("decision", "Instrumentar ya todos los microservicios, junto con Pili.", [4, 7], ["@{you}"]),
          ] },
          { title: "App y QR", startMs: 80_400, endMs: 146_000, people: ["@{v3}", "@{v1}"], points: [
            point("decision", "Sara y Pili mandan a @{v3} un correo con el detalle de los cambios.", [8], ["@{v1}"]),
            point("question", "Si hoy se reúnen con Pili para cerrar el sprint.", [9], ["@{you}"]),
          ] },
        ],
        byPerson: [
          { person: "@{v1}", items: [
            report("done", "Habilitó el control de salida en una tienda con red inestable y sin DHCP: antenas por USB con IP fija y repetidores.", [1], ["@{v1}"]),
            report("done", "Resolvió la baja potencia con el PoE de las propias antenas.", [2], ["@{v1}"]),
            // A blocker that two others answered, and the agreement that came of it (listed in Acuerdos).
            { ...report("blocker", "El POS no alcanza la API.", [2, 3], ["@{v1}", "@{you}"]), boxed: true as const,
              contributions: [
                { speaker: "@{you}", kind: "informs", text: "Las lecturas llegan a los servicios, pero ningún evento de esa tienda llegó a la base de datos.", sources: [3] },
                { speaker: "@{v2}", kind: "recommends", text: "Probar la API desde la red de la tienda con el POS de la demo.", sources: [6] },
              ],
              outcome: { kind: "agreed", text: "Instrumentar ya todos los microservicios para ver dónde se corta.", owner: "@{you}", sources: [7] } },
          ] },
          { person: "@{you}", items: [
            report("done", "La conexión RFID por base de datos funciona en la VM; empezó las pruebas UAT.", [4], ["@{you}"]),
            report("next", "Instrumentar y mejorar los logs de los microservicios.", [4], ["@{you}"]),
          ] },
          { person: "@{v3}", items: [
            report("done", "La app revisa el stock en la web de Falabella antes de mostrar el QR.", [5], ["@{v3}"]),
            report("waiting", "El correo con los cambios para sacar la nueva versión.", [5], ["@{v3}"]),
          ] },
          { person: "@{v2}", items: [
            report("done", "Llevó la antena y el POS a la demo en Hotel Marina Las Condes.", [6], ["@{v2}"]),
            report("asks", "Un APK que apunte a UAT: el dispositivo del Demo Day apunta a producción.", [6], ["@{v2}"]),
          ] },
        ],
        // Problems of the work that nobody raised as their own: one that three people answered and nobody owns yet, and a debate
        // that stayed open.
        team: [
          { ...point("blocker", "Las tiendas no tienen DHCP: cada antena se configura a mano con IP fija.", [1], ["@{v1}"]), author: null,
            contributions: [
              { speaker: "@{v1}", kind: "informs", text: "Hoy usó antenas por USB con IP fija y repetidores.", sources: [1] },
              { speaker: "@{you}", kind: "proposes", text: "Dejar escrita la configuración para la próxima tienda.", sources: [4] },
              { speaker: "@{v3}", kind: "helps", text: "Puede sumar los pasos de la app al mismo documento.", sources: [5] },
            ],
            outcome: { kind: "agreed", text: "Preparar una guía de configuración de antenas para las tiendas.", owner: null, sources: [1, 4] } },
          { ...point("question", "Si el sprint se cierra hoy con Pili.", [9], ["@{you}"]), author: null,
            contributions: [
              { speaker: "@{v3}", kind: "objects", text: "Faltan los cambios de la app para cerrarlo.", sources: [5] },
              { speaker: "@{you}", kind: "proposes", text: "Reunirse con Pili igual y cerrar lo que esté listo.", sources: [9] },
            ],
            outcome: { kind: "open", text: "Se decide mañana en la daily.", sources: [9] } },
        ],
        tasks: [item("Compartir en la demo el APK que apunta a UAT", [6], { owner: "Ricardo", ownerVoice: "v3" })],
      }),
      tasks: [
        { text: "Validar en tienda el mismo proceso que intentaron hoy", owner: null, due: null, done: false, sources: [2, 3], unsourced: false },
        { text: "Seguir con la limpieza de logs de los microservicios", owner: "Tú", ownerVoice: "you", due: null, done: false, sources: [4], unsourced: false },
        { text: "Compartir en la demo el APK que apunta a UAT", owner: "Ricardo", ownerVoice: "v3", due: null, done: false, sources: [6], unsourced: false },
      ],
    }),
  ];
}

/** The voices that the sample device knows. The preview shares the list with the settings window. */
export const sampleKnownVoices: { id: string; name: string }[] = ["Laura Méndez", "Carlos Vega", "Pedro Ruiz", "Marta Ríos"].map((name, at) => ({ id: `${at + 1}`.padStart(16, "0"), name }));

let nextKnownId = sampleKnownVoices.length;
const previewKnown = (name: string) => sampleKnownVoices.find(voice => fold(voice.name) === fold(name));

const pictures = new Map<number, string>();

/** A sample slide as an address that the preview can load. The app never calls this: it loads pictures from the vault. */
export function previewPicture(id: number): string {
  let url = pictures.get(id);
  if (!url) {
    const canvas = document.createElement("canvas");
    canvas.width = 640;
    canvas.height = 360;
    const context = canvas.getContext("2d")!;
    context.fillStyle = "#fbfaf7";
    context.fillRect(0, 0, 640, 360);
    context.fillStyle = "#24303a";
    context.font = "700 34px sans-serif";
    context.fillText(id === 1 ? "Plan del primer trimestre" : id === 2 ? "Precios y licencias" : "Siguientes pasos", 36, 78);
    context.font = "22px sans-serif";
    const bullets = id === 1 ? ["Lanzamiento el 15 de enero", "Precios por revisar", "Guion de soporte"] : id === 2 ? ["Plan básico: 9 USD", "Plan anual: -20 %", "Soporte por chat"] : ["Demo al cliente", "Acta al equipo", "Revisión de precios"];
    bullets.forEach((line, at) => context.fillText(`• ${line}`, 52, 150 + at * 46));
    context.fillStyle = "#c8643c";
    context.fillRect(36, 96, 120, 4);
    url = canvas.toDataURL("image/png");
    pictures.set(id, url);
  }
  return url;
}

export const sampleFolders: MeetingFolder[] = [
  { id: "f-launch", name: "Lanzamiento Q1", parent: null },
  { id: "f-clients", name: "Clientes", parent: null },
  { id: "f-andes", name: "Andes Logística", parent: "f-clients" },
  { id: "f-team", name: "Equipo", parent: null },
  { id: "f-rituals", name: "Rituales sprint", parent: null, auto: true },
  { id: "f-daily", name: "Daily", parent: "f-rituals", types: ["daily"], auto: true },
];

const fold = (text: string) => text.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase();

type Place = [kind: SearchHit["kind"], text: string, segment: number | null];

/** What the browser preview keeps in memory for the library: the changes last until the page reloads, as in the app until it quits. */
export class PreviewLibrary {
  meetings = sampleMeetings(Math.floor(Date.now() / 1000));
  folders: MeetingFolder[] = [...sampleFolders];
  /** Selected identities are private to each document, just like the vault's voice assignments. */
  private assigned = new WeakMap<MeetingDocument, Map<string, string>>();

  private item({ id, title, favorite, cover, startedAt, seconds, app, folder, tags, people, waiting, unnamed, tasks, suggestedTitle, titleAuto, kind, series, suggested, organized }: MeetingDocument): MeetingItem {
    return { id, title, favorite, cover, startedAt, seconds, app, folder, tags, people, waiting, unnamed, tasks, suggestedTitle, titleAuto, kind, series, suggested, organized };
  }

  /** A folder and the folders under it. */
  private within(folder: string): Set<string> {
    const ids = new Set([folder]);
    for (let grew = true; grew;) {
      grew = false;
      for (const known of this.folders) {
        if (known.parent && ids.has(known.parent) && !ids.has(known.id)) {
          ids.add(known.id);
          grew = true;
        }
      }
    }
    return ids;
  }

  private matching(filter: MeetingFilter): MeetingDocument[] {
    const folders = filter.folder ? this.within(filter.folder) : undefined;
    return this.meetings
      .filter(m => (!folders || (m.folder !== null && folders.has(m.folder))) && (!filter.tag || m.tags.includes(filter.tag)) && (!filter.person || m.people.includes(filter.person))
        && (!filter.from || m.startedAt >= filter.from) && (!filter.to || m.startedAt <= filter.to))
      .sort((a, b) => b.startedAt - a.startedAt);
  }

  list(filter: MeetingFilter = {}): MeetingLibrary {
    const tags = [...new Set(this.meetings.flatMap(m => m.tags))].sort();
    return { meetings: this.matching(filter).map(m => this.item(m)), folders: this.folders.map(f => ({ ...f })), tags };
  }

  get(id: string): MeetingDocument {
    const found = this.meetings.find(m => m.id === id);
    if (!found) throw "meetingNotFound";
    return structuredClone(found);
  }

  update(id: string, change: MeetingChange): void {
    const m = this.meetings.find(known => known.id === id);
    if (!m) throw "meetingNotFound";
    if (change.expectedNotes !== undefined && change.expectedNotes !== m.notes && change.notes !== m.notes) throw "meetingNotesConflict";
    if (change.cover !== undefined) m.cover = change.cover;
    if (change.favorite !== undefined) m.favorite = change.favorite;
    if (change.title !== undefined) {
      m.title = change.title;
      m.titleAuto = false;
      m.suggestedTitle = null;
    }
    if (change.folder !== undefined) {
      if (change.folder !== "" && !this.folders.some(f => f.id === change.folder)) throw "meetingNotFound";
      m.folder = change.folder || null;
      if (m.suggested) m.suggested = { ...m.suggested, folder: null };
    }
    if (change.kind !== undefined) {
      m.kind = change.kind;
      if (m.suggested) m.suggested = { ...m.suggested, kind: null };
    }
    if (change.tags) {
      m.tags = change.tags;
      if (m.suggested) m.suggested = { ...m.suggested, tags: m.suggested.tags.filter(tag => !change.tags!.includes(tag)) };
    }
    if (change.people) m.people = change.people;
    if (change.notes !== undefined) m.notes = change.notes;
    if (change.mark) {
      const { segment, marked } = change.mark;
      m.marked = m.marked.filter(known => known !== segment);
      if (marked) m.marked.push(segment);
    }
    if (change.tasks) {
      m.tasks = change.tasks;
      m.edited = true;
    }
    if (change.summaryDoc !== undefined) {
      m.summaryDoc = change.summaryDoc || null;
      m.edited = m.edited || !!change.summaryDoc;
    }
    if (change.lossesSeen !== undefined) m.lossesSeen = change.lossesSeen;
    if (change.resetSummary) {
      m.summaryDoc = null;
      m.edited = false;
      m.tasks = (m.summary?.tasks ?? []).map(t => ({ text: t.text, owner: t.owner, due: t.due, done: false, sources: t.sources, unsourced: t.unsourced }));
    }
  }

  /** A pass of the summary: it ends a few seconds later with the summary marked as new. */
  regenerate(id: string): void {
    const m = this.meetings.find(known => known.id === id);
    if (!m?.summary) throw "meetingNotFound";
    window.setTimeout(() => { if (m.summary) m.summary.updatedAt += 1; }, 5000);
  }

  delete(id: string): void {
    if (!this.meetings.some(m => m.id === id)) throw "meetingNotFound";
    this.meetings = this.meetings.filter(m => m.id !== id);
  }

  /** The person named a voice. A name that another voice has makes the two one: the lines of the second become the first's. */
  name(id: string, voice: string, name: string): MeetingVoices {
    const clean = name.trim().replace(/\s+/g, " ");
    if (!clean || /\p{Cc}/u.test(name) || [...clean].length > 60) throw "badRequest";
    const result = this.identify(id, voice, clean);
    if (!previewKnown(clean)) sampleKnownVoices.push({ id: (++nextKnownId).toString(16).padStart(16, "0"), name: clean });
    return result;
  }

  assign(id: string, voice: string, target: MeetingSpeakerTarget): MeetingVoices {
    if (target.kind === "self") return this.identify(id, voice, null);
    if (target.kind !== "known" || !/^[0-9a-f]{16}$/.test(target.id)) throw "badRequest";
    const saved = sampleKnownVoices.find(known => known.id === target.id);
    if (!saved) throw "meetingNotFound";
    return this.identify(id, voice, saved.name, saved.id);
  }

  /** A null name folds the voice into the microphone channel without creating a named person. */
  private identify(id: string, voice: string, name: string | null, selected?: string): MeetingVoices {
    const m = this.meetings.find(known => known.id === id);
    if (!m) throw "meetingNotFound";
    if (!/^v\d+$/.test(voice)) throw "meetingNotFound";
    const { merged, names, known: automatic } = m.voices;
    voice = merged[voice] ?? voice;
    if (voice === "you") throw "meetingNotFound";
    const previous = names[voice];
    const assigned = this.assigned.get(m) ?? new Map<string, string>();
    this.assigned.set(m, assigned);
    let target = "you";
    if (name !== null) {
      // Two saved people may share a name. Only a matching id can join them in that case.
      const unique = !selected || !sampleKnownVoices.some(saved => saved.id !== selected && fold(saved.name) === fold(name));
      const matches = Object.keys(names).filter(other => {
        if (other === voice || automatic.includes(other)) return false;
        if (selected && assigned.has(other)) return assigned.get(other) === selected && fold(names[other]) === fold(name);
        return unique && fold(names[other]) === fold(name);
      });
      target = matches.length === 1 ? matches[0] : voice;
      if (selected) assigned.set(target, selected);
      else if (target === voice && previous && fold(previous) !== fold(name)) assigned.delete(target);
      if (selected || target === voice) names[target] = name;
    }
    if (target !== voice) {
      merged[voice] = target;
      for (const from of Object.keys(merged)) if (merged[from] === voice) merged[from] = target;
      for (const line of m.segments) if (line.speaker === voice) line.speaker = target;
      assigned.delete(voice);
      delete names[voice];
    }
    m.voices.known = m.voices.known.filter(known => known !== target && known !== voice);
    delete m.voices.proposals[voice];
    delete m.voices.proposals[target];
    if (previous && !Object.values(names).includes(previous)) m.people = m.people.filter(person => person !== previous);
    if (name !== null && !m.people.some(known => fold(known) === fold(name))) m.people = [...m.people, names[target]];
    this.unnamed(m);
    return structuredClone(m.voices);
  }

  /** "No": the proposal for a voice goes. */
  reject(id: string, voice: string): MeetingVoices {
    const m = this.meetings.find(known => known.id === id);
    if (!m) throw "meetingNotFound";
    delete m.voices.proposals[voice];
    return structuredClone(m.voices);
  }

  /** The voices with something to say and no name. */
  private unnamed(m: MeetingDocument): void {
    const said = new Map<string, number>();
    for (const line of m.segments) if (line.speaker && line.speaker !== "you") said.set(line.speaker, (said.get(line.speaker) ?? 0) + 1);
    m.unnamed = [...said].filter(([voice, count]) => count >= 3 && !m.voices.names[voice]).length;
    m.waiting = m.unnamed > 0;
  }

  keepOnlySummary(id: string): void {
    const m = this.meetings.find(known => known.id === id);
    if (!m) throw "meetingNotFound";
    m.segments = [];
    m.pictures = [];
    m.summaryOnly = true;
    m.waiting = false;
  }

  saveFolders(folders: MeetingFolder[]): void {
    this.folders = folders.map(f => ({ ...f }));
    const known = new Set(this.folders.map(f => f.id));
    for (const m of this.meetings) if (m.folder && !known.has(m.folder)) m.folder = null;
  }

  /** Words, and a few related words when the preview pretends to know meanings. */
  search(query: string, filter: MeetingFilter, meaning: boolean): SearchAnswer {
    const related: Record<string, string[]> = { lanzamos: ["lanzamiento"], cuando: ["fecha", "enero"], dinero: ["precios", "cuesta"], seguridad: ["auditoria"] };
    const words = fold(query).split(/[^a-z0-9]+/).filter(word => word.length > 2);
    const wanted = meaning ? words.flatMap(word => [word, ...(related[word] ?? [])]) : words;
    const hits: SearchHit[] = [];
    for (const m of this.matching(filter)) {
      const summary = [...(m.summary?.decisions ?? []), ...(m.summary?.keyPoints ?? [])].map(i => i.text).join(" ");
      const places: Place[] = [["title", m.title, null], ["summary", summary, null], ["notes", m.notes, null], ...m.segments.map((s): Place => ["transcript", s.text, s.id])];
      const found = places.find(([, text]) => wanted.some(word => fold(text).includes(word)));
      if (found) hits.push({ item: this.item(m), kind: found[0], snippet: found[1].slice(0, 160), segment: found[2], meaning: meaning && !words.some(word => fold(found[1]).includes(word)) });
    }
    return { hits, meaning, pending: 0 };
  }
}
