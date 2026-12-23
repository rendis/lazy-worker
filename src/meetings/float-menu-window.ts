import "../ui/palette.css";
import "../ui/layout.css";
import "./floating.css";
// The words and the letters of this system.
import "../bridge/system";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { AppWindow, AudioLines, Columns2, ExternalLink, EyeOff, Minus, SpellCheck, SunMedium, ALargeSmall, createIcons } from "lucide";
import { setIconRenderer } from "../ui/dom";
import { mountSegments } from "../ui/segments";
import { messages, type Language, type Message } from "../i18n/messages";
import { floatMenu, type MenuState } from "./float-menu";

/**
 * The page of the menu window of the floating panel (`src-tauri/src/meetings/floating/menu.rs`). It reads what to show,
 * measures itself so the window takes its size at the ⋯ button, and hands each choice back to the panel. It fades in
 * once the window stands, and out when the app closes it (`meeting-menu-leave`). Escape closes it, and the panel gives
 * the focus back to its ⋯ button.
 */

const call = <T>(command: string, args?: object): Promise<T> => invoke<T>("dispatch", { request: { command, args } });
const ICONS = { ALargeSmall, AppWindow, AudioLines, Columns2, ExternalLink, EyeOff, Minus, SpellCheck, SunMedium };
function drawIcons(): void {
  createIcons({ icons: ICONS, attrs: { "aria-hidden": "true", "stroke-width": 1.75 } });
  for (const drawn of document.querySelectorAll("svg[data-lucide]")) drawn.removeAttribute("data-lucide");
}
setIconRenderer(drawIcons);

const query = new URLSearchParams(location.search);
const language: Language = query.get("lang") === "es" ? "es" : query.get("lang") === "en" ? "en" : navigator.language.startsWith("es") ? "es" : "en";
document.documentElement.lang = language;
const scheme = matchMedia("(prefers-color-scheme: dark)");
const theme = () => {
  document.documentElement.dataset.theme = scheme.matches ? "dark" : "light";
};
theme();
scheme.addEventListener("change", theme);
document.addEventListener("contextmenu", event => event.preventDefault());

const t = (key: Message): string => messages[language][key] ?? messages.en[key];
const menu = floatMenu(t, action => void call("floatingMenuAction", { action }).catch(() => undefined));
menu.root.dataset.window = "";
// The menu itself takes the focus when it shows, so Tab reaches its first control and Escape works at once.
menu.root.tabIndex = -1;
document.getElementById("float-menu")!.replaceChildren(menu.root);
drawIcons();

let shown = false;
let leaving = false;
/** Asks the app for a window of the menu's size at the button, then shows it the first time. */
async function fit(): Promise<void> {
  if (leaving) return;
  const placed = await call<{ above: boolean; height: number; plain: boolean }>("fitFloatingMenu", { width: menu.root.offsetWidth, height: Math.ceil(menu.root.scrollHeight) });
  menu.root.toggleAttribute("data-above", placed.above);
  menu.root.toggleAttribute("data-plain", placed.plain);
  if (shown) return;
  shown = true;
  requestAnimationFrame(() => {
    menu.root.setAttribute("data-open", "");
    menu.root.focus({ preventScroll: true });
  });
}

async function start(): Promise<void> {
  menu.draw(await call<MenuState>("getFloatingMenu"));
  mountSegments();
  await listen<MenuState>("meeting-menu-state", event => menu.draw(event.payload));
  await listen("meeting-menu-leave", () => {
    leaving = true;
    menu.root.removeAttribute("data-open");
  });
  document.addEventListener("keydown", event => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    void call("closeFloatingMenu", { escape: true }).catch(() => undefined);
  });
  // A hidden page hears no change of size on Linux, so the first size is told and not waited for.
  await fit();
  // A row that shows or hides (the speech model) changes the height: the window follows.
  new ResizeObserver(() => void fit().catch(() => undefined)).observe(menu.root);
}

void start().catch(() => void call("closeFloatingMenu", { escape: false }).catch(() => undefined));
