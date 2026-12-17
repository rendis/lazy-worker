import type { Language, Message } from "../i18n/messages";
import type { ToolId } from "./modules";
import { formatDay } from "../ui/time";
import { textLink } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { desktop } from "../bridge/desktop";
import { h, icon } from "../ui/dom";
import { isNews, runningBeta } from "./versions";

// The changes of each release, newest first. A release adds its entry here.
// Settings opens the one of the running version, with a link to every version on GitHub, and the panel shows the new
// ones once after an update.

type Change = { en: string; es: string; /** The tool a change adds. Its entry links to that tool. */ tool?: ToolId };
export type Release = { version: string; date: string; changes: readonly Change[] };

export const releases: readonly Release[] = [
  {
    version: "1.0.0",
    date: "2026-12-16",
    changes: [
      { en: "Quick launcher: press Option+Space (or your own shortcut in Settings › General) from anywhere — even with the panel closed — to search and run remote apps on your paired Macs, AI apps, tools, providers, and saved actions directly. Inline actions appear on each row, and typing verbs like open, quit, copy, or turn off highlights the matching action.",
        es: "Buscador rápido: pulsa Opción+Espacio (o tu propio atajo en Ajustes › General) desde cualquier lugar, incluso con el panel cerrado, para buscar y ejecutar directamente apps remotas en tus Macs emparejados, apps de IA, herramientas, proveedores y acciones. Cada fila muestra sus acciones en línea, y escribir verbos como abrir, cerrar, copiar o apagar resalta la acción correspondiente." },
      { en: "Devices update themselves: with Update automatically on (Settings › About, on by default), Lazy Worker installs a new version once nobody is using the device, never during a meeting, a file transfer or a shell, and devices that control it see a one-minute notice. Update all in Devices updates every device you control that runs an older version, with each one's progress.",
        es: "Los dispositivos se actualizan solos: con Actualizar automáticamente encendido (Ajustes › Acerca de, encendido de serie), Lazy Worker instala una versión nueva cuando nadie usa el dispositivo, nunca durante una reunión, una transferencia de archivos o un shell, y los dispositivos que lo controlan ven un aviso un minuto antes. Actualizar todos en Dispositivos actualiza cada dispositivo que controlas con una versión anterior, con el avance de cada uno." },
      { en: "Each device you control shows its Lazy Worker version beside its state, in amber with an Update link when it is older than this one, and the last version it reported while it is offline. The list only shows an amber dot.",
        es: "Cada dispositivo que controlas muestra su versión de Lazy Worker junto a su estado, en ámbar con un enlace Actualizar cuando es anterior a esta, y la última versión que informó mientras no tiene conexión. La lista solo muestra un punto ámbar." },
      { en: "A summary starts with what matters and a count of agreements, blockers, open questions and tasks, then goes by topic, with who spoke in each one beside its title and agreements, blockers and open questions marked inside it. A daily goes by person instead: what each one did, does next, is blocked by, waits for and asks, with the agreements and blockers of the meeting on top. Both say who was missing when someone says so. Points name people by their first name, a name you confirm or correct changes everywhere, sources are small numbered circles, and tasks say who does them.",
        es: "Un resumen empieza con lo importante y un recuento de acuerdos, bloqueos, puntos por definir y tareas, y sigue por temas, con quién habló en cada uno junto a su título y los acuerdos, bloqueos y puntos por definir marcados dentro. Una daily va por persona: qué hizo cada una, qué sigue, qué la bloquea, qué espera y qué pide, con los acuerdos y bloqueos de la reunión arriba. Ambos dicen quién faltó cuando alguien lo menciona. Los puntos nombran a las personas por su nombre de pila, un nombre que confirmas o corriges cambia en todas partes, las fuentes son pequeños círculos numerados, y las tareas dicen quién las hace." },
      { en: "Meetings organize themselves: each one gets a type, tags and a folder when it ends, and a card says where it went with Undo. Reorganize proposes a new order from base criteria you can edit and restore, plus instructions for that time, and changes nothing when the library is already organized; you review it before it applies. Turn it off in Meetings settings.",
        es: "Las reuniones se organizan solas: cada una recibe un tipo, etiquetas y una carpeta al terminar, y una tarjeta dice dónde quedó, con Deshacer. Reorganizar propone un orden nuevo según un criterio base que puedes editar y restaurar, más instrucciones para esa vez, y no cambia nada si ya está ordenado; lo revisas antes de aplicarlo. Se apaga en los ajustes de Reuniones." },
      { en: "Reorganize first gives a type and tags to meetings that have none, so even a single meeting gets its folder, and you see and can skip them in the proposal. Its base criteria stay folded until you press Edit. A copied or exported summary warns about missing audio only for a real loss, and names you as the document does.",
        es: "Reorganizar primero da tipo y etiquetas a las reuniones que no los tienen, así que incluso una sola reunión recibe su carpeta, y los ves y puedes omitir en la propuesta. Su criterio base queda plegado hasta que pulsas Editar. Un resumen copiado o exportado avisa del audio que falta solo por una pérdida real, y te nombra como el documento." },
      { en: "A Teams meeting takes the name of its window, and a meeting that repeats, such as a daily, is named with its date.",
        es: "Una reunión de Teams toma el nombre de su ventana, y una reunión que se repite, como una daily, lleva su fecha en el nombre." },
      { en: "Regenerate and Process again open one window: tick what is done again (summary, type, tags and folder, title proposal), choose the model and effort for this time only, and see about what it uses in plain words; your settings stay as they are. While it works you see its real steps, Sent, Thinking, Writing, Classifying and Done, in the document and after a meeting ends. A meeting shows what each task cost under Usage, by provider and model.",
        es: "Regenerar y Procesar de nuevo abren una ventana: marcas qué se rehace (resumen, tipo, etiquetas y carpeta, propuesta de título), eliges el modelo y el esfuerzo solo para esa vez y ves más o menos cuánto usa, en palabras simples; tus ajustes no cambian. Mientras trabaja ves sus pasos reales, Enviado, Pensando, Escribiendo, Clasificando y Listo, en el documento y al terminar una reunión. Una reunión muestra en Consumo lo que costó cada tarea, por proveedor y modelo." },
      { en: "Each part of a summary folds under its heading and stays folded the next time. A point shows who answered it and how (recommends, helps, proposes, objects, informs) and what came of it: agreed, with who does it or Assign to make it a task, or still open. A daily lists each agreement once, with everyone who brought it there, and its points that nobody owns under Shared. The participants of a meeting include you, and the suggested model shows its effort.",
        es: "Cada parte de un resumen se contrae bajo su título y sigue así la próxima vez. Un punto muestra quién le respondió y cómo (recomienda, ayuda, propone, objeta, informa) y qué quedó: acordado, con quién lo hace o Asignar para volverlo tarea, o por definir. Una daily lista cada acuerdo una sola vez, con todos los que llegaron a él, y sus puntos sin dueño bajo De todos. Los participantes de una reunión te incluyen, y el modelo sugerido muestra su esfuerzo." },
      { en: "The live text is polished once when the meeting ends, which spends far less of your plan. Live correction is a switch, in settings and in the floating panel.",
        es: "El texto en vivo se pule una vez al terminar la reunión, lo que gasta mucho menos de tu plan. La corrección en vivo es un interruptor, en los ajustes y en el panel flotante." },
      { en: "Meetings writes the transcript in three layers: quick grey text as people speak, a more accurate final text every 10–28 seconds that replaces it in place, and a full re-transcription when the meeting ends. The meeting's audio is deleted once it is processed.",
        es: "Reuniones escribe la transcripción en tres capas: texto gris rápido mientras la gente habla, un texto final más preciso cada 10–28 segundos que lo reemplaza en su lugar, y una transcripción completa al terminar la reunión. El audio de la reunión se elimina una vez procesada." },
      { en: "The floating panel has one tidy top bar and three sizes you pick directly, its own transparency, notes, and the speech model, which you can change while recording without losing audio. Each line says which model wrote it.",
        es: "El panel flotante tiene una sola barra arriba, ordenada, y tres tamaños que eliges directamente, su propia transparencia, notas y el modelo de voz, que puedes cambiar mientras grabas sin perder audio. Cada línea dice qué modelo la escribió." },
      { en: "The summary button says when it is queued, working, up to date or why it failed, and live correction says whether it is running or why it is off. Record says Preparing… from the click.",
        es: "El botón de resumen dice cuándo está en cola, trabajando, al día o por qué falló, y la corrección en vivo dice si está trabajando o por qué está apagada. Grabar dice Preparando… desde el clic." },
      { en: "A new voice gets its own label sooner, and suggested names appear during the meeting, also in the floating panel.",
        es: "Una voz nueva recibe su propia etiqueta antes, y los nombres sugeridos aparecen durante la reunión, también en el panel flotante." },
      { en: "Missing audio is marked where it happened in the transcript; the warning on top shows only for a real loss and can be closed. The end of a call no longer counts as a loss.",
        es: "El audio que falta se marca donde ocurrió en la transcripción; el aviso de arriba sale solo por una pérdida real y se puede cerrar. El final de una llamada ya no cuenta como pérdida." },
      { en: "Participants replaces Voices, Tasks replaces Next steps, Delete the transcript replaces Keep only the summary, and the cover is gone. The language stays fixed while you record.",
        es: "Participantes reemplaza a Voces, Tareas reemplaza a Próximos pasos, Eliminar la transcripción reemplaza a Quedarse solo con el resumen, y ya no hay portada. El idioma queda fijo mientras grabas." },
      { en: "An application used from another device no longer closes when its count clears, gives way when someone uses that device, closes after a long while unused and says why, and its Dock icon shows the application and the device.",
        es: "Una aplicación usada desde otro dispositivo ya no se cierra cuando su número se vacía, cede el paso cuando alguien usa ese dispositivo, se cierra tras un buen rato sin uso y dice por qué, y su icono del Dock muestra la aplicación y el dispositivo." },
      { en: "Open my apps shows one card per provider that folds into one line with its App and Code buttons; an open App is marked and waits. AI apps has a new icon.",
        es: "Abrir mis apps muestra una tarjeta por proveedor que se pliega en una línea con sus botones App y Code; una App abierta queda marcada y en espera. Apps de IA tiene un icono nuevo." },
      { en: "Use one application of a device you control in a window of its own here: see it, click and type in it. Use here is in the Applications tab of the device, the bolt marks it for Quick start, and Prioritize smoothness pauses AirDrop while you use it. The other device allows Use applications first.",
        es: "Usa una aplicación de un dispositivo que controlas en una ventana propia aquí: la ves, haces clic y escribes en ella. Usar aquí está en la pestaña Aplicaciones del dispositivo, el rayo la marca para Inicio rápido y Priorizar fluidez pausa AirDrop mientras la usas. El otro dispositivo permite antes Usar aplicaciones." },
      { en: "The Applications tab of a device lists every application with a search, and a pin keeps the ones you choose at the top. A row shows the count that the application's icon shows there, such as unread messages, and so does the Dock icon of its window here, which you can now minimize.",
        es: "La pestaña Aplicaciones de un dispositivo muestra todas las aplicaciones con un buscador, y un pin deja arriba las que elijas. Una fila muestra el número que el icono de la aplicación muestra allí, como los mensajes sin leer, y también el icono en el Dock de su ventana aquí, que ahora puedes minimizar." },
      { en: "Claude and Codex of a device you control open there as Open of Open my apps does, with the internet of the device chosen there, whether you use them in a window here or open them there. Their row says so, and says when one was already open, which keeps the connection it was opened with. Quit there, in the More menu of an open application, closes it on that device.",
        es: "Claude y Codex de un dispositivo que controlas se abren allí como Abrir en Abrir mis apps, con el internet del dispositivo elegido allí, tanto si los usas en una ventana aquí como si los abres allí. Su fila lo dice, y avisa cuando uno ya estaba abierto, que sigue con la conexión con la que se abrió. Cerrar allí, en el menú Más de una aplicación abierta, la cierra en ese dispositivo." },
      { en: "The search (⌘K) now finds every setting, tab and action of the app by its name, takes you to it and lights it.",
        es: "El buscador (⌘K) ahora encuentra cada ajuste, pestaña y acción de la app por su nombre, te lleva a ella y la resalta." },
      { en: "An application that does not let its window be moved, as a browser sometimes does, now works too: it is shown where it is on the other device. A terminal says in its row that it needs Shell turned on at that device, and where.",
        es: "Una aplicación que no deja mover su ventana, como a veces un navegador, ahora también funciona: se muestra donde está en el otro dispositivo. Una terminal dice en su fila que necesita Shell encendido en ese dispositivo, y dónde." },
      { en: "Using an application that had no window on screen no longer shows another application: it is asked for a window first. The window here opens centered and whole on the screen.",
        es: "Usar una aplicación que no tenía ventana en pantalla ya no muestra otra aplicación: primero se le pide una ventana. La ventana aquí se abre centrada y entera en la pantalla." },
      { en: "Open, Screen and Terminal say Opening… while they work, so a press never looks ignored.",
        es: "Abrir, Pantalla y Terminal dicen Abriendo… mientras trabajan, así una pulsación nunca parece ignorada." },
      { en: "A Guide, from the play button beside the bell, shows each tool moving, what it can do and its first steps. A guided tour walks through it the first time, and you can take it again from there.",
        es: "Una Guía, desde el botón de reproducir junto a la campana, muestra cada herramienta en movimiento, lo que puede hacer y sus primeros pasos. Una visita guiada la recorre la primera vez, y puedes repetirla desde ahí." },
      { en: "Home lists your first steps and checks each one as you do it: see what each tool does, choose who writes your summaries, record, mark Quick start, allow Accessibility and pair a device.",
        es: "Inicio muestra tus primeros pasos y marca cada uno cuando lo haces: ver qué hace cada herramienta, elegir quién escribe tus resúmenes, grabar, marcar Inicio rápido, permitir Accesibilidad y emparejar un dispositivo." },
      { en: "A shell opened from another device always ends when that device goes, even if it was printing at that moment.",
        es: "Un shell abierto desde otro dispositivo siempre termina cuando ese dispositivo se va, aunque estuviera escribiendo en ese momento." },
      { en: "New clips for Meetings and Devices, and clearer words for what Keep awake, Appear active, AI apps and Devices do.",
        es: "Nuevos clips de Reuniones y Dispositivos, y palabras más claras para lo que hacen Mantener despierto, Parecer activo, Apps de IA y Dispositivos." },
      { en: "With ChatGPT or Copilot you choose the model that writes your summaries and how much it thinks, right after you sign in and whenever you want. Copilot lists what each model costs, the cheapest first.",
        es: "Con ChatGPT o Copilot eliges el modelo que escribe tus resúmenes y cuánto piensa, justo al iniciar sesión y cuando quieras. Copilot muestra lo que cuesta cada modelo, del más barato al más caro." },
      { en: "Meetings shows how much of your ChatGPT or Copilot plan is left and when it renews, beside Detect meetings, and you decide what happens when it runs low: nothing, a warning, or stop using it.",
        es: "Reuniones muestra cuánto queda de tu plan de ChatGPT o Copilot y cuándo se renueva, junto a Detectar reuniones, y tú decides qué pasa cuando queda poco: nada, un aviso o dejar de usarlo." },
      { en: "The settings of Meetings are tabs (General, Voice, Meeting, Summaries, Privacy) that use the whole window, as Settings does, in place of one long list.",
        es: "Los ajustes de Reuniones son pestañas (General, Voz, Reunión, Resúmenes, Privacidad) que usan toda la ventana, como Ajustes, en lugar de una lista larga." },
      { en: "Every tool shows its switch and Quick start the same way, with words: what it turns on, whether it is on and for how long. Meetings, Activity and AI apps all use it.",
        es: "Todas las herramientas muestran su interruptor e Inicio rápido igual y con palabras: qué encienden, si están encendidas y desde cuándo. Reuniones, Actividad y Apps de IA lo usan." },
      { en: "Detect meetings stays as you leave it: on stays on when Lazy Worker opens again, so it no longer needs Quick start.",
        es: "Detectar reuniones se queda como lo dejas: si está encendido, sigue encendido al abrir Lazy Worker, así que ya no necesita Inicio rápido." },
      { en: "Each meeting in the list has a More button with Delete and its other actions, and a meeting has a clear way back to the list.",
        es: "Cada reunión de la lista tiene un botón Más con Eliminar y sus otras acciones, y una reunión tiene una forma clara de volver a la lista." },
      { en: "A meeting keeps its actions beside its title: the star and one menu with copy, export and delete. Its privacy is a property, and Transcript beside sits with the tabs.",
        es: "Una reunión tiene sus acciones junto al título: la estrella y un menú con copiar, exportar y eliminar. Su privacidad es una propiedad, y Transcripción al lado va con las pestañas." },
      { en: "Meetings prepares itself: what it needs to record downloads by itself, and one table says what it does and with what. Only two things wait for you: who writes the summaries, and the shared slides. Its models sit under Advanced mode.",
        es: "Reuniones se prepara sola: lo que necesita para grabar se descarga solo, y una tabla dice qué hace y con qué. Solo dos cosas te esperan: quién escribe los resúmenes y las diapositivas compartidas. Sus modelos quedan en Modo avanzado." },
      { en: "Record starts at once when one call is in progress; otherwise a small window asks what to record. Meetings always shows whether it is ready.",
        es: "Grabar empieza al instante cuando hay una llamada en curso; si no, una ventana pequeña pregunta qué grabar. Reuniones siempre muestra si está lista." },
      { en: "A download of Meetings tries again by itself when it fails, and it can be paused, resumed or canceled wherever it shows.",
        es: "Una descarga de Reuniones se reintenta sola cuando falla, y se puede pausar, reanudar o cancelar donde aparezca." },
      { en: "A link from a notice or the bell lights what it leads to, so you see where to look.",
        es: "Un enlace de un aviso o de la campana ilumina aquello a lo que lleva, para que veas dónde mirar." },
      { en: "Turning on Detect meetings during a call now asks about that call.",
        es: "Encender Detectar reuniones durante una llamada ahora pregunta por esa llamada." },
      { en: "Transparency reaches the whole window, not only the sidebar.",
        es: "La transparencia llega a toda la ventana, no solo a la barra lateral." },
      { en: "Unlock your meetings right from Home, without going to Meetings.",
        es: "Desbloquea tus reuniones directamente desde Inicio, sin ir a Reuniones." },
      { en: "Summaries can be written with your GitHub Copilot plan: sign in with a code, as with ChatGPT.",
        es: "Los resúmenes se pueden escribir con tu plan de GitHub Copilot: inicia sesión con un código, como con ChatGPT." },
      { en: "ChatGPT lists all the models of your plan again, renews an expired session by itself, and turns off while you are signed out.",
        es: "ChatGPT vuelve a listar todos los modelos de tu plan, renueva sola una sesión caducada y se desactiva mientras no hay sesión." },
      { en: "Home moves devices up when you have fewer tasks. The sidebar shows how many devices are online, even when collapsed.",
        es: "Inicio muestra los dispositivos más arriba cuando hay pocos pendientes. La barra lateral indica cuántos están en línea, incluso al contraerla." },
      { en: "Awake has a new pulse icon. In Spanish, the section is now called Actividad.",
        es: "Despierto ahora se llama Actividad y tiene un icono de pulso para distinguirlo del modo claro." },
      { en: "Recent activity in AI apps lists each service once. Open a service or the full history to see request counts and results.",
        es: "Actividad reciente en Apps de IA muestra cada servicio una sola vez. Abre un servicio o el historial completo para consultar las solicitudes y sus resultados." },
      { en: "Live updates keep your place while you read. Shortcuts are easier to spot, and you can select an online device to review what you share with it.",
        es: "Las actualizaciones conservan tu posición mientras lees. Los accesos directos se distinguen mejor y puedes seleccionar un dispositivo en línea para revisar qué compartes con él." },
      { en: "Home now shows active tools, today’s meetings, tasks and online devices at a glance. Finish a task or open its meeting right there.",
        es: "Inicio muestra las herramientas activas, las reuniones de hoy, los pendientes y los dispositivos en línea. Puedes completar una tarea o abrir su reunión desde ahí." },
      { en: "On wider screens, see device details beside the list and check shared AI services alongside recent activity. Smaller windows adapt as you resize them.",
        es: "En pantallas amplias, revisa cada dispositivo junto a la lista y los servicios de IA junto a su actividad reciente. La distribución se adapta al tamaño de la ventana." },
      { en: "The new sidebar keeps your favorite meetings close. Find follow-ups in Meetings and switch between the summary, notes and transcript.",
        es: "La nueva barra lateral deja a mano tus reuniones favoritas. En Reuniones puedes revisar pendientes y pasar del resumen a las notas y la transcripción." },
      { en: "Pick Whisper or Cohere Nano for local transcription. Search saved voices, name participants and merge duplicate voices directly in a meeting.",
        es: "Elige Whisper o Cohere Nano para transcribir en tu equipo. Busca voces guardadas, asigna nombres y une voces duplicadas en la misma reunión.",
        tool: "meetings" },
      { en: "Try the floating panel before recording. Adjust its transparency and text size, highlight notes and see the transcript and summary together.",
        es: "Prueba el panel flotante antes de grabar. Ajusta la transparencia y el tamaño del texto, resalta notas y consulta la transcripción y el resumen a la vez.",
        tool: "meetings" },
      { en: "The first release of Lazy Worker: a toolbox in the menu bar for the small chores of a working day.",
        es: "La primera versión de Lazy Worker: una caja de herramientas en la barra de menús para las pequeñas tareas del día de trabajo." },
      { en: "Meetings follows a meeting on this device and keeps a private record of who said what, the shared screens, and a summary with linked sources. It asks before it records, keeps no audio, and encrypts everything it keeps. It needs an Apple silicon chip and macOS 14.2 or later.",
        es: "Reuniones sigue una reunión en este dispositivo y guarda un registro privado de quién dijo qué, las pantallas compartidas y un resumen con fuentes enlazadas. Pregunta antes de grabar, no guarda audio y cifra todo lo que guarda. Necesita un chip Apple silicon y macOS 14.2 o posterior.",
        tool: "meetings" },
      { en: "Keep awake stops this device from sleeping, and Appear active keeps your status present, for as long as you choose.",
        es: "Mantener despierto evita que este dispositivo se duerma, y Parecer activo mantiene tu estado presente, el tiempo que elijas.",
        tool: "caffeinate" },
      { en: "AI apps opens Claude, Codex and other apps with a provider of your own key, or through the internet of another of your devices.",
        es: "Apps de IA abre Claude, Codex y otras apps con un proveedor de tu propia clave, o por el internet de otro de tus dispositivos.",
        tool: "proxy" },
      { en: "Devices lets you control your other Macs over an encrypted connection: their tools, files, screen, actions, and a mailbox for messages and files.",
        es: "Dispositivos te deja controlar tus otros Mac por una conexión cifrada: sus herramientas, archivos, pantalla, acciones y un buzón para mensajes y archivos." },
      { en: "Lazy Worker updates itself. In Settings › About, choose Beta to get new features first, and Stable to go back at any time.",
        es: "Lazy Worker se actualiza solo. En Ajustes › Acerca de, elige Beta para recibir las novedades primero, y Estable para volver cuando quieras." },
      { en: "You can also install or update Lazy Worker with one command in the Terminal. It checks the download against its release before it installs.",
        es: "También puedes instalar o actualizar Lazy Worker con un comando en la Terminal. Comprueba la descarga con su versión antes de instalarla." },
      { en: "The setup guide says why Lazy Worker uses your keychain before macOS asks, and nothing reads the keychain until you get there.",
        es: "La guía de inicio explica por qué Lazy Worker usa el llavero antes de que macOS lo pida, y nada lee el llavero hasta llegar a ese paso." },
    ],
  },
];

