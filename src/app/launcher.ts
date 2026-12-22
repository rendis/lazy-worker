import "../ui/palette.css";
import "./launcher.css";
import { listen } from "@tauri-apps/api/event";
import {
  AppWindow,
  ArrowUpRight,
  BookOpen,
  Check,
  Coffee,
  Copy,
  ExternalLink,
  EyeOff,
  FileText,
  Globe,
  Laptop,
  LayoutGrid,
  LoaderCircle,
  Mic,
  Monitor,
  MousePointer2,
  PanelTop,
  Pause,
  PenTool,
  Play,
  Plus,
  Power,
  Radio,
  RefreshCw,
  Search,
  Server,
  Sparkles,
  Square,
  Terminal,
  Timer,
  TriangleAlert,
  X,
  Zap,
  createIcons,
} from "lucide";
import lazyWorkerLogo from "../assets/logo.png";
import { desktop, type LauncherSnapshot } from "../bridge/desktop";
import { meetingTitle } from "../bridge/meeting-title";
import { native } from "../bridge/preview/base";
import { messages, type Language, type Message } from "../i18n/messages";
import { h, icon, setIconRenderer } from "../ui/dom";
import { hideNow } from "../ui/motion";
import type { MeetingHit } from "./launcher-engine";
import { emptySnapshot, launcherHints, mountResults } from "./launcher-results";

const ICONS = {
  AppWindow,
  ArrowUpRight,
  BookOpen,
  Check,
  Coffee,
  Copy,
  ExternalLink,
  EyeOff,
  FileText,
  Globe,
  Laptop,
  LayoutGrid,
  LoaderCircle,
  Mic,
  Monitor,
  MousePointer2,
  PanelTop,
  Pause,
  PenTool,
  Play,
  Plus,
  Power,
  Radio,
  RefreshCw,
  Search,
  Server,
  Sparkles,
  Square,
  Terminal,
  Timer,
  TriangleAlert,
  X,
  Zap,
};
const ICON_ATTRS = { "aria-hidden": "true", "stroke-width": 1.75 };

function drawIcons(): void {
  createIcons({ icons: ICONS, attrs: ICON_ATTRS });
  for (const drawn of document.querySelectorAll("svg[data-lucide]")) drawn.removeAttribute("data-lucide");
}
setIconRenderer(drawIcons);

