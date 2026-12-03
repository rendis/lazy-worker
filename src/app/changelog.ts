import type { Language, Message } from "../i18n/messages";
import type { ToolId } from "./modules";
import { formatDay } from "../ui/time";
import { textLink } from "../ui/ui";
import { mountWindow } from "../ui/windows";

// The changes of each release, newest first. A release adds its entry here.
// Settings lists them, and the panel shows the new ones once after an update.

type Change = { en: string; es: string; /** The tool a change adds. Its entry links to that tool. */ tool?: ToolId };
export type Release = { version: string; date: string; changes: readonly Change[] };

export const releases: readonly Release[] = [
  {
    version: "0.10.0",
    date: "2026-11-29",
    changes: [
      { en: "New tool, Meetings: it follows a meeting on this device and keeps a private record of who said what, the shared screens, and a summary with linked sources. It asks before it records, keeps no audio, and encrypts everything it keeps. It needs an Apple silicon chip and macOS 14.2 or later.",
        es: "Herramienta nueva, Reuniones: sigue una reunión en este dispositivo y guarda un registro privado de quién dijo qué, las pantallas compartidas y un resumen con fuentes enlazadas. Pregunta antes de grabar, no guarda audio y cifra todo lo que guarda. Necesita un chip Apple silicon y macOS 14.2 o posterior.",
        tool: "meetings" },
      { en: "Choose the AI engine of Meetings: your ChatGPT plan, a provider with your own key, or a model on this device. The provider list is the same as in AI apps, which now also offers Gemini, Anthropic, and OpenAI.",
        es: "Elige el motor de IA de Reuniones: tu plan de ChatGPT, un proveedor con tu propia clave, o un modelo en este dispositivo. La lista de proveedores es la misma que en Apps de IA, que ahora también ofrece Gemini, Anthropic y OpenAI." },
      { en: "Meetings opens with Touch ID, locks with the screen, keeps transcripts for as long as you choose, and covers itself when another app records the screen.",
        es: "Reuniones se abre con Touch ID, se bloquea con la pantalla, guarda las transcripciones el tiempo que elijas y se tapa cuando otra app graba la pantalla." },
      { en: "A new look: Home shows your day at a glance, every view uses the whole window, panes of glass that you can make more or less see-through in Settings, a softer light mode, and smooth motion everywhere.",
        es: "Un aspecto nuevo: Inicio muestra tu día de un vistazo, cada vista usa toda la ventana, paneles de vidrio que puedes hacer más o menos transparentes en Ajustes, un modo claro más suave y movimientos fluidos en todo." },
      { en: "Fewer buttons: each action has one button in one place, and the rest of a row is in its More menu.",
        es: "Menos botones: cada acción tiene un solo botón en un solo lugar, y lo demás de una fila está en su menú Más." },
      { en: "The same word now means the same thing everywhere: Record, Delete, Remove, Clear, On and Off, and device.",
        es: "Ahora cada palabra significa lo mismo en toda la app: Grabar, Eliminar, Quitar, Vaciar, Encendido y Apagado, y dispositivo." },
    ],
  },
  {
    version: "0.9.0",
    date: "2026-11-29",
    changes: [
      { en: "New AI providers: add a server with your own key and use it from Claude Code, Codex, and their apps. The key stays in the Keychain of this device.",
        es: "Nuevos proveedores de IA: agrega un servidor con tu propia clave y úsalo desde Claude Code, Codex y sus apps. La clave queda en el Llavero de este dispositivo.",
        tool: "proxy" },
      { en: "Each client has its own card. Choose on it where its traffic goes: this device, a provider, or another of your devices.",
        es: "Cada cliente tiene su propia tarjeta. Elige en ella por dónde va su tráfico: este dispositivo, un proveedor u otro de tus dispositivos." },
      { en: "The device that controls the others shares with them what it has on. One of your devices can also use what another one shares, through it.",
        es: "El dispositivo que controla a los demás comparte con ellos lo que tiene encendido. Uno de tus dispositivos también puede usar lo que comparte otro, a través de él." },
      { en: "Permissions are simpler: choose Full control, Custom, or Paired only for each device.",
        es: "Los permisos son más simples: elige Control total, Personalizado o Solo emparejado para cada dispositivo." },
      { en: "Pair a device in fewer steps, and open its screen or its files from its row.",
        es: "Empareja un dispositivo en menos pasos, y abre su pantalla o sus archivos desde su fila." },
      { en: "Two buttons at the top of Devices: Allow control, to be controlled from another device, and Connect a device, to control one. Allow control first helps you turn on remote access.",
        es: "Dos botones arriba en Dispositivos: Permitir control, para que otro dispositivo controle este, y Conectar un dispositivo, para controlar otro. Permitir control primero te ayuda a activar el acceso remoto." },
      { en: "Forget a device and it is removed on both devices. If the other device is away, it waits as pending until the two meet again, and you can undo it.",
        es: "Olvida un dispositivo y se quita en los dos dispositivos. Si el otro dispositivo no está, queda pendiente hasta que se vuelvan a encontrar, y puedes deshacerlo." },
      { en: "A device now says when it removed this device or turned its remote access off, instead of looking offline.",
        es: "Un dispositivo ahora indica cuando quitó a este dispositivo o apagó su acceso remoto, en vez de verse sin conexión." },
      { en: "Turn off remote access with one button. While it is off, Permissions says your paired devices cannot connect.",
        es: "Apaga el acceso remoto con un botón. Mientras está apagado, Permisos indica que tus dispositivos emparejados no pueden conectarse." },
      { en: "Every change in the panel now fades in and out, from one view to the next.",
        es: "Cada cambio en el panel ahora aparece y se va de forma suave, de una vista a otra." },
      { en: "The screen and the terminal of another device now go through Lazy Worker, encrypted end to end.",
        es: "La pantalla y la terminal de otro dispositivo ahora pasan por Lazy Worker, cifradas de extremo a extremo." },
      { en: "Stronger protection between devices. If a device shows its SSH protection as outdated, press Update SSH protection there.",
        es: "Más protección entre dispositivos. Si un dispositivo muestra su protección SSH como desactualizada, presiona Actualizar la protección SSH en él." },
      { en: "Activity and Caffeinate are together under Awake. Choose how long Activity runs, and whether it keeps the Mac awake.",
        es: "Actividad y Caffeinate están juntas en Despierto. Elige cuánto tiempo corre Actividad y si mantiene la Mac despierta." },
      { en: "Make the window larger, fold the sidebar into a rail, and group Tools by category, state, or last use.",
        es: "Agranda la ventana, pliega la barra lateral y agrupa Herramientas por categoría, estado o último uso." },
      { en: "The bell shows only what is current: one item for the newest version, which goes once you update, and news that goes once you have seen it.",
        es: "La campana muestra solo lo actual: un aviso para la versión más nueva, que se va cuando actualizas, y novedades que se van una vez que las ves." },
      { en: "In the menu bar, the key turns terracotta while a tool runs, and one dot at its top right means something waits for you.",
        es: "En la barra de menú, la llave se pone terracota mientras una herramienta trabaja, y un punto arriba a la derecha indica que algo te espera." },
      { en: "Send secrets in the mailbox: they live in memory only and expire.",
        es: "Envía secretos por el buzón: viven solo en memoria y expiran." },
    ],
  },
  {
    version: "0.8.3",
    date: "2026-11-25",
    changes: [
      { en: "Settings now uses the whole window, from side to side and down to the bottom.",
        es: "Ajustes ahora usa toda la ventana, de lado a lado y hasta abajo." },
      { en: "About is easier to read: the version on top, then one line for updates and one for what is new.",
        es: "Acerca de se lee mejor: la versión arriba, luego una línea para las actualizaciones y otra para las novedades." },
    ],
  },
  {
    version: "0.8.2",
    date: "2026-11-25",
    changes: [
      { en: "Settings is now split into tabs: General, Notifications, Privacy, and About.",
        es: "Ajustes ahora está dividido en pestañas: General, Notificaciones, Privacidad y Acerca de." },
      { en: "A dot on Privacy says a permission is missing, and a dot on About says an update is waiting.",
        es: "Un punto en Privacidad indica que falta un permiso, y un punto en Acerca de indica que hay una actualización esperando." },
    ],
  },
  {
    version: "0.8.1",
    date: "2026-11-25",
    changes: [
      { en: "Add device lists first the devices that are ready to pair. Other devices on the network wait behind a count, for information only.",
        es: "Agregar dispositivo muestra primero los dispositivos listos para emparejar. Los demás dispositivos de la red quedan detrás de un contador, solo como información." },
      { en: "A device ready to pair shows it on the same line, so every row keeps its height.",
        es: "Un dispositivo listo para emparejar lo indica en la misma línea, así todas las filas tienen la misma altura." },
      { en: "The update notice waits until you finish the setup guide.",
        es: "El aviso de actualización espera a que termines la guía de configuración." },
    ],
  },
  {
    version: "0.8.0",
    date: "2026-11-25",
    changes: [
      { en: "New mailbox in Devices: send texts, files, and folders to another device and get its replies, like a chat.",
        es: "Nuevo buzón en Dispositivos: envía textos, archivos y carpetas a otro dispositivo y recibe sus respuestas, como en un chat." },
      { en: "Each device turns the mailbox on for the others in Permissions. Folders are compressed first, and what arrives goes to your Downloads folder.",
        es: "Cada dispositivo activa el buzón para los demás en Permisos. Las carpetas se comprimen primero, y lo que llega queda en tu carpeta Descargas." },
      { en: "New bell in the title bar: it shows what is new, and each item goes away once you have seen it.",
        es: "Nueva campana en la barra de título: muestra lo nuevo, y cada aviso desaparece cuando ya lo viste." },
      { en: "Choose in Settings how Lazy Worker tells you: only the bell, with a sound, or also with a macOS notification.",
        es: "Elige en Ajustes cómo te avisa Lazy Worker: solo la campana, con un sonido o también con una notificación de macOS." },
      { en: "The tab with each device's permissions is now called Permissions.",
        es: "La pestaña con los permisos de cada dispositivo ahora se llama Permisos." },
    ],
  },
  {
    version: "0.7.0",
    date: "2026-11-24",
    changes: [
      { en: "New Devices view: control Lazy Worker on your other devices, on your network or through a VPN.",
        es: "Nueva vista Dispositivos: controla Lazy Worker en tus otros dispositivos, en tu red o a través de una VPN." },
      { en: "Turn on remote access with one button. Only paired devices can log in, never with a password.",
        es: "Activa el acceso remoto con un botón. Solo entran los dispositivos emparejados, nunca con contraseña." },
      { en: "Pair a device with a 6-digit code, and choose on each device what the others may do.",
        es: "Empareja un dispositivo con un código de 6 dígitos, y elige en cada dispositivo qué pueden hacer los demás." },
      { en: "From another device, turn tools on and off, open applications, and run or schedule your saved actions.",
        es: "Desde otro dispositivo, enciende y apaga herramientas, abre aplicaciones, y ejecuta o programa tus acciones guardadas." },
      { en: "Open a device's own window to manage it as if you were there.",
        es: "Abre la ventana de un dispositivo para gestionarlo como si estuvieras allí." },
      { en: "Connect opens a terminal, macOS Screen Sharing, or the shared folders of another device, with a time limit you set on that device.",
        es: "Conectar abre una terminal, Compartir pantalla de macOS o las carpetas compartidas de otro dispositivo, con el tiempo que elijas en ese dispositivo." },
      { en: "Every remote action is recorded in the device's log, and Cut all access ends them at once.",
        es: "Cada acción remota queda en el registro del dispositivo, y Cortar todo el acceso las termina de una vez." },
    ],
  },
  {
    version: "0.6.9",
    date: "2026-11-23",
    changes: [
      { en: "Start selected and Stop selected sit beside the Tools title, so the cards stay still when you start or stop a tool.",
        es: "Iniciar selección y Apagar selección están junto al título Herramientas, así las tarjetas no se mueven al iniciar o detener una herramienta." },
    ],
  },
  {
    version: "0.6.8",
    date: "2026-11-23",
    changes: [
      { en: "Tools shows each tool as a compact card, three to a row.",
        es: "Herramientas muestra cada herramienta como una tarjeta compacta, tres por fila." },
      { en: "Pin a card to keep it at the front. Unpin it and it returns to its place.",
        es: "Fija una tarjeta para tenerla al principio. Al desfijarla, vuelve a su lugar." },
      { en: "The proxy card is now called AI Proxy Server and opens its module.",
        es: "La tarjeta del proxy se llama ahora Servidor proxy de IA y abre su módulo." },
    ],
  },
  {
    version: "0.6.7",
    date: "2026-11-23",
    changes: [
      { en: "The update section in Settings opens smoothly.",
        es: "La sección de actualización en Ajustes se abre con suavidad." },
      { en: "Tools shows AI Proxy as its own row, with the server's status in view while its AI tools are hidden.",
        es: "Herramientas muestra el Proxy de IA en su propia fila, con el estado del servidor a la vista aunque sus herramientas de IA estén ocultas." },
    ],
  },
  {
    version: "0.6.6",
    date: "2026-11-23",
    changes: [
      { en: "Restart to update installs the latest version, so one restart is enough.",
        es: "Reiniciar para actualizar instala la última versión, así basta un solo reinicio." },
      { en: "Settings no longer scrolls over empty space.",
        es: "Ajustes ya no se desplaza sobre un espacio vacío." },
      { en: "A granted Accessibility permission shows in green.",
        es: "El permiso de Accesibilidad concedido se muestra en verde." },
    ],
  },
  {
    version: "0.6.5",
    date: "2026-11-23",
    changes: [
      { en: "Caffeinate saves a change in silence while it is off. The notice shows only when a running session takes the change.",
        es: "Caffeinate guarda un cambio en silencio cuando está apagado. El aviso sale solo cuando una sesión en marcha aplica el cambio." },
    ],
  },
  {
    version: "0.6.4",
    date: "2026-11-23",
    changes: [
      { en: "Caffeinate asks one thing: keep the Mac awake on the charger, or always. Rare options moved to Advanced.",
        es: "Caffeinate pregunta una sola cosa: mantener el Mac despierto con cargador, o siempre. Las opciones poco usadas pasaron a Avanzado." },
      { en: "A new installation keeps the Mac awake on the charger only.",
        es: "Una instalación nueva mantiene el Mac despierto solo con cargador." },
      { en: "The closed-lid option now asks for the administrator password when it needs it.",
        es: "La opción de la tapa cerrada ahora pide la contraseña de administrador cuando la necesita." },
    ],
  },
  {
    version: "0.6.3",
    date: "2026-11-23",
    changes: [
      { en: "Lazy Worker opens in your theme at once, with its mark while it loads.",
        es: "Lazy Worker se abre con tu tema desde el primer instante, con su marca mientras carga." },
      { en: "Caffeinate shows its keep-awake options side by side, so the view needs no scroll.",
        es: "Caffeinate muestra sus opciones para mantener despierto una junto a otra, sin tener que desplazarse." },
      { en: "The setup guide highlights the button that opens Accessibility.",
        es: "La guía de configuración resalta el botón que abre Accesibilidad." },
      { en: "The AI group in Tools starts closed.", es: "El grupo IA en Herramientas empieza cerrado." },
    ],
  },
  {
    version: "0.6.2",
    date: "2026-11-23",
    changes: [
      { en: "The installer shows Miga and where to drag the app.",
        es: "El instalador muestra a Miga y adónde arrastrar la app." },
    ],
  },
  {
    version: "0.6.1",
    date: "2026-11-23",
    changes: [
      { en: "The setup guide opens at once, with no other view before it, and its buttons stay in place.",
        es: "La guía de configuración se abre al instante, sin otra vista antes, y sus botones no se mueven." },
      { en: "The setup guide shows how to grant the Accessibility permission.",
        es: "La guía de configuración muestra cómo conceder el permiso de Accesibilidad." },
      { en: "What’s new opens in the center and no longer makes the panel scroll.",
        es: "Novedades se abre en el centro y ya no hace que el panel se desplace." },
    ],
  },
  {
    version: "0.6.0",
    date: "2026-11-23",
    changes: [
      { en: "Caffeinate can keep your Mac awake with the lid closed: only on the charger, or always.",
        es: "Caffeinate puede mantener tu Mac despierto con la tapa cerrada: solo con el cargador, o siempre." },
    ],
  },
  {
    version: "0.5.0",
    date: "2026-11-23",
    changes: [
      { en: "A setup guide welcomes a new installation.", es: "Una guía de configuración recibe a cada instalación nueva." },
      { en: "What’s new shows the changes after an update, and Settings keeps the list.",
        es: "Novedades muestra los cambios después de actualizar, y Ajustes guarda la lista." },
      { en: "The tools that were on start again after an update.",
        es: "Las herramientas que estaban encendidas vuelven a iniciarse después de actualizar." },
      { en: "Each Caffeinate option explains what it does.", es: "Cada opción de Caffeinate explica qué hace." },
    ],
  },
  {
    version: "0.4.2",
    date: "2026-11-23",
    changes: [
      { en: "Check for updates from Settings.", es: "Busca actualizaciones desde Ajustes." },
      { en: "Automatic checks run every hour.", es: "La búsqueda automática se hace cada hora." },
    ],
  },
  {
    version: "0.4.1",
    date: "2026-11-23",
    changes: [{ en: "AI Proxy has its help clip.", es: "AI Proxy tiene su clip de ayuda." }],
  },
  {
    version: "0.4.0",
    date: "2026-11-23",
    changes: [
      { en: "AI Proxy opens your AI tools through another computer on your network.",
        es: "AI Proxy abre tus herramientas de IA a través de otro equipo de tu red.", tool: "proxy" },
      { en: "Every tool view has a new, compact design.", es: "Cada vista de herramienta tiene un diseño nuevo y compacto." },
      { en: "A long session shows its time in days.", es: "Una sesión larga muestra su tiempo en días." },
    ],
  },
  {
    version: "0.3.1",
    date: "2026-11-20",
    changes: [{ en: "Settings shows the app version.", es: "Ajustes muestra la versión de la app." }],
  },
];

