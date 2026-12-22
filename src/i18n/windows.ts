import { messages, type Language, type Message } from "./messages";

/**
 * What a message says on Windows, where the one of `messages.ts` names something of macOS. Both languages have the same
 * keys, and `windows.test.ts` finds a message that Windows can show and that still names macOS.
 */
export const windowsMessages: Record<Language, Partial<Record<Message, string>>> = {
  en: {
    caffeinateDescription: "Stops your device from going to sleep during a download, a build or a call.",
    caffeinateUnsupported: "Keep awake is not available on this device.",
    providerKeyFailed: "Could not use the encrypted keys of this device. Try again.",
    providerEmpty: "Use Kimi, DeepSeek and others with Claude Code and Codex. Their key stays encrypted on this device. Start with “Add a provider”.",
    providerKeyNote: "Kept encrypted on this device. Never shown again.",
    providerKeyOptional: "Optional for a model on this device. Kept encrypted here.",
    settingsPermissions: "Privacy",
    permissionOpenSettings: "Open Windows Settings",
    notificationsSystem: "Also in Windows",
    notificationsAsk: "Windows does not show notifications of Lazy Worker yet.",
    notificationsBlocked: "Windows has the notifications of Lazy Worker turned off.",
    notificationsOpenSettings: "Open notification settings",
    loginLaunchDescription: "Opens in the notification area of the taskbar when you sign in to your device. The window stays closed.",
    sharingSummary: "What a recording or a shared screen does not show",
    sharingHideOn: "Another app that records or shares your screen does not get this in its picture. You keep seeing it.",
    sharingLimits: "Windows leaves the windows of Lazy Worker out of the picture. Its icon in the taskbar stays in view, and so do the notifications that Windows shows.",
    meetingsReasonSystem: "Windows cannot record meetings yet. It needs a Mac with macOS 14.2 or later.",
    secretStoreFailed: "The encrypted keys of this device did not answer.",
    secretStoreForeign: "Another user of this device left a key that this one cannot change.",
    mailboxReveal: "Show in File Explorer",
    filesDenied: "Windows does not let Lazy Worker use that.",
    shortcutInvalid: "Include Ctrl or Alt with a key (or use F1–F11).",
    shortcutInUse: "That shortcut is already in use by another app or Windows.",
    launcherConflictTag: "Windows",
    launcherConflictSystem: "{shortcut} is used by Windows. Click “Set shortcut” or pick a free suggestion.",
    guideLauncherText: "Press Alt+Shift+Space anywhere to find and run apps, tools and actions, without opening the panel.",
    guideTourEndText: "Open it any time with this button at the top right. Every step of every tool is in Help, in the sidebar.",
    guideAiCardProvidersText: "Your own key, kept encrypted on this device. Add one and use it right away.",
    guideDevicesText: "Pair your Mac and use it from here: its terminal, its tools and its internet, over an encrypted link.",
    guideDevicesCardControlText: "Turn its tools on and off, and open a terminal on it.",
  },
  es: {
    caffeinateDescription: "Evita que el dispositivo se duerma durante una descarga, una compilación o una llamada.",
    caffeinateUnsupported: "Mantener despierto no está disponible en este dispositivo.",
    providerKeyFailed: "No se pudieron usar las claves cifradas de este dispositivo. Inténtalo de nuevo.",
    providerEmpty: "Usa Kimi, DeepSeek y otros con Claude Code y Codex. Su clave queda cifrada en este dispositivo. Empieza con «Añadir un proveedor».",
    providerKeyNote: "Se guarda cifrada en este dispositivo. No se vuelve a mostrar.",
    providerKeyOptional: "Opcional para un modelo en este dispositivo. Se guarda cifrada aquí.",
    settingsPermissions: "Privacidad",
    permissionOpenSettings: "Abrir Configuración de Windows",
    notificationsSystem: "También en Windows",
    notificationsAsk: "Windows todavía no muestra las notificaciones de Lazy Worker.",
    notificationsBlocked: "Windows tiene apagadas las notificaciones de Lazy Worker.",
    notificationsOpenSettings: "Abrir la configuración de notificaciones",
    loginLaunchDescription: "Se abre en el área de notificaciones de la barra de tareas cuando inicias sesión en tu dispositivo. La ventana queda cerrada.",
    sharingSummary: "Lo que no sale en una grabación ni en una pantalla compartida",
    sharingHideOn: "Otra app que graba o comparte tu pantalla no recibe esto en su imagen. Tú lo sigues viendo.",
    sharingLimits: "Windows deja las ventanas de Lazy Worker fuera de la imagen. Su icono en la barra de tareas sigue a la vista, igual que las notificaciones que muestra Windows.",
    meetingsReasonSystem: "Windows todavía no puede grabar reuniones. Hace falta un Mac con macOS 14.2 o posterior.",
    secretStoreFailed: "Las claves cifradas de este dispositivo no respondieron.",
    secretStoreForeign: "Otro usuario de este dispositivo dejó una clave que este no puede cambiar.",
    mailboxReveal: "Mostrar en el Explorador de archivos",
    filesDenied: "Windows no deja que Lazy Worker use eso.",
    shortcutInvalid: "Usa Ctrl o Alt junto con otra tecla (o usa F1–F11).",
    shortcutInUse: "Ese atajo ya lo usa otra app o Windows.",
    launcherConflictTag: "Windows",
    launcherConflictSystem: "{shortcut} lo usa Windows. Haz clic en «Definir atajo» o elige una sugerencia libre.",
    guideLauncherText: "Pulsa Alt+Shift+Espacio en cualquier lugar para buscar y ejecutar apps, herramientas y acciones, sin abrir el panel.",
    guideTourEndText: "Ábrela cuando quieras con este botón, arriba a la derecha. Cada paso de cada herramienta está en Ayuda, en la barra lateral.",
    guideAiCardProvidersText: "Tu propia clave, guardada cifrada en este dispositivo. Añade una y úsala enseguida.",
    guideDevicesText: "Empareja tu Mac y úsalo desde aquí: su terminal, sus herramientas y su internet, por un enlace cifrado.",
    guideDevicesCardControlText: "Enciende y apaga sus herramientas, y abre una terminal en él.",
  },
};

/** Puts the words of Windows in the messages. It runs before any view reads them. */
export function useWindowsWords(): void {
  for (const language of ["en", "es"] as const) Object.assign(messages[language], windowsMessages[language]);
}