function resolveTheme(theme: "system" | "light" | "dark"): "light" | "dark" {
  if (theme === "light" || theme === "dark") return theme;
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

function applyTheme(theme: "system" | "light" | "dark"): void {
  const resolved = resolveTheme(theme);
  document.documentElement.dataset.theme = resolved;
  try {
    const savedGlass = localStorage.getItem("lazy-worker-glass");
    if (savedGlass) {
      const value = Number(savedGlass);
      if (Number.isFinite(value) && value >= 15 && value <= 98) {
        document.documentElement.style.setProperty("--glass-alpha", String(value / 100));
      }
    }
  } catch {
    // Keep default palette opacity.
  }
}

async function resolveLanguage(language: Language | "system"): Promise<Language> {
  if (language === "en" || language === "es") return language;
  return desktop.getSystemLanguage();
}

export async function mountLauncher(root: HTMLElement): Promise<void> {
  const isPreview = !native;
  if (isPreview) document.documentElement.toggleAttribute("data-preview", true);

  let language: Language = "en";
  let themePref: "system" | "light" | "dark" = "system";
  const t = (key: Message): string => messages[language][key] ?? messages.en[key];

  async function syncViewer(): Promise<void> {
    try {
      const viewer = await desktop.getViewer();
      themePref = viewer.theme;
      applyTheme(themePref);
      language = await resolveLanguage(viewer.language);
      document.documentElement.lang = language;
    } catch {
      applyTheme("system");
    }
  }

  await syncViewer();

  const mediaDark = window.matchMedia("(prefers-color-scheme: dark)");
  mediaDark.addEventListener("change", () => applyTheme(themePref));

  let snapshot: LauncherSnapshot = isPreview
    ? (await import("./launcher-preview")).previewSnapshot()
    : emptySnapshot();

  let meetingHits: MeetingHit[] = [];
  let meetingSerial = 0;
  let meetingTimer: number | undefined;
  let feedbackTimer: number | undefined;
  let busy = false;

  // --- Build DOM ---------------------------------------------------------------------------------------------------

  const input = h("input", {
    type: "text",
    class: "ln-input",
    autocomplete: "off",
    autocorrect: "off",
    autocapitalize: "off",
    spellcheck: "false",
    role: "combobox",
    "aria-autocomplete": "list",
    "aria-expanded": "true",
    "aria-controls": "ln-results",
  }) as HTMLInputElement;

  const searchIcon = h("span", { class: "ln-search-icon", "aria-hidden": "true" }, icon("search"));
  const syncBadge = h("span", { class: "ln-sync", "data-busy": "false", "aria-hidden": "true" }, icon("loader-circle"));
  const clearBtn = h("button", { type: "button", class: "ln-clear", tabindex: "-1" }, icon("x")) as HTMLButtonElement;
  hideNow(clearBtn, true);
  const escBtn = h("button", { type: "button", class: "ln-esc", tabindex: "-1" }, "Esc") as HTMLButtonElement;

  const head = h("div", { class: "ln-head" }, searchIcon, input, syncBadge, clearBtn, escBtn);

  const body = h("div", { class: "ln-body", id: "ln-results", role: "listbox" });
  const brand = h(
    "div",
    { class: "ln-brand", "data-tauri-drag-region": "" },
    h("img", { class: "ln-logo", src: lazyWorkerLogo, alt: "" }),
    h("span", { class: "ln-brand-name" }, "Lazy Worker"),
  );
  const feedbackIcon = h("span", { class: "ln-feedback-icon", "aria-hidden": "true" });
  const feedbackText = h("span", { class: "ln-feedback-text" });
  const feedbackDismiss = h("button", { type: "button", class: "ln-feedback-close", tabindex: "-1" }, icon("x")) as HTMLButtonElement;
  const feedbackActionWords = h("span");
  const feedbackAction = h("button", { type: "button", class: "ln-feedback-action", tabindex: "-1" }, icon("power"), feedbackActionWords) as HTMLButtonElement;
  hideNow(feedbackAction, true);
  const feedback = h("div", { class: "ln-feedback", role: "status", "aria-live": "polite" }, feedbackIcon, feedbackText, feedbackAction, feedbackDismiss);
  const feedbackSlot = h("div", { class: "ln-feedback-slot" }, feedback);
  hideNow(feedbackSlot, true);
  const footLeft = h("div", { class: "ln-foot-left", "data-tauri-drag-region": "" }, brand);
  const hints = launcherHints(t);
  const foot = h("div", { class: "ln-foot", "data-tauri-drag-region": "" }, footLeft, hints.root);

  root.replaceChildren(head, body, feedbackSlot, foot);
  drawIcons();

  function focusInput(): void {
    window.focus();
    input.focus({ preventScroll: true });
  }

  function updateChromeText(): void {
    input.placeholder = t("launcherPlaceholder");
    input.setAttribute("aria-label", t("launcherPlaceholder"));
    clearBtn.setAttribute("aria-label", t("notificationsClearYes"));
    escBtn.setAttribute("aria-label", t("close"));
    feedbackDismiss.setAttribute("aria-label", t("close"));
    hints.retranslate();
  }
  updateChromeText();

  function setFeedback(text: string, tone: "neutral" | "ok" | "error" = "neutral", autoClearMs = 0): void {
    window.clearTimeout(feedbackTimer);
    hideNow(feedbackAction, true);
    if (!text) {
      feedbackText.textContent = "";
      feedbackIcon.replaceChildren();
      hideNow(feedbackIcon, true);
      feedback.removeAttribute("data-tone");
      feedback.setAttribute("role", "status");
      feedback.setAttribute("aria-live", "polite");
      hideNow(feedbackSlot, true);
      scheduleResize();
      return;
    }
    // A result carries a mark: a check once it is done, a warning when it failed.
    const mark = tone === "ok" ? "check" : tone === "error" ? "triangle-alert" : undefined;
    feedbackIcon.replaceChildren(...(mark ? [icon(mark)] : []));
    hideNow(feedbackIcon, !mark);
    if (mark) drawIcons();
    feedbackText.textContent = text;
    if (tone === "neutral") feedback.removeAttribute("data-tone");
    else feedback.dataset.tone = tone;
    feedback.setAttribute("role", tone === "error" ? "alert" : "status");
    feedback.setAttribute("aria-live", tone === "error" ? "assertive" : "polite");
    hideNow(feedbackSlot, false);
    scheduleResize();
    if (autoClearMs > 0 && tone !== "error") {
      feedbackTimer = window.setTimeout(() => {
        setFeedback("");
      }, autoClearMs);
    }
  }

  /** What opens in the panel waits while the panel hides from a shared screen: why, where that changes, and the button that does it. */
  function sayPanelHidden(show: () => void): void {
    setFeedback(t("panelHiddenWhileSharing"));
    feedbackIcon.replaceChildren(icon("eye-off"));
    hideNow(feedbackIcon, false);
    feedbackActionWords.textContent = t("panelHiddenShow");
    feedbackAction.onclick = () => {
      setFeedback("");
      show();
    };
    hideNow(feedbackAction, false);
    drawIcons();
    scheduleResize();
  }

  const MAX_BODY_HEIGHT = 408;
  function measureHeight(): number {
    const headHeight = head.offsetHeight || 58;
    const feedbackHeight = feedbackSlot.hidden ? 0 : feedbackSlot.offsetHeight;
    const footHeight = foot.offsetHeight || 38;
    const bodyHeight = Math.min(body.scrollHeight, MAX_BODY_HEIGHT);
    return Math.ceil(headHeight + bodyHeight + feedbackHeight + footHeight + 2);
  }

  let resizeFrame: number | undefined;
  function scheduleResize(): void {
    if (!native) return;
    if (resizeFrame !== undefined) window.cancelAnimationFrame(resizeFrame);
    resizeFrame = window.requestAnimationFrame(() => {
      resizeFrame = undefined;
      const measured = measureHeight();
      if (measured > 0) void desktop.resizeLauncher(measured).catch(() => {});
    });
  }

  // The rows, their keys and their actions are the ones of Cmd+K in the panel (`launcher-results.ts`).
  const results = mountResults(body, input, {
    t,
    snapshot: () => snapshot,
    meetingHits: () => meetingHits,
    say: setFeedback,
    panelHidden: sayPanelHidden,
    busy: on => {
      busy = on;
      syncBadge.dataset.busy = String(snapshot.refreshing || busy);
    },
    refresh: () => refreshSnapshot(),
    close: async action => {
      // `openInApp` already hides the launcher before raising the main panel; other closing actions hide here.
      if (native && action.exec.kind !== "openInApp") await desktop.hideLauncher(action.restoresFocus);
    },
    drawn: () => {
      const hasQuery = input.value.length > 0;
      hideNow(clearBtn, !hasQuery);
      searchIcon.dataset.active = String(hasQuery);
      syncBadge.dataset.busy = String(snapshot.refreshing || busy);
      scheduleResize();
    },
  });
  const renderList = results.render;

  function scheduleMeetingSearch(): void {
    window.clearTimeout(meetingTimer);
    const token = ++meetingSerial;
    const query = input.value.trim();
    if (!query || query.length < 2 || !snapshot.meetings.vaultUnlocked) {
      if (meetingHits.length > 0) {
        meetingHits = [];
        renderList();
      }
      return;
    }
    meetingTimer = window.setTimeout(async () => {
      try {
        if (isPreview) return;
        const { hits } = await desktop.searchMeetings(query);
        if (token !== meetingSerial) return;
        const seen = new Set<string>();
        const next: MeetingHit[] = [];
        for (const { item, kind } of hits) {
          if (seen.has(item.id)) continue;
          seen.add(item.id);
          const place = kind === "transcript" ? t("docTranscript") : kind === "notes" ? t("docNotes") : t("meetings");
          next.push({ id: item.id, title: meetingTitle(item, t), subtitle: place });
          if (next.length >= 6) break;
        }
        meetingHits = next;
        renderList();
      } catch {
        // Vault may have locked in the meantime; ignore silently.
      }
    }, 150);
  }

  async function refreshSnapshot(): Promise<void> {
    if (isPreview) {
      renderList();
      return;
    }
    try {
      snapshot = await desktop.getLauncherSnapshot();
      if (snapshot.look) document.documentElement.dataset.look = snapshot.look;
      renderList();
    } catch {
      // Keep last known snapshot.
    }
  }

  // --- Events ------------------------------------------------------------------------------------------------------

  input.addEventListener("input", () => {
    results.reset();
    setFeedback("");
    renderList();
    scheduleMeetingSearch();
  });

  clearBtn.addEventListener("click", () => {
    input.value = "";
    meetingHits = [];
    results.reset();
    setFeedback("");
    renderList();
    focusInput();
  });

  function dismiss(): void {
    results.leave();
    if (native) void desktop.hideLauncher(true).catch(() => {});
    else {
      input.value = "";
      renderList();
    }
  }
  escBtn.addEventListener("click", dismiss);

  feedbackDismiss.addEventListener("mousedown", event => event.preventDefault());
  feedbackAction.addEventListener("mousedown", event => event.preventDefault());
  feedbackDismiss.addEventListener("click", () => {
    setFeedback("");
    focusInput();
  });

  head.addEventListener("mousedown", event => {
    const target = event.target as HTMLElement | null;
    if (target?.closest("button")) return;
    focusInput();
  });

  window.addEventListener("focus", () => {
    focusInput();
  });

  document.addEventListener("keydown", event => {
    if (event.isComposing) return;

    if (event.key === "Escape") {
      event.preventDefault();
      dismiss();
      return;
    }

    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "r") {
      event.preventDefault();
      if (native) {
        setFeedback(t("launcherRefreshing"), "neutral", 1500);
        void desktop.refreshLauncher().catch(() => {});
      }
      return;
    }

    if ((event.key === "ArrowDown" || event.key === "ArrowUp") && !feedbackSlot.hidden) {
      setFeedback("");
    }

    results.key(event);
  });

  if (native) {
    try {
      await listen<{ look?: "glass" | "blur" | "plain" }>("launcher-look", event => {
        if (event.payload?.look) document.documentElement.dataset.look = event.payload.look;
      });
      await listen("launcher-opened", () => {
        input.value = "";
        meetingHits = [];
        results.reset();
        // What waited ran after the launcher closed: if it failed, this is where to say it.
        if (feedback.dataset.tone !== "error") setFeedback("");
        focusInput();
        window.requestAnimationFrame(() => focusInput());
        window.setTimeout(() => focusInput(), 40);
        void syncViewer().then(() => {
          updateChromeText();
          return refreshSnapshot();
        });
      });
      await listen("launcher-closed", () => {
        results.leave();
        input.value = "";
        meetingHits = [];
        setFeedback("");
      });
      await listen("launcher-updated", () => {
        void refreshSnapshot();
      });
    } catch {
      // Never block initial render or dismissal if event subscriptions fail.
    }
  }

  await refreshSnapshot();
  if (native) {
    await desktop.resizeLauncher(measureHeight()).catch(() => {});
  }
  focusInput();
  if (native) await desktop.windowReady().catch(() => {});
}

const root = document.getElementById("launcher");
if (root) void mountLauncher(root);
