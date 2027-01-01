import type { Language, Message } from "../i18n/messages";
import type { ToolId } from "./modules";
import { formatDay } from "../ui/time";
import { textLink } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { desktop } from "../bridge/desktop";
import { system, type SystemName } from "../bridge/system";
import { h, icon } from "../ui/dom";
import { isNews, runningBeta } from "./versions";

// The changes of each release, newest first. A release adds its entry here.
// Settings opens the one of the running version, with a link to every version on GitHub, and the panel shows the new
// ones once after an update.

type Change = { en: string; es: string; /** The tool a change adds. Its entry links to that tool. */ tool?: ToolId | "whiteboard"; /** The only system it is for. Without it, every one. */ on?: SystemName };
export type Release = { version: string; date: string; changes: readonly Change[] };

/** The changes from before Lazy Worker ran on other systems, or of a tool that Windows does not have. */
const macos = (changes: readonly Change[]): Change[] => changes.map(change => ({ ...change, on: "macos" }));

export const releases: readonly Release[] = [
  {
    version: "1.0.0",
    date: "2026-12-23",
    changes: [
      { en: "Devices shows each device once, with who controls whom, and one page for everything between the two: Screen, Files, Terminal and Mailbox in its header, one conversation, and what it may do here. Two shortcuts replace the levels, Messages only and Recommended, with every permission under them.",
        es: "Dispositivos muestra cada dispositivo una vez, con quién controla a quién, y una sola página para todo lo que pasa entre los dos: Pantalla, Archivos, Terminal y Buzón en su cabecera, una conversación y lo que puede hacer aquí. Dos atajos reemplazan los niveles, Solo mensajes y Recomendado, con todos los permisos debajo." },
      { en: "Mutual control: pair with one code and turn on one switch, and each of the two devices controls the other. Each one keeps its own permissions. Both need this version. A device that pairs now starts with the recommended permissions, never Files nor Terminal, unless you change them beside its code.",
        es: "Control mutuo: empareja con un código y enciende un interruptor, y cada uno de los dos dispositivos controla al otro. Cada uno conserva sus propios permisos. Los dos necesitan esta versión. Un dispositivo que se empareja ahora empieza con los permisos recomendados, nunca Archivos ni Terminal, salvo que los cambies junto a su código." },
      { en: "Connect a device asks one thing at a time: control another device, or let another control this one. What the other one may do is all in sight beside the code. Every device found on the network can be chosen, also when its code was not seen. Choosing how long Terminal stays on with the mouse no longer closes the window.",
        es: "Conectar un dispositivo pregunta una cosa a la vez: controlar otro dispositivo o que otro controle este. Todo lo que podrá hacer el otro está a la vista junto al código. Se puede elegir cualquier dispositivo encontrado en la red, aunque no se haya visto su código. Elegir con el ratón cuánto tiempo queda encendida la Terminal ya no cierra la ventana." },
      { en: "Forget now ends both ways: the device stops controlling this one too. And the internet and the providers you lend to a device are one permission: off in one place is off in the other. If you had one of them off in only one place, it is now off in both. The one that lends decides: the other has nothing to turn on.",
        es: "Olvidar ahora corta los dos sentidos: el dispositivo también deja de controlar este. Y el internet y los proveedores que le prestas a un dispositivo son un solo permiso: apagado en un lugar es apagado en el otro. Si tenías uno apagado en un solo lugar, ahora lo está en los dos. Decide quien presta: el otro no tiene que encender nada." },
      { en: "Meetings now transcribes on your Mac with Cohere Transcribe 2.0, which gets far more words right. The download is about 2.4 GB, and you can record once it ends. Automatic recognizes English and Spanish. Two languages also offers Portuguese, French, German, Italian, Dutch, Polish and Japanese. Words of your meetings now acts only when the AI formats the transcript. Once the download is verified, the old transcription models are removed.",
        es: "Reuniones ahora transcribe en tu Mac con Cohere Transcribe 2.0, que acierta muchas más palabras. La descarga ocupa unos 2,4 GB y podrás grabar cuando termine. Automático reconoce español e inglés. Dos idiomas también ofrece portugués, francés, alemán, italiano, neerlandés, polaco y japonés. Palabras de tus reuniones ahora actúa solo cuando la IA da formato a la transcripción. Tras verificar la descarga, se eliminan los modelos de transcripción anteriores.",
        on: "macos" },
      { en: "Your Claude plan can write the summaries of your meetings through Claude Code, on this device. Choose it in AI models: one button installs it or signs in. Only the text is sent, never the audio, and Lazy Worker never sees your password.",
        es: "Tu plan de Claude puede escribir los resúmenes de tus reuniones con Claude Code, en este dispositivo. Elígelo en Modelos de IA: un botón lo instala o inicia sesión. Solo se envía el texto, nunca el audio, y Lazy Worker nunca ve tu contraseña.",
        on: "macos" },
      { en: "Your Claude plan can write the summaries of your meetings through Claude Code, on this device. Choose it in AI models: one button installs it or signs in. Only the text is sent, never the audio, and Lazy Worker never sees your password.",
        es: "Tu plan de Claude puede escribir los resúmenes de tus reuniones con Claude Code, en este dispositivo. Elígelo en Modelos de IA: un botón lo instala o inicia sesión. Solo se envía el texto, nunca el audio, y Lazy Worker nunca ve tu contraseña.",
        on: "linux" },
      { en: "Your Mac uses a separate download of about 178 MB to tell voices apart. After a meeting it checks short replies and tries to separate two people speaking at once. You can name a voice or merge voices in the transcript.",
        es: "Tu Mac usa una descarga aparte de unos 178 MB para distinguir las voces. Al terminar la reunión, revisa las respuestas cortas e intenta separar a dos personas que hablan a la vez. Puedes poner nombre a una voz o unir voces en la transcripción.",
        on: "macos" },
      { en: "On Ubuntu, Meetings now transcribes on the device with Cohere Transcribe 2.0. The download is about 2.4 GB, and you can record once it ends. Automatic recognizes English and Spanish. Two languages also offers Portuguese, French, German, Italian, Dutch, Polish and Japanese. Words of your meetings now acts only when the AI formats the transcript. Voice identification uses a separate download of about 67 MB.",
        es: "En Ubuntu, Reuniones ahora transcribe en el dispositivo con Cohere Transcribe 2.0. La descarga ocupa unos 2,4 GB y podrás grabar cuando termine. Automático reconoce español e inglés. Dos idiomas también ofrece portugués, francés, alemán, italiano, neerlandés, polaco y japonés. Palabras de tus reuniones ahora actúa solo cuando la IA da formato a la transcripción. La identificación de voces usa una descarga aparte de unos 67 MB.",
        on: "linux" },
      { en: "Meetings replaces a faulty file used to compare voices. Voices saved with that file are deleted. Record yours again in Meetings settings › Voice and name the others in your next meetings. Names already assigned to speakers in past meetings stay in place. If a saved voice and the call window suggest different names, you can choose between them or reject a suggestion.",
        es: "Reuniones reemplaza un archivo defectuoso que se usaba para comparar voces. Las voces guardadas con ese archivo se eliminan. Vuelve a grabar la tuya en Ajustes de Reuniones › Voz y nombra las demás en tus próximas reuniones. Se conservan los nombres que ya asignaste a las voces en reuniones anteriores. Si una voz guardada y la ventana de la llamada sugieren nombres distintos, puedes elegir entre ellos o rechazar una sugerencia.",
        on: "macos" },
      { en: "A meeting records by itself: a card counts down from 5 when Zoom, Teams or Meet opens the microphone, and you can cancel. It is on for a new device; on yours, choose Record automatically in Meetings settings › During the meeting. It starts with no prompt even while Meetings is locked, and what it saves stays locked until you open Meetings.",
        es: "Una reunión se graba sola: una tarjeta cuenta desde 5 cuando Zoom, Teams o Meet abre el micrófono, y puedes cancelar. Viene encendido en un dispositivo nuevo; en el tuyo, elige Grabar automáticamente en Ajustes de Reuniones › Durante la reunión. Empieza sin pedir nada aunque Reuniones esté bloqueada, y lo que guarda sigue bloqueado hasta que abras Reuniones.",
        on: "macos" },
      { en: "Each call is its own meeting. Go to another call and the first one waits under In progress until you come back; when Meetings is not sure that it is the same call, it keeps recording and asks. A saved meeting can be split in two or joined with another.",
        es: "Cada llamada es su propia reunión. Si pasas a otra llamada, la primera espera en En curso hasta que vuelves; cuando Reuniones no está segura de que sea la misma, sigue grabando y pregunta. Una reunión guardada se puede separar en dos o unir con otra.",
        on: "macos" },
      { en: "Using an app of this Mac from another device no longer leaves a new display in macOS each time. Enough of them froze the Mac when a monitor was connected. If yours keeps that many, Lazy Worker offers to repair it when it opens. It also works with the lid closed and no monitor.",
        es: "Usar una app de este Mac desde otro dispositivo ya no deja una pantalla nueva en macOS cada vez. Muchas de ellas bloqueaban el Mac al conectar un monitor. Si el tuyo guarda tantas, Lazy Worker ofrece repararlo al abrirse. También funciona con la tapa cerrada y sin monitor.",
        on: "macos" },
      { en: "With Keep awake on, this Mac stays awake while Lazy Worker updates, also with the lid closed, so the apps you use from another device come back. If the other device is locked, the bell says so and the window opens once it is unlocked.",
        es: "Con Mantener despierto encendido, este Mac sigue despierto mientras Lazy Worker se actualiza, también con la tapa cerrada, y así vuelven las apps que usas desde otro dispositivo. Si el otro dispositivo está bloqueado, la campana lo dice y la ventana se abre al desbloquearlo.",
        on: "macos" },
      { en: "When an app of another device cannot open here, the search stays open and says why. A terminal app, for example, needs Terminal turned on there. Opening an app on the other device now says so too.",
        es: "Cuando una app de otro dispositivo no se puede abrir aquí, el buscador sigue abierto y dice por qué. Una app de terminal, por ejemplo, necesita que allí esté encendida Terminal. Abrir una app en el otro dispositivo ahora también se confirma." },
      { en: "The floating window has one bar, a clearer glass and three sizes: drag its corner or double-click its bar to go from one to the next. The standard size now shows the summary too, beside the transcript and the notes in its bar, and Aa shows the corrected text.",
        es: "La ventana flotante tiene una sola barra, un cristal más claro y tres tamaños: arrastra su esquina o haz doble clic en su barra para pasar de uno a otro. El tamaño estándar ahora también muestra el resumen, junto a la transcripción y las notas de su barra, y Aa muestra el texto corregido.",
        on: "macos" },
      { en: "Meetings with no folder are in Inbox, a meeting has All meetings above its title to go back, and one that repeats carries its date and time in its title.",
        es: "Las reuniones sin carpeta están en Bandeja de entrada, una reunión tiene Todas las reuniones encima de su título para volver, y la que se repite lleva la fecha y la hora en su título.",
        on: "macos" },
      { en: "Shared slides are kept again after a failed look or a pause, and a meeting says how many it kept, or why it kept none.",
        es: "Las diapositivas compartidas se vuelven a guardar después de un fallo o de una pausa, y una reunión dice cuántas guardó, o por qué no guardó ninguna.",
        on: "macos" },
      { en: "A summary says who does what: first what is on you and what you wait on others for, then a card for each person, the tasks that nobody has, and each agreement, blocker and open question once. The detail by topic is folded at the end, and the type of the meeting says what comes first. A summary that you already have shows in the new order; regenerate it to get what each person took on.",
        es: "Un resumen dice quién hace qué: primero lo que te toca y lo que esperas de otros, luego una tarjeta por persona, las tareas sin responsable y cada acuerdo, bloqueo y punto por definir una sola vez. El detalle por tema queda plegado al final, y el tipo de la reunión dice qué va primero. Un resumen que ya tienes se ve en el orden nuevo; regenéralo para tener lo que tomó cada persona.",
        on: "macos" },
      { en: "When more people join, a voice with a confirmed name no longer takes what the others say, and a phrase that two people say is cut where the voice changes. The ✓ of a name that another voice has asks to merge them right there.",
        es: "Cuando se suma más gente, una voz con nombre confirmado ya no se queda con lo que dicen los demás, y una frase dicha entre dos se corta donde cambia la voz. El ✓ de un nombre que ya tiene otra voz pregunta ahí mismo si las unes.",
        on: "macos" },
      { en: "In a call with headphones, what your microphone hears is always you, so your own voice no longer appears as one more person. Bluetooth headphones are recognized for this whatever their name is, and a speaker or a speakerphone for a room is not taken for them.",
        es: "En una llamada con auriculares, lo que oye tu micrófono siempre eres tú, así que tu propia voz ya no aparece como una persona más. Para esto se reconocen los auriculares Bluetooth, se llamen como se llamen, y un altavoz o un manos libres de sala no se toma por auriculares.",
        on: "macos" },
      { en: "The first time that you open Meetings, your earlier meetings lose who said each line and the names of their voices, and the saved voices of other people are deleted, because they could be mixed. The text, notes and summaries stay, and so do your own lines.",
        es: "La primera vez que abres Reuniones, tus reuniones anteriores pierden quién dijo cada línea y los nombres de sus voces, y se eliminan las voces guardadas de otras personas, porque podían estar mezcladas. El texto, las notas y los resúmenes se quedan, y tus propias líneas también.",
        on: "macos" },
      { en: "The title that the AI suggests is the title of the meeting at once, with a mark: keep it with ✓, type another, or close the meeting and it stays. Participants counts people and not voices, and Person 3 is the third person of the meeting.",
        es: "El título que sugiere la IA es de una vez el título de la reunión, con una marca: déjalo con ✓, escribe otro, o cierra la reunión y se queda. Participantes cuenta personas y no voces, y Persona 3 es la tercera persona de la reunión.",
        on: "macos" },
      { en: "The final summary of a meeting is written by itself even if a few seconds of audio were lost. It waits for you only when more than 30 seconds or 5% of the meeting is missing.",
        es: "El resumen final de una reunión se escribe solo aunque se pierdan unos segundos de audio. Solo espera a que lo pidas si faltan más de 30 segundos o del 5 % de la reunión.",
        on: "macos" },
      { en: "In the floating window, a tip goes away when you press its button, and aa | Aa marks the text that you see.",
        es: "En la ventana flotante, una ayuda se va al pulsar su botón, y aa | Aa marca el texto que ves.",
        on: "macos" },
      { en: "On a new device Meetings opens with no question: the meetings are always encrypted, and the first setup lets you turn on Touch ID if other people use the device. On yours the question goes off the next time that you unlock Meetings, and a notification takes you to the switch if you want it back.",
        es: "En un dispositivo nuevo Reuniones se abre sin preguntar: las reuniones siempre están cifradas, y la primera configuración te deja encender Touch ID si otras personas usan el dispositivo. En el tuyo se apaga la próxima vez que desbloquees Reuniones, y una notificación te lleva al interruptor por si la quieres de vuelta.",
        on: "macos" },
      { en: "While Meetings is locked, its settings say so and open it from there, and nobody can turn off Touch ID without unlocking first.",
        es: "Mientras Reuniones está bloqueada, sus ajustes lo dicen y la abren desde ahí, y nadie puede apagar Touch ID sin desbloquear antes.",
        on: "macos" },
      { en: "Copy the summary or the transcript of a meeting with the button beside its tabs.",
        es: "Copia el resumen o la transcripción de una reunión con el botón junto a sus pestañas.",
        on: "macos" },
      { en: "The suggested AI model for Meetings is now the newest version of its family that costs no more, without an update of the app. A job on the suggested model moves to the new one by itself, also with OpenRouter, and the bell tells you. In AI models, what you choose is saved at once, and Undo takes it back.",
        es: "El modelo de IA sugerido para Reuniones es ahora la última versión de su familia que no cuesta más, sin actualizar la app. Un trabajo con el modelo sugerido pasa solo al nuevo, también con OpenRouter, y la campana te avisa. En Modelos de IA, lo que eliges se guarda al momento, y Deshacer lo revierte.",
        on: "macos" },
      { en: "The bell keeps one notice for each thing and takes it back when it is no longer so. What only informs you shows below, in one line, and is not counted.",
        es: "La campana deja un solo aviso por tema y lo retira cuando deja de ser cierto. Lo que solo te informa sale debajo, en una línea, y no se cuenta." },
      { en: "Help lists every function and says where it works: Mac, Windows and Linux, what is pending and what is not possible.",
        es: "Ayuda tiene la lista de todas las funciones y dice dónde funciona cada una: Mac, Windows y Linux, lo que está pendiente y lo que no es posible." },
      { en: "Lazy Worker is on Windows: keep the device awake, open Claude and Codex with your own providers, and use the terminal and the internet of your Mac. Help says what Windows does not do yet.",
        es: "Lazy Worker está en Windows: mantén el dispositivo despierto, abre Claude y Codex con tus propios proveedores y usa la terminal y el internet de tu Mac. Ayuda dice qué no hace Windows todavía.",
        on: "windows" },
      { en: "Your Mac can control this device: in Devices, press Connect a device, choose Let another control this one and type the code on the Mac. It turns tools on and off, runs the actions that you saved here and, when you allow it, opens a PowerShell terminal. You choose here what it can do.",
        es: "Tu Mac puede controlar este dispositivo: en Dispositivos, pulsa Conectar un dispositivo, elige Que otro controle este y escribe el código en el Mac. Desde ahí enciende y apaga herramientas, ejecuta las acciones que guardaste aquí y, cuando lo permites, abre una terminal de PowerShell. Tú eliges aquí qué puede hacer.",
        on: "windows" },
      { en: "Control a Windows device from this one: pair it with the code that it shows, and use its tools, its saved actions and its PowerShell terminal. Windows opens the connection, so it needs no SSH server and no open port, and this device needs Remote access on.",
        es: "Controla un dispositivo con Windows desde este: emparéjalo con el código que muestra y usa sus herramientas, sus acciones guardadas y su terminal de PowerShell. Windows abre la conexión, así que no necesita un servidor SSH ni un puerto abierto, y este dispositivo necesita el Acceso remoto encendido.",
        on: "macos" },
      { en: "Lazy Worker is on Ubuntu 26.04, with every tool: Boards and Annotate screen, Meetings with live text and voices, keep the device awake, Claude and Codex with your own providers, and Quick launcher from any app.",
        es: "Lazy Worker está en Ubuntu 26.04, con todas las herramientas: Pizarras y Anotar pantalla, Reuniones con texto en vivo y voces, mantener el dispositivo despierto, Claude y Codex con tus propios proveedores y el Buscador rápido desde cualquier app.",
        on: "linux" },
      { en: "Use this device and your Mac from each other: tools, terminal, files, messages, the screen and single apps in their own window. Turn on remote access in Devices › This device, and pair them with a code.",
        es: "Usa este dispositivo y tu Mac el uno desde el otro: herramientas, terminal, archivos, mensajes, la pantalla y apps sueltas en su propia ventana. Enciende el acceso remoto en Dispositivos › Este dispositivo y emparéjalos con un código.",
        on: "linux" },
      { en: "Pair a device with Ubuntu 26.04 and use it as you use another Mac: its tools, terminal, files, messages, screen and apps, in both directions.",
        es: "Empareja un dispositivo con Ubuntu 26.04 y úsalo como usas otro Mac: sus herramientas, terminal, archivos, mensajes, pantalla y apps, en los dos sentidos.",
        on: "macos" },
      { en: "In Quick launcher and in Search, Return on an app of another device that is already in a window here brings that window back, also when it is minimized. Close here is the button beside it.",
        es: "En el Buscador rápido y en Buscar, Enter sobre una app de otro dispositivo que ya está en una ventana aquí trae esa ventana al frente, también si está minimizada. Cerrar aquí es el botón de al lado.",
        on: "macos" },
      { en: "On a Mac and on Ubuntu, the windows of apps of your other devices open again by themselves after an update, a restart of either device or a lost connection, where you left them. Close one and it stays closed.",
        es: "En Mac y en Ubuntu, las ventanas de apps de tus otros dispositivos vuelven a abrirse solas tras una actualización, un reinicio de cualquiera de los dos dispositivos o una conexión perdida, donde las dejaste. Si cierras una, se queda cerrada." },
      { en: "When you use an app of this device from another one and then come back to this device, the app returns to your screen as soon as you move the pointer or type, where you had it, and you can use it at once. The other device shows In use, with Resume to take it again.",
        es: "Cuando usas una app de este dispositivo desde otro y vuelves a este, la app regresa a tu pantalla en cuanto mueves el puntero o escribes, donde la tenías, y puedes usarla de inmediato. El otro dispositivo muestra En uso, con Retomar para llevársela otra vez.",
        on: "macos" },
      { en: "Settings no longer moves by itself when you scroll down to the shortcut of the Quick launcher, and the keyboard stays on the suggested shortcut you reached. The light that marks a row goes away with its window.",
        es: "Ajustes ya no se mueve solo al bajar hasta el atajo del Buscador rápido, y el teclado se queda en el atajo sugerido al que llegaste. La luz que marca una fila se va con su ventana." },
      { en: "In a meeting, the tabs stay in place when you change to a shorter one, so a quick second click is no longer lost. What you type as Take notes without recording opens is kept.",
        es: "En una reunión, las pestañas se quedan en su sitio al pasar a una más corta, y un segundo clic rápido ya no se pierde. Lo que escribes mientras se abre Tomar notas sin grabar se conserva.",
        on: "macos" },
      { en: "Lock meetings always locks. What you were writing in a meeting is kept when Meetings locks by itself: it is saved, or offered again, after you unlock.",
        es: "Bloquear reuniones siempre bloquea. Lo que escribías en una reunión se conserva cuando Reuniones se bloquea sola: se guarda, o se te ofrece otra vez, después de desbloquear.",
        on: "macos" },
      { en: "A recording that you start by hand just as the countdown of a call ends is no longer replaced by the one of the call.",
        es: "Una grabación que empiezas a mano justo cuando termina la cuenta de una llamada ya no se reemplaza por la de la llamada.",
        on: "macos" },
      { en: "AI apps and Meetings leave through the internet of another device as soon as that device allows Use my internet, also when it does not lend you its providers.",
        es: "Las apps de IA y Reuniones salen por el internet de otro dispositivo en cuanto ese dispositivo permite Usar mi internet, aunque no te preste sus proveedores." },
      { en: "An AI app opens again where it sometimes failed at the last moment on a Mac, and when a Hub refuses a connection you see why.",
        es: "Una app de IA vuelve a abrirse donde a veces fallaba en el último momento en un Mac, y cuando un Hub rechaza una conexión ves por qué.",
        on: "macos" },
      { en: "In AI apps, the form of Another compatible provider opens again.",
        es: "En Apps de IA, el formulario de Otro proveedor compatible vuelve a abrirse.",
        on: "macos" },
      { en: "In Connect a device, the code field takes what you type at once. So do the name of a file that you rename and the command of an app in AI apps.",
        es: "En Conectar un dispositivo, el campo del código recibe de inmediato lo que escribes. También el nombre de un archivo que cambias y el comando de una app en Apps de IA.",
        on: "macos" },
      { en: "Lazy Worker uses much less of the processor while its window is open and nothing happens.",
        es: "Lazy Worker usa mucho menos procesador cuando su ventana está abierta y no pasa nada." },
      { en: "Meetings shows its title again after you unlock it, and its settings no longer say that it is locked when it is open.",
        es: "Reuniones muestra otra vez su título después de desbloquearlas, y sus ajustes ya no dicen que están bloqueadas cuando están abiertas.",
        on: "macos" },
      ...macos([
      { en: "Open Boards from Home to sketch on an infinite canvas, connect notes and shapes, and replay a diagram in drawing order. Boards save automatically in an encrypted library on this device, and you can export and import them as .lwboard files or turn handwriting into text.",
        es: "Abre Pizarras desde Inicio para dibujar en un lienzo infinito, conectar notas y figuras y reproducir un diagrama en el orden en que lo dibujaste. Las pizarras se guardan automáticamente en una biblioteca cifrada en este dispositivo, y puedes exportarlas e importarlas como archivos .lwboard o pasar tu escritura a mano a texto.",
        tool: "whiteboard" },
      { en: "Annotate screen lets you draw over your apps or just one area. Press Option+Shift+D to switch between drawing and using your apps. Capture any marks you want to keep before finishing.",
        es: "Anotar pantalla te permite dibujar sobre tus aplicaciones o solo en un área. Pulsa Opción+Mayús+D para alternar entre dibujar y usar tus aplicaciones. Antes de terminar, captura las marcas que quieras conservar." },
      { en: "While you share or record the screen, the icon, the window and live meetings stay hidden, and Quick launcher, drawing and boards now keep working when you ask for them. Settings › Permissions and privacy has its own section for it, with a switch for each exception. A result that needs the window says why it does not open and offers Turn off and open. The separate hide setting of Meetings is gone: if you had it on, Hide Lazy Worker is now on.",
        es: "Mientras compartes o grabas la pantalla, el icono, la ventana y las reuniones en vivo siguen ocultos, y el Buscador rápido, el dibujo y las pizarras ahora funcionan cuando los pides. Ajustes › Permisos y privacidad tiene su propia sección para esto, con un interruptor por excepción. Un resultado que necesita la ventana dice por qué no se abre y ofrece Apagar y abrir. El ajuste propio de Reuniones para ocultarse ya no existe: si lo tenías encendido, Ocultar Lazy Worker queda encendido." },
      { en: "Annotate screen has one bar for drawing and using your apps, with its shortcuts in view: Option+Shift+H hides or shows your marks and Option+Shift+X clears them at once, with Undo beside it. Esc goes back to your apps, and the less used tools are under More.",
        es: "Anotar pantalla tiene una sola barra para dibujar y para usar tus aplicaciones, con sus atajos a la vista: Opción+Mayús+H oculta o muestra tus marcas y Opción+Mayús+X las vacía al momento, con Deshacer al lado. Esc vuelve a tus aplicaciones, y las herramientas menos usadas están en Más." },
      { en: "In Boards and Annotate screen, colors, menus and notices open where no bar covers them, and follow the bar when you drag it.",
        es: "En Pizarras y Anotar pantalla, los colores, los menús y los avisos se abren donde ninguna barra los tapa, y siguen a la barra cuando la arrastras." },
      { en: "In Devices, the notice of an older version stays readable in a narrow window, with its button under the words: Update for one device, Update all for several. Its question no longer covers the sidebar, and each device keeps its whole name while it updates. Settings, Help and AI apps no longer draw words over each other when you resize the window.",
        es: "En Dispositivos, el aviso de una versión anterior se lee bien en una ventana estrecha, con su botón debajo del texto: Actualizar para un dispositivo, Actualizar todos para varios. Su pregunta ya no tapa la barra lateral, y cada dispositivo muestra su nombre completo mientras se actualiza. Ajustes, Ayuda y Apps de IA ya no dibujan unas palabras sobre otras al cambiar el tamaño de la ventana." },
      { en: "A window that opens from another one shows in front of it, such as the folders to share when you turn on Files for a device.",
        es: "Una ventana que se abre desde otra aparece delante, como la de las carpetas que compartes al encender Archivos para un dispositivo." },
      { en: "The sections of every tab of Settings fold, one open at a time. Each one says what it holds, or that something in it waits for you.",
        es: "Las secciones de todas las pestañas de Ajustes se pliegan, con una abierta a la vez. Cada una dice qué contiene, o que algo en ella te espera." },
      { en: "Lazy Worker starts quietly: after a restart of your device it opens as its icon in the menu bar, and after an update the window comes back only if it was open.",
        es: "Lazy Worker arranca en silencio: al reiniciar tu dispositivo se abre como su icono en la barra de menús, y después de una actualización la ventana vuelve solo si estaba abierta." },
      { en: "Quick launcher and Search take a misspelled word for the nearest one and say which above the results. The button that Return runs is filled and marked ↵, also Turn off; use Tab and Shift+Tab to move to another. Boards and Annotate screen are separate results.",
        es: "El Buscador rápido y Buscar toman una palabra mal escrita por la más parecida y dicen cuál encima de los resultados. El botón que ejecuta Intro se ve relleno y marcado con ↵, también Apagar; usa Tab y Mayús+Tab para pasar a otro. Pizarras y Anotar pantalla son resultados separados." },
      { en: "In Quick launcher and Search, what turns off, closes or stops something waits 3 seconds before it runs: its button turns into Cancel over a bar that fills, and Return again cancels it. If you close the search, it runs at once.",
        es: "En el Buscador rápido y en Buscar, lo que apaga, cierra o detiene algo espera 3 segundos antes de ejecutarse: su botón se convierte en Cancelar sobre una barra que se llena, y otro Intro lo cancela. Si cierras el buscador, se hace al momento." },
      { en: "Meetings can leave through a paired device or a Hub: press the connection button beside Record, choose one with Shared internet on, and the AI, the ChatGPT and Copilot sign-in and the model downloads all go through it. Each job says Via that device, and when the device is away the work waits instead of using this device's internet.",
        es: "Reuniones puede salir por un dispositivo emparejado o un Hub: pulsa el botón de conexión junto a Grabar, elige uno con Internet compartido encendido, y la IA, el inicio de sesión de ChatGPT y Copilot y las descargas de modelos salen por él. Cada trabajo dice Vía ese dispositivo, y si el dispositivo no está, el trabajo espera en vez de usar el internet de este." },
      { en: "Shared slides no longer need a 3 GB model on this device: a model that reads images, chosen under AI models in For the slides (Claude Haiku 5.5 found the slide in 20 of 21 real windows), finds the shared area. Only a small copy of the window leaves, at most 512 pixels on a side and once per real change, with faces and people covered on this device first, and the face check here still looks at every picture before it is kept. Qwen3-VL is deleted from the device.",
        es: "Las diapositivas compartidas ya no necesitan un modelo de 3 GB en este dispositivo: un modelo que lee imágenes, elegido en Modelos de IA, en Para las diapositivas (Claude Haiku 5.5 encontró la diapositiva en 20 de 21 ventanas reales), encuentra el área compartida. Solo sale una copia pequeña de la ventana, de 512 píxeles como máximo por lado y una vez por cambio real, con las caras y las personas tapadas antes en este dispositivo, y la revisión de caras de aquí sigue mirando cada foto antes de guardarla. Qwen3-VL se borra del dispositivo." },
      { en: "Meetings ships no summary model: choose your ChatGPT or Copilot plan, a provider with your key (OpenRouter has its own row), or your own Ollama or LM Studio. Recording and transcription work before you choose, a dot in the sidebar leads to the choice, and the meetings that waited are summarized after it. A model of your own server that reads too little or does not write text says why and cannot be chosen, and the app can turn the server on and off by itself.",
        es: "Reuniones no trae ningún modelo de resumen: elige tu plan de ChatGPT o Copilot, un proveedor con tu clave (OpenRouter tiene su propia fila) o tu propio Ollama o LM Studio. Grabar y transcribir funcionan antes de elegir, un punto en la barra lateral lleva a la elección, y las reuniones que esperaron se resumen después. Un modelo de tu servidor que lee muy poco o no escribe texto dice por qué y no se puede elegir, y la app puede encender y apagar el servidor sola." },
      { en: "Models are chosen on their own AI models page: the job, the service with what is left of it, a search, the filters its list allows (free, included in your plan, with effort, or that work for the job), the price of each model in order, and the chosen one in full with what a 30-minute meeting would cost. With OpenRouter, Only zero data retention holds for every call.",
        es: "Los modelos se eligen en su propia página Modelos de IA: el trabajo, el servicio con lo que te queda, una búsqueda, los filtros que su lista permite (gratis, incluidos en tu plan, con esfuerzo o que sirven para el trabajo), el precio de cada modelo en orden, y el elegido completo con lo que costaría una reunión de 30 minutos. Con OpenRouter, Solo retención cero vale para cada llamada." },
      { en: "Live text, Summaries and Slides each have their own switch and a button that removes their model. Meetings settings has four tabs: what General had is now under AI.",
        es: "Texto en vivo, Resúmenes y Diapositivas tienen cada uno su interruptor y un botón para quitar su modelo. Ajustes de Reuniones tiene cuatro pestañas: lo que había en General está ahora en IA." },
      { en: "The Claude and Codex desktop apps say whether Lazy Worker opened them or they were opened outside. At open starts each one with Lazy Worker, and Force via Lazy Worker closes and reopens one that was opened outside its Shared internet connection.",
        es: "Las apps de escritorio de Claude y Codex dicen si las abrió Lazy Worker o se abrieron por fuera. Al abrir inicia cada una con Lazy Worker, y Forzar por Lazy Worker cierra y reabre la que se abrió fuera de su conexión de Internet compartido." },
      { en: "Regenerate summary can keep the new summary as a trial: it shows beside the current one, and Use this one replaces it or Discard keeps the current one.",
        es: "Regenerar resumen puede guardar el resumen nuevo como prueba: se ve junto al actual, y Usar este lo reemplaza o Descartar deja el actual." },
      { en: "On OpenRouter, Suggested marks the recommended models: GPT-6.2 Sol, Claude Sonnet 5.5 and Claude Haiku 5.5 for summaries, tested on real meetings, and Claude Haiku 5.5 and GPT-6 Luna for the live text. Each job keeps its own model on each service.",
        es: "En OpenRouter, Sugerido marca los modelos recomendados: GPT-6.2 Sol, Claude Sonnet 5.5 y Claude Haiku 5.5 para los resúmenes, probados con reuniones reales, y Claude Haiku 5.5 y GPT-6 Luna para el texto en vivo. Cada trabajo guarda su propio modelo en cada servicio." },
      { en: "Summaries tell what was agreed from what was only proposed, keep only the last word when the meeting changes something, find more tasks and open questions, and keep the figures. The title names the system or client of the meeting.",
        es: "Los resúmenes separan lo acordado de lo que solo se propuso, se quedan con la última palabra cuando la reunión cambia algo, encuentran más tareas y preguntas abiertas, y conservan las cifras. El título nombra el sistema o el cliente de la reunión." },
      { en: "The summary model that Meetings downloaded before (Gemma 4 E4B) is deleted to free its space. Search and shared screens keep their own models.",
        es: "El modelo de resumen que Reuniones descargaba antes (Gemma 4 E4B) se elimina para liberar su espacio. La búsqueda y las pantallas compartidas mantienen sus propios modelos." },
      { en: "Meetings tells you what it still needs in one strip under its title (what is ready, what downloads, You can record now, the microphone by name with Allow, and one line to choose who writes the summaries). It shows every time you open Meetings until nothing is missing, and Record is there once, not twice. A meeting opens with a compact header with its tasks on top. Confirm a suggested name with ✓ or ✕ at the speaker's first line, Stop asks in place, the end page keeps following a long summary, Try the microphone no longer asks you to unlock, and each option of Meetings prepares itself has an i that says in full what it does.", es: "Reuniones dice lo que aún le falta en una franja bajo su título (qué está listo, qué se descarga, Ya puedes grabar, el micrófono por su nombre con Permitir y una línea para elegir quién escribe los resúmenes). Aparece cada vez que abres Reuniones hasta que no falte nada, y Grabar está una sola vez, no dos. Una reunión abre con un encabezado compacto y sus tareas arriba. Confirma un nombre sugerido con ✓ o ✕ en la primera línea de quien habla, Detener pregunta en el mismo lugar, la página del final sigue un resumen largo, Probar micrófono ya no pide desbloquear y cada opción de Reuniones se prepara sola tiene una i que explica completo lo que hace." },
      { en: "At open in Home is a bolt, filled when it is on, so the power switch is the only switch in a row, and the first run asks Tell me when a meeting starts (on by default; it only asks), shows your Quick launcher shortcut with its keys and answers when you press it, and ends with a Permissions step where you can allow the microphone, system audio, screen recording, Accessibility and notifications up front (each explains first; nothing is asked by itself).", es: "Al abrir, en Inicio, es un rayo relleno cuando está activo, así el interruptor de encendido es el único de la fila, y el primer inicio pregunta Avisarme cuando empiece una reunión (activo por defecto; solo pregunta), muestra el atajo del Buscador rápido con sus teclas y responde cuando lo pulsas, y termina con un paso de Permisos donde puedes permitir el micrófono, el audio del sistema, la grabación de pantalla, Accesibilidad y las notificaciones desde el principio (cada uno explica primero; nada se pide solo)." },
      { en: "When a device you control is offline, its page stays, with one notice and Try again, and you can still choose what it may do here and what to lend it.",
        es: "Cuando un dispositivo que controlas está sin conexión, su página se queda, con un solo aviso y Reintentar, y aún puedes elegir qué puede hacer aquí y qué prestarle." },
      { en: "The end of a pairing stays open with what you can do next, and a wrong code says that the device accepts 3 tries per code. Where a control is off because only that device can turn it on, Ask for access leaves a note in its Mailbox. The pairing code copies in one click.",
        es: "El final de un emparejamiento se queda abierto con lo que puedes hacer después, y un código incorrecto dice que el dispositivo admite 3 intentos por código. Donde un control está apagado porque solo ese dispositivo puede encenderlo, Pedir acceso deja una nota en su Buzón. El código de emparejamiento se copia con un clic." },
      { en: "Permissions and privacy in one tab of Settings: every macOS permission has its row with what it is for and, where macOS tells without asking, whether it is allowed. Allow explains first, then asks. A tool that lacks a permission, such as Appear active or Meetings, says Permission missing with an Allow button beside it, and a recording that comes out silent says how to fix it.",
        es: "Permisos y privacidad en una sola pestaña de Ajustes: cada permiso de macOS tiene su fila con para qué sirve y, donde macOS lo dice sin preguntar, si está permitido. Permitir explica primero y luego pide. Una herramienta a la que le falta un permiso, como Parecer activo o Reuniones, dice Falta permiso con un botón Permitir al lado, y una grabación que sale en silencio dice cómo arreglarla." },
      { en: "Awake on one page: Keep awake and Appear active sit one under the other, each with a line that says what it does. Pick 30 min, 1 h, 2 h, 4 h or a time of your own, and choose the app to wait for by its name. Home and Quick launcher turn Keep awake on for 30 min or 1 h in one press. Each tool is one framed card with its own Session and Energy, side by side on a wide window.",
        es: "Mantener activo en una sola página: Mantener despierto y Parecer activo van uno bajo el otro, cada uno con una línea que dice qué hace. Elige 30 min, 1 h, 2 h, 4 h o un tiempo propio, y elige la app que esperar por su nombre. Inicio y el Buscador rápido encienden Mantener despierto 30 min o 1 h con una pulsación. Cada herramienta es una tarjeta con su propia Sesión y Energía, una junto a otra en una ventana ancha." },
      { en: "Keep the screen on is now a switch of its own in Keep awake. Stay awake only says when, On charger or Always, so you can keep the screen on just while the charger is connected. If you had Screen on, you now have Always with the switch on.",
        es: "Mantener la pantalla encendida es ahora un interruptor propio en Mantener despierto. Seguir despierto solo dice cuándo, Con cargador o Siempre, así que puedes dejar la pantalla encendida solo mientras el cargador está conectado. Si tenías Pantalla encendida, ahora tienes Siempre con el interruptor encendido." },
      { en: "With Stay awake with the lid closed set to On charger, this device no longer goes to sleep when macOS fails to say for a moment whether the charger is connected. The screen kept on with the charger holds the same way.",
        es: "Con Seguir despierto con la tapa cerrada en Con cargador, este dispositivo ya no entra en reposo cuando macOS falla un momento al decir si el cargador está conectado. La pantalla que se mantiene encendida con el cargador aguanta igual." },
      { en: "AI apps say what they are without opening anything: each card shows its desktop app and its tool in the terminal, with the connection written on the row. A desktop app that is open without that connection offers Close and reopen, and asks first. A tool that is not installed offers How to install. On a wide window the cards sit side by side instead of stretching across the page.",
        es: "Las Apps de IA dicen qué son sin abrir nada: cada tarjeta muestra su app de escritorio y su herramienta en la terminal, con la conexión escrita en la fila. Una app de escritorio abierta sin esa conexión ofrece Cerrar y reabrir, y pregunta antes. Una herramienta que no está instalada ofrece Cómo instalar. En una ventana ancha las tarjetas van una junto a otra en vez de estirarse por la página." },
      { en: "After you save a provider, Use with Claude Code (or Codex) opens the tool with it at once. You can also choose what to lend a device that is offline once it is back.",
        es: "Al guardar un proveedor, Usar con Claude Code (o Codex) abre la herramienta con él al instante. También puedes elegir qué prestar a un dispositivo sin conexión cuando vuelva." },
      { en: "The command that AI apps copies for Claude Code through Shared internet also works over SSH: when the Keychain is locked there, it first asks for the password of that device, so Claude Code finds your login.",
        es: "El comando que Apps de IA copia para Claude Code por Internet compartido también funciona por SSH: si allí el llavero está bloqueado, primero pide la contraseña de ese dispositivo, para que Claude Code encuentre tu sesión." },
      { en: "The first run has four steps: language and the rest (now with your Quick launcher shortcut, suggested shortcuts and a conflict check), Meetings, a new Keep awake step (Turn on when Lazy Worker opens, on by default, then For how long, Keep the screen on, Stay awake, and Stay awake with the lid closed, all applied to Awake when the setup closes; the lid asks for your administrator password once, after an explanation), and Permissions. A beta you install starts on the Beta channel, and the first step says so. Update all no longer reports a failure for a device that was already updating by itself.",
        es: "El primer inicio tiene cuatro pasos: idioma y lo demás (ahora con tu atajo del Buscador rápido, atajos sugeridos y una comprobación de conflictos), Reuniones, un paso nuevo de Mantener despierto (Encender al abrir Lazy Worker, encendido por defecto, y luego Cuánto tiempo, Mantener la pantalla encendida, Seguir despierto y Seguir despierto con la tapa cerrada, todo aplicado a Mantener activo al cerrar la configuración; la tapa pide tu contraseña de administrador una vez, tras una explicación) y Permisos. Una beta que instalas empieza en el canal Beta, y el primer paso lo dice. Actualizar todos ya no marca como fallido un dispositivo que ya se estaba actualizando solo." },
      { en: "When Lazy Worker opens a privacy pane of System Settings, a small guide floats beside it and says Turn on Lazy Worker. For Accessibility, Screen recording and Full Disk Access it shows a Lazy Worker tile to drag into the list; it closes by itself when the permission turns on. System audio now says Already asked after macOS has asked once, instead of guessing.",
        es: "Cuando Lazy Worker abre un panel de privacidad de Ajustes del Sistema, una guía pequeña flota a su lado y dice Enciende Lazy Worker. En Accesibilidad, Grabación de pantalla y Acceso total al disco muestra un icono de Lazy Worker para arrastrar a la lista; se cierra sola cuando el permiso se enciende. Audio del sistema ahora dice Ya pedido después de que macOS preguntó una vez, en vez de suponer." },
      { en: "Clearer views: each Awake tool is a titled card with its description, AI apps › Share says What you lend your devices and Your providers with a note each, and the pairing window is wide with two columns (the code and its facts on the left, What it may do here on the right) and no scrolling. A confirmation is now a small card beside its button, so nothing in the row moves.",
        es: "Vistas más claras: cada herramienta de Mantener activo es una tarjeta con título y descripción, Apps de IA › Compartir dice Lo que prestas a tus dispositivos y Tus proveedores con una nota cada uno, y la ventana de emparejar es ancha con dos columnas (el código y sus datos a la izquierda, Qué podrá hacer aquí a la derecha) y sin desplazarse. Una confirmación es ahora una tarjeta pequeña junto a su botón, así que nada de la fila se mueve." },
      { en: "Tips are never cut off: one that would leave the window or its pane slides back inside, or opens on the other side of its control.",
        es: "Los consejos ya no se cortan: el que saldría de la ventana o de su panel se desliza hacia dentro o se abre al otro lado de su control." },
      { en: "Menu bar: a tool on a timer shows its time left, Turn Off Selected turns off what you marked, and a tool that failed says needs attention.",
        es: "Barra de menús: una herramienta con temporizador muestra el tiempo que falta, Apagar selección apaga lo que marcaste, y una herramienta que falló dice requiere atención." },
      { en: "Help: every task of every tool, step by step, with pictures of the app that mark where to click. Open it from the sidebar, the ? of each view, or Quick launcher.",
        es: "Ayuda: cada tarea de cada herramienta, paso a paso, con imágenes de la app que marcan dónde pulsar. Ábrela desde la barra lateral, el ? de cada vista o el Buscador rápido." },
      { en: "A shorter guide: three cards per tool, each with Read more, and how far the tour is.",
        es: "Una guía más corta: tres tarjetas por herramienta, cada una con Leer más, y cuánto falta de la visita." },
      { en: "Home: first steps show only what applies to your device and each can be skipped. A tool waiting for a permission says so with Allow.",
        es: "Inicio: los primeros pasos muestran solo lo que vale para tu dispositivo y cada uno se puede omitir. Una herramienta que espera un permiso lo dice con Permitir." },
      { en: "One search that runs things: ⌘K in the panel and the Quick launcher now share the same rows and keys, so ⌘K also turns tools on and off, opens apps and runs actions. Rows are cleaner: a device is named only when it is another one, Return runs the main action, and ⌘Return shows it in Lazy Worker. Search says Search or run…",
        es: "Una sola búsqueda que ejecuta: ⌘K en el panel y el Buscador rápido comparten ahora las mismas filas y teclas, así que ⌘K también enciende y apaga herramientas, abre apps y ejecuta acciones. Las filas son más limpias: se nombra un dispositivo solo si es otro, Enter ejecuta la acción principal y ⌘Enter la muestra en Lazy Worker. La búsqueda dice Buscar o ejecutar…" },
      { en: "Files and Terminal each have a switch and a time of their own in the permissions of a device.",
        es: "Archivos y Terminal tienen cada uno su interruptor y su propio tiempo en los permisos de un dispositivo." },
      { en: "When Files or Terminal runs out, it turns off and the bell tells you.",
        es: "Cuando Archivos o Terminal vence, se apaga y la campana te avisa." },
      { en: "Skipping the setup no longer triggers a keychain question out of the blue: Lazy Worker explains it first, when something needs it.",
        es: "Omitir la configuración ya no lanza de golpe una pregunta del llavero: Lazy Worker la explica antes, cuando algo la necesita." },
      { en: "With no call in sight, Record starts with your microphone only. Deleting a provider that Meetings uses says so, and Later on an update stays quiet for that version.",
        es: "Sin ninguna llamada a la vista, Grabar parte solo con tu micrófono. Eliminar un proveedor que usa Reuniones lo avisa, y Más tarde en una actualización la calla para esa versión." },
      { en: "The / key on Home opens the tool options and goes to the search.",
        es: "La tecla / en Inicio abre las opciones de las herramientas y va a la búsqueda." },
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
      { en: "The page of each device says what you lend it: your internet, your providers and, one by one, each of them.",
        es: "La página de cada dispositivo dice lo que le prestas: tu internet, tus proveedores y, uno por uno, cada uno de ellos." },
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
      ])],
  },
];

/** The releases with a change for this system, and only those changes. */
const ownReleases: readonly Release[] = releases
  .map(release => ({ ...release, changes: release.changes.filter(({ on }) => !on || on === system.name) }))
  .filter(release => release.changes.length > 0);

/** The releases a user has not seen, from the one after `seen` up to the running one. */
export function releasesSince(seen: string | null, current: string): Release[] {
  return ownReleases.filter(({ version }) => isNews(version, seen, current));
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
  let shown: readonly Release[] = ownReleases;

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
    return own.length ? own : ownReleases.slice(0, 1);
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
    shown = only ?? ownReleases;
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
