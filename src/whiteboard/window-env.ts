/**
 * Synchronizes Lazy Worker language, theme, and glass look into the three native
 * Whiteboard windows (`whiteboard-board.html`, `whiteboard-overlay.html`, `whiteboard-controls.html`).
 */
import { desktop, type WhiteboardSnapshot } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { tr } from "./words";

/** Names the parts of the page itself (`data-label`) in the current language. */
function nameParts(): void {
  for (const node of document.querySelectorAll<HTMLElement>("[data-label]")) node.setAttribute("aria-label", tr(node.dataset.label as Message));
}

function resolveTheme(theme: "system" | "light" | "dark"): "light" | "dark" {
  if (theme === "light" || theme === "dark") return theme;
  return window.matchMedia?.("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

// The nonactivating native strip normally leaves keyboard focus on the Screen overlay.
export function nudgeScreenControls(event: KeyboardEvent, snapshot: WhiteboardSnapshot | null): boolean {
  const frame = snapshot?.controlsFrame;
  if (!frame || !snapshot.plan.controls.visible || !event.shiftKey || event.altKey || event.ctrlKey || event.metaKey) {
    return false;
  }
  const directions = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" } as const;
  const direction = directions[event.key as keyof typeof directions];
  if (!direction) return false;
  event.preventDefault();
  void desktop.resizeWhiteboardControls(frame.width, frame.height, direction);
  return true;
}

export function applyWhiteboardLook(look: WhiteboardSnapshot["look"]): void {
  if (look) {
    document.documentElement.dataset.look = look;
  }
}

export function installWhiteboardWindowEnv(onEnvChanged?: () => void): () => void {
  let themePref: "system" | "light" | "dark" = "system";

  async function refresh(): Promise<void> {
    try {
      const prefs = await desktop.getPreferences();
      themePref = prefs.theme ?? "system";
      let lang: "en" | "es" = "en";
      if (prefs.language === "es" || prefs.language === "en") {
        lang = prefs.language;
      } else {
        try {
          const sys = await desktop.getSystemLanguage();
          lang = sys === "es" ? "es" : "en";
        } catch {
          lang = navigator.language?.toLowerCase().startsWith("es") ? "es" : "en";
        }
      }
      const resolvedTheme = resolveTheme(themePref);
      const changed =
        document.documentElement.lang !== lang ||
        document.documentElement.dataset.theme !== resolvedTheme;
      document.documentElement.lang = lang;
      document.documentElement.dataset.theme = resolvedTheme;
      nameParts();
      if (changed) onEnvChanged?.();
    } catch {
      const fallbackLang = navigator.language?.toLowerCase().startsWith("es") ? "es" : "en";
      if (!document.documentElement.lang) document.documentElement.lang = fallbackLang;
      document.documentElement.dataset.theme = resolveTheme(themePref);
      nameParts();
    }
  }

  const media = window.matchMedia?.("(prefers-color-scheme: dark)");
  const onMedia = () => {
    if (themePref === "system") {
      document.documentElement.dataset.theme = resolveTheme("system");
      onEnvChanged?.();
    }
  };
  const onFocus = () => {
    void refresh();
  };

  media?.addEventListener("change", onMedia);
  window.addEventListener("focus", onFocus);
  void refresh();

  return () => {
    media?.removeEventListener("change", onMedia);
    window.removeEventListener("focus", onFocus);
  };
}
