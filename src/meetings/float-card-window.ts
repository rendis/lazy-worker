import "../ui/palette.css";
import "../ui/layout.css";
import "./floating.css";
// The words and the letters of this system.
import "../bridge/system";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { AudioLines, CircleDot, CircleHelp, Link2, Split, X, createIcons } from "lucide";
import { setIconRenderer } from "../ui/dom";
import { messages, type Language, type Message } from "../i18n/messages";
import { floatCard, type CardState } from "./float-card";

/**
 * The page of the window that asks about a call (`src-tauri/src/meetings/floating/card.rs`). It reads the question once,
 * measures itself so the window takes its size, and gives the answer to the recorder, which takes the window away
 * (`meeting-card-leave`). It keeps nothing in web storage. A browser opens it with `floating-card.html?kind=count`.
 */

const call = <T>(command: string, args?: object): Promise<T> => invoke<T>("dispatch", { request: { command, args } });
const ICONS = { AudioLines, CircleDot, CircleHelp, Link2, Split, X };
setIconRenderer(() => createIcons({ icons: ICONS, attrs: { "aria-hidden": "true", "stroke-width": 1.75 } }));

const query = new URLSearchParams(location.search);
const language: Language = query.get("lang") === "es" ? "es" : query.get("lang") === "en" ? "en" : navigator.language.startsWith("es") ? "es" : "en";
document.documentElement.lang = language;
const scheme = matchMedia("(prefers-color-scheme: dark)");
const theme = () => {
  document.documentElement.dataset.theme = query.get("theme") ?? (scheme.matches ? "dark" : "light");
};
theme();
scheme.addEventListener("change", theme);
document.addEventListener("contextmenu", event => event.preventDefault());

const t = (key: Message): string => messages[language][key] ?? messages.en[key];

/** The question of a browser preview: `?kind=ask|count|separate`, `?holds`, `?browser`. */
function sample(): CardState {
  const kind = query.get("kind");
  const holds = query.has("holds");
  return {
    key: query.has("browser") ? "chrome" : "teams", app: query.has("browser") ? "Google Chrome" : "Microsoft Teams", browser: query.has("browser"), kind: kind === "ask" || kind === "separate" ? kind : "count",
    holds, held: holds && query.get("holds") !== "untitled" ? "Daily Norte" : null, leftMs: 4000, totalMs: 5000,
  };
}

async function start(): Promise<void> {
  const native = isTauri();
  const card = floatCard(native ? await call<CardState>("getMeetingCard") : sample(), t, yes => {
    if (native) void call("answerMeetingPrompt", { record: yes }).catch(() => undefined);
    else leave();
  });
  const leave = () => {
    card.stop();
    card.root.removeAttribute("data-open");
  };
  document.getElementById("float-card")!.replaceChildren(card.root);
  createIcons({ icons: ICONS, attrs: { "aria-hidden": "true", "stroke-width": 1.75 } });
  if (native) {
    await listen("meeting-card-leave", leave);
    const placed = await call<{ plain: boolean }>("fitMeetingCard", { width: card.root.offsetWidth, height: card.root.offsetHeight });
    card.root.toggleAttribute("data-plain", placed.plain);
  }
  requestAnimationFrame(() => card.root.setAttribute("data-open", ""));
}

void start().catch(() => undefined);
