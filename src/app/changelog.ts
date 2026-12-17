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
      { en: "Help: every task of every tool, step by step, with pictures of the app that mark where to click. Open it from the sidebar, the ? of each view, or Quick launcher.",
        es: "Ayuda: cada tarea de cada herramienta, paso a paso, con imágenes de la app que marcan dónde pulsar. Ábrela desde la barra lateral, el ? de cada vista o el Buscador rápido." },
      { en: "A shorter guide: three cards per tool, each with Read more, and how far the tour is.",
        es: "Una guía más corta: tres tarjetas por herramienta, cada una con Leer más, y cuánto falta de la visita." },
      { en: "The last step of the setup lists every tool in one line, shows how Meetings gets ready, and opens Help or the tour.",
        es: "El último paso de la configuración lista cada herramienta en una línea, muestra cómo se prepara Reuniones y abre la ayuda o la visita." },
      { en: "Permissions in one window: each device shows its level, and Files and Terminal each get a switch and their own time.",
        es: "Los permisos en una sola ventana: cada dispositivo muestra su nivel, y Archivos y Terminal tienen su interruptor y su propio tiempo." },
      { en: "When Files or Terminal runs out, it turns off and the bell tells you.",
        es: "Cuando Archivos o Terminal vence, se apaga y la campana te avisa." },
      { en: "A question before deleting reads as part of its row, with the reason on its own line.",
        es: "La pregunta antes de eliminar se ve como parte de su fila, con el motivo en su propia línea." },
      { en: "The floating panel's menu floats over it and no longer resizes the panel.",
        es: "El menú del panel flotante flota encima y ya no cambia el tamaño del panel." },
      { en: "A summary shows blockers and agreements apart, and the replies of others under the point they answer.",
        es: "Un resumen muestra aparte los bloqueos y los acuerdos, y las respuestas de otros bajo el punto que contestan." },
      { en: "Tasks in Meetings filter by state and person, remember your choice, and group by meeting or person.",
        es: "Las tareas de Reuniones se filtran por estado y persona, recuerdan tu elección y se agrupan por reunión o persona." },
      { en: "A home button, search always at hand, and a clearer filter in Meetings.",
        es: "Un botón de inicio, la búsqueda siempre a mano y un filtro más claro en Reuniones." },
      { en: "Share in Devices lists what you lend to each device, one switch each.",
        es: "Compartir en Dispositivos lista lo que le prestas a cada uno, con un interruptor por cosa." },
      { en: "Awake is called Mantener activo in Spanish everywhere, and clearer words across the app.",
        es: "Awake se llama Mantener activo en todas partes, y textos más claros en toda la app." },
      { en: "Quick launcher: press Option+Space from anywhere to find and run apps, tools and actions.",
        es: "Buscador rápido: pulsa Opción+Espacio desde cualquier lugar para buscar y ejecutar apps, herramientas y acciones." },
      { en: "Devices update themselves when nobody is using them, and Update all in Devices updates every device you control.",
        es: "Los dispositivos se actualizan solos cuando nadie los usa, y Actualizar todos en Dispositivos actualiza cada uno que controlas." },
      { en: "Each device shows its Lazy Worker version, and an Update link when it is older.",
        es: "Cada dispositivo muestra su versión de Lazy Worker, y un enlace Actualizar cuando es anterior." },
      { en: "A summary starts with what matters, then goes by topic. A daily goes by person.",
        es: "Un resumen empieza con lo importante y sigue por temas. Una daily va por persona." },
      { en: "Points name people by first name, and a name you correct changes everywhere.",
        es: "Los puntos nombran a las personas por su nombre de pila, y un nombre que corriges cambia en todas partes." },
      { en: "Meetings organize themselves: each gets a type, tags and a folder, and you can undo it.",
        es: "Las reuniones se organizan solas: cada una recibe un tipo, etiquetas y una carpeta, y puedes deshacerlo." },
      { en: "Reorganize proposes a new order for your library, and you review it before it applies.",
        es: "Reorganizar propone un orden nuevo para tu biblioteca, y lo revisas antes de aplicarlo." },
      { en: "A Teams meeting takes the name of its window, and a repeating meeting gets its date.",
        es: "Una reunión de Teams toma el nombre de su ventana, y una que se repite lleva su fecha." },
      { en: "Regenerate and Process again open one window where you choose what to redo and which model to use.",
        es: "Regenerar y Procesar de nuevo abren una ventana donde eliges qué rehacer y con qué modelo." },
      { en: "A meeting shows what each task cost, by provider and model.",
        es: "Una reunión muestra lo que costó cada tarea, por proveedor y modelo." },
      { en: "Each part of a summary folds under its heading and stays folded next time.",
        es: "Cada parte de un resumen se contrae bajo su título y sigue así la próxima vez." },
      { en: "Live text is polished once when the meeting ends, which uses far less of your plan.",
        es: "El texto en vivo se pule una vez al terminar la reunión, y gasta mucho menos de tu plan." },
      { en: "The transcript is written in three layers, from quick grey text to a full final pass.",
        es: "La transcripción se escribe en tres capas, del texto gris rápido a una pasada final completa." },
      { en: "The floating panel has one top bar, three sizes, its own transparency, and notes.",
        es: "El panel flotante tiene una sola barra, tres tamaños, su propia transparencia y notas." },
      { en: "The summary button says if it is waiting, working, done or why it failed.",
        es: "El botón de resumen dice si está en espera, trabajando, listo o por qué falló." },
      { en: "Missing audio is marked where it happened in the transcript.",
        es: "El audio que falta se marca donde ocurrió en la transcripción." },
      { en: "Participants replaces Voices, and Tasks replaces Next steps.",
        es: "Participantes reemplaza a Voces, y Tareas reemplaza a Próximos pasos." },
      { en: "Use an app from another device in a window of its own here: see it, click and type in it.",
        es: "Usa una app de otro dispositivo en una ventana propia aquí: la ves, haces clic y escribes en ella." },
      { en: "The Applications tab of a device has a search, and a pin keeps your favorites at the top.",
        es: "La pestaña Aplicaciones de un dispositivo tiene un buscador, y un pin deja tus favoritas arriba." },
      { en: "Claude and Codex of another device open there, using that device’s internet.",
        es: "Claude y Codex de otro dispositivo se abren allí, con el internet de ese dispositivo." },
      { en: "Search (⌘K) now finds every setting, tab and action by its name.",
        es: "El buscador (⌘K) ahora encuentra cada ajuste, pestaña y acción por su nombre." },
      { en: "Open, Screen and Terminal say Opening… while they work.",
        es: "Abrir, Pantalla y Terminal dicen Abriendo… mientras trabajan." },
      { en: "A Guide, from the play button beside the bell, shows what each tool does and its first steps.",
        es: "Una Guía, desde el botón de reproducir junto a la campana, muestra qué hace cada herramienta y sus primeros pasos." },
      { en: "Home lists your first steps and checks each one as you do it.",
        es: "Inicio lista tus primeros pasos y marca cada uno cuando lo haces." },
      { en: "With ChatGPT or Copilot you choose the model that writes your summaries.",
        es: "Con ChatGPT o Copilot eliges el modelo que escribe tus resúmenes." },
      { en: "Meetings shows how much of your ChatGPT or Copilot plan is left.",
        es: "Reuniones muestra cuánto queda de tu plan de ChatGPT o Copilot." },
      { en: "The settings of Meetings are now tabs that use the whole window.",
        es: "Los ajustes de Reuniones ahora son pestañas que usan toda la ventana." },
      { en: "Every tool shows its switch the same way, with words for what it does.",
        es: "Cada herramienta muestra su interruptor igual y con palabras que dicen qué hace." },
      { en: "Detect meetings stays as you leave it when Lazy Worker opens again.",
        es: "Detectar reuniones se queda como lo dejas al abrir Lazy Worker de nuevo." },
      { en: "Record starts at once when a call is in progress; otherwise a small window asks what to record.",
        es: "Grabar empieza al instante si hay una llamada en curso; si no, una ventana pequeña pregunta qué grabar." },
      { en: "Downloads of Meetings try again by themselves, and you can pause or cancel them.",
        es: "Las descargas de Reuniones se reintentan solas, y puedes pausarlas o cancelarlas." },
      { en: "A link from a notice or the bell lights up what it leads to.",
        es: "Un enlace de un aviso o de la campana ilumina aquello a lo que lleva." },
      { en: "Summaries can be written with your GitHub Copilot plan.",
        es: "Los resúmenes se pueden escribir con tu plan de GitHub Copilot." },
      { en: "Transparency reaches the whole window, not only the sidebar.",
        es: "La transparencia llega a toda la ventana, no solo a la barra lateral." },
      { en: "Awake has a pulse icon, and its Spanish name is now Mantener activo.",
        es: "Awake tiene un icono de pulso, y en español ahora se llama Mantener activo." },
      { en: "Recent activity in AI apps lists each service once.",
        es: "La actividad reciente de Apps de IA muestra cada servicio una sola vez." },
      { en: "Pick Whisper or Cohere Nano for local transcription, and name or merge voices in a meeting.",
        es: "Elige Whisper o Cohere Nano para transcribir en el dispositivo, y nombra o une voces en una reunión.",
        tool: "meetings" },
      { en: "Try the floating panel before recording, and adjust its transparency and text size.",
        es: "Prueba el panel flotante antes de grabar, y ajusta su transparencia y el tamaño del texto.",
        tool: "meetings" },
      { en: "The first release of Lazy Worker: a toolbox in the menu bar for the small chores of a working day.",
        es: "La primera versión de Lazy Worker: una caja de herramientas en la barra de menús para las pequeñas tareas del día." },
      { en: "Meetings keeps a private record of who said what, with a summary, and asks before it records.",
        es: "Reuniones guarda un registro privado de quién dijo qué, con un resumen, y pregunta antes de grabar.",
        tool: "meetings" },
      { en: "Keep awake stops this device from sleeping, and Appear active keeps your status present.",
        es: "Mantener despierto evita que el dispositivo se duerma, y Parecer activo mantiene tu estado presente.",
        tool: "caffeinate" },
      { en: "AI apps opens Claude, Codex and other apps with your own provider key.",
        es: "Apps de IA abre Claude, Codex y otras apps con la clave de tu propio proveedor.",
        tool: "proxy" },
      { en: "Devices lets you control your other devices over an encrypted connection.",
        es: "Dispositivos te deja controlar tus otros dispositivos por una conexión cifrada." },
      { en: "Lazy Worker updates itself. In Settings › About, choose Beta to get new features first.",
        es: "Lazy Worker se actualiza solo. En Ajustes › Acerca de, elige Beta para recibir las novedades primero." },
      { en: "You can also install or update with one command in the Terminal.",
        es: "También puedes instalar o actualizar con un comando en la Terminal." },
      { en: "The setup guide explains why Lazy Worker uses your keychain before macOS asks.",
        es: "La guía de inicio explica por qué Lazy Worker usa tu llavero antes de que macOS lo pida." },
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
