import type { Language, Message } from "../i18n/messages";
import type { ToolId } from "./modules";
import { formatDay } from "../ui/time";
import { textLink } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { collapse, disclosureTrigger, h, icon, mountDisclosure } from "../ui/dom";
import { isNews, runningBeta } from "./versions";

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
      { en: "Lazy Worker updates itself. In Settings › About, choose Beta to get new features first, and Stable to go back at any time.",
        es: "Lazy Worker se actualiza solo. En Ajustes › Acerca de, elige Beta para recibir las novedades primero, y Estable para volver cuando quieras." },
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

/**
 * What's new in Settings > About: the row itself opens the changes of every version in place, with no button and no
 * window. The window of `mountChangelog` stays for the news that an update brings.
 */
function mountInlineChangelog(slot: HTMLElement, translate: (message: Message) => string, language: () => Language, version: () => string | undefined) {
  const list = h("div", { class: "changelog changelog-inline" });
  const trigger = disclosureTrigger([
    h("span", { class: "settings-text" },
      h("span", { class: "settings-title" }, icon("sparkles"), h("span", { "data-text": "whatsNew" }, translate("whatsNew"))),
      h("span", { class: "settings-switch-description", "data-text": "whatsNewDescription" }, translate("whatsNewDescription"))),
  ], { class: "settings-row whats-new-row", chevron: "end", attributes: { "data-local-only": "" } });
  const panel = collapse(list).root;
  panel.setAttribute("data-local-only", "");
  // A fold of the pane: no padding or hairline of its own while closed.
  panel.classList.add("settings-fold");
  slot.replaceWith(trigger, panel);
  function render(): void {
    list.replaceChildren(...sections(releases, language(), translate, version()));
  }
  mountDisclosure(trigger, panel, open => { if (open) render(); });
  return { render, list };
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

  const inline = mountInlineChangelog(document.getElementById("whats-new")!, translate, language, version);
  function render(): void {
    list.replaceChildren(...sections(shown, language(), translate, version()));
    inline.render();
  }

  const dialog = mountWindow(overlay, close, { onClose });
  for (const place of [list, inline.list]) {
    place.addEventListener("click", event => {
      const tool = (event.target as Element).closest<HTMLElement>("[data-open-tool]")?.dataset.openTool;
      if (!tool) return;
      if (dialog.isOpen()) dialog.close(false);
      document.querySelector<HTMLButtonElement>(`[data-view="${tool}"]`)?.click();
    });
  }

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