function compare(a: string, b: string): number {
  const left = a.split(".").map(Number);
  const right = b.split(".").map(Number);
  for (let part = 0; part < 3; part++) {
    const difference = (left[part] || 0) - (right[part] || 0);
    if (difference) return difference;
  }
  return 0;
}

/** The releases a user has not seen. With no seen version, only the running one counts. */
export function releasesSince(seen: string | null, current: string): Release[] {
  return releases.filter(({ version }) =>
    compare(version, current) <= 0 && (seen === null ? version === current : compare(version, seen) > 0));
}

export function mountChangelog({ translate, language, onClose }: {
  translate: (message: Message) => string;
  language: () => Language;
  onClose: () => void;
}) {
  const overlay = document.getElementById("changelog-window")!;
  const list = document.getElementById("changelog-list")!;
  const close = document.querySelector<HTMLButtonElement>("#changelog-close")!;
  let shown: readonly Release[] = releases;

  function render(): void {
    const locale = language();
    list.replaceChildren(...shown.map(release => {
      const section = document.createElement("section");
      const heading = document.createElement("h3");
      const day = document.createElement("time");
      day.dateTime = release.date;
      day.textContent = formatDay(release.date, locale);
      heading.append(release.version, day);
      const changes = document.createElement("ul");
      for (const change of release.changes) {
        const item = document.createElement("li");
        item.append(change[locale]);
        if (change.tool) {
          item.append(" ", textLink({ label: translate("changelogOpenTool"), attributes: { "data-open-tool": change.tool } }));
        }
        changes.append(item);
      }
      section.append(heading, changes);
      return section;
    }));
  }

  const dialog = mountWindow(overlay, close, { onClose });
  list.addEventListener("click", event => {
    const tool = (event.target as Element).closest<HTMLElement>("[data-open-tool]")?.dataset.openTool;
    if (!tool) return;
    dialog.close(false);
    document.querySelector<HTMLButtonElement>(`[data-view="${tool}"]`)?.click();
  });

  return {
    render,
    /** Shows the given releases, or every release when none is given. */
    open(only?: readonly Release[], from?: HTMLElement): void {
      shown = only ?? releases;
      render();
      list.scrollTop = 0;
      if (!dialog.isOpen()) dialog.open(from, close);
    },
  };
}