/** The releases a user has not seen, from the one after `seen` up to the running one. */
export function releasesSince(seen: string | null, current: string): Release[] {
  return releases.filter(({ version }) => isNews(version, seen, current));
}

/** The sections of `shown`, newest first, with a link to the tool a change adds. */
function sections(shown: readonly Release[], locale: Language, translate: (message: Message) => string, current?: string): HTMLElement[] {
  return shown.map(release => {
    // While a beta of this release runs, the release is not out yet: the beta has its flask and no date.
    const beta = runningBeta(release.version, current);
    const day = beta === null
      ? h("time", { dateTime: release.date }, formatDay(release.date, locale))
      : h("span", { class: "changelog-beta" }, icon("flask-conical"), translate("changelogBeta").replace("{n}", String(beta)));
    const changes = h("ul", {}, ...release.changes.map(change => h("li", {}, change[locale],
      ...(change.tool ? [" ", textLink({ label: translate("changelogOpenTool"), attributes: { "data-open-tool": change.tool } })] : []))));
    return h("section", {}, h("h3", {}, release.version, day), changes);
  });
}

export function mountChangelog({ translate, language, version, onClose }: {
  translate: (message: Message) => string;
  language: () => Language;
  /** The running version, so the entry of a beta's release names that beta. */
  version: () => string | undefined;
  onClose: () => void;
}) {
  const overlay = document.getElementById("changelog-window")!;
  const list = document.getElementById("changelog-list")!;
  const close = document.querySelector<HTMLButtonElement>("#changelog-close")!;
  let shown: readonly Release[] = releases;

  // Under the list: every version, with its full notes, on GitHub.
  const more = textLink({
    label: [h("span", { "data-text": "changelogAll" }, translate("changelogAll")), icon("external-link")],
    class: "changelog-more", attributes: { "data-local-only": "" },
    onClick: () => { void desktop.openReleasesPage(); },
  });
  list.after(more);
  function render(): void {
    list.replaceChildren(...sections(shown, language(), translate, version()));
  }

  const dialog = mountWindow(overlay, close, { onClose });
  list.addEventListener("click", event => {
    const tool = (event.target as Element).closest<HTMLElement>("[data-open-tool]")?.dataset.openTool;
    if (!tool) return;
    dialog.close(false);
    document.querySelector<HTMLButtonElement>(`[data-view="${tool}"]`)?.click();
  });

  /** The entry of the running version, or the newest one before it. */
  function current(): readonly Release[] {
    const running = version();
    const own = running ? releasesSince(null, running) : [];
    return own.length ? own : releases.slice(0, 1);
  }

  // What's new in Settings > About: a plain row with a chevron that opens this window at the running version.
  const row = h("button", { type: "button", class: "settings-row whats-new-row", "data-local-only": "", "aria-haspopup": "dialog" },
    h("span", { class: "settings-text" },
      h("span", { class: "settings-title" }, icon("sparkles"), h("span", { "data-text": "whatsNew" }, translate("whatsNew"))),
      h("span", { class: "settings-switch-description", "data-text": "whatsNewDescription" }, translate("whatsNewDescription"))),
    icon("chevron-right"));
  document.getElementById("whats-new")!.replaceWith(row);
  row.addEventListener("click", () => open(current(), row));

  function open(only?: readonly Release[], from?: HTMLElement): void {
    shown = only ?? releases;
    render();
    list.scrollTop = 0;
    if (!dialog.isOpen()) dialog.open(from, close);
  }

  return {
    render,
    /** Shows the given releases, or every release when none is given. */
    open,
  };
}
