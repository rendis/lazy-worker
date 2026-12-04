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
    version: "1.0.0",
    date: "2026-12-03",
    changes: [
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
    ],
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
