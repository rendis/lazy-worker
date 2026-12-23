import { system } from "../bridge/system";
import type { Message } from "../i18n/messages";
import { drawIcons, h, icon, setText } from "./dom";
import { actionButton, windowShell } from "./ui";
import { mountWindow, type AppWindow } from "./windows";

/**
 * What the app says before the system asks the person for something (Touch ID or a password, the screen, an
 * administrator password): what it asks, why, and what the system shows next. A permission is never asked out of the
 * blue; the system prompt comes only from the button of this window.
 */
export type PermissionAsk = {
  /** What opened it, which takes the focus back. */
  from?: HTMLElement;
  /** A Lucide name for what is asked, such as `fingerprint` or `monitor`. */
  glyph: string;
  title: string;
  /** Why the app needs it, in one or two plain sentences. */
  why: string;
  /** What the system shows when the person goes on, such as "macOS asks for Touch ID or your password." */
  next: string;
  /** The words of the one button, such as "Request access". */
  action: string;
};

let built: { window: AppWindow; title: HTMLElement; tile: HTMLElement; why: HTMLElement; next: HTMLElement; go: HTMLButtonElement; words: HTMLElement } | undefined;
let answer: ((go: boolean) => void) | undefined;

function settle(go: boolean): void {
  const resolve = answer;
  answer = undefined;
  built?.window.close();
  resolve?.(go);
}

function build() {
  const tile = h("span", { class: "permission-tile", "aria-hidden": "true" });
  const why = h("p", { class: "permission-why" });
  const next = h("p", { class: "setting-note permission-next" });
  const words = h("span");
  const go = actionButton({ tone: "primary", icon: "shield-check", label: [words] });
  const { root, section } = windowShell({
    id: "permission-window", class: "permission-window", title: "",
    body: [h("div", { class: "permission-body" }, tile, why, h("div", { class: "permission-next-line" }, icon("info"), next))],
    footer: h("footer", { class: "action-footer" }, h("span", { class: "action-spacer" }), go),
  });
  document.querySelector(".workspace")!.append(root);
  const title = section.querySelector<HTMLElement>("#permission-title")!;
  const close = section.querySelector<HTMLElement>("#permission-close")!;
  // Closing asks nothing: the person chose not to go on.
  const window = mountWindow(root, undefined, { dismiss: () => settle(false) });
  close.addEventListener("click", () => settle(false));
  go.addEventListener("click", () => settle(true));
  return { window, title, tile, why, next, go, words };
}

/** Shows what is asked and why, and resolves true when the person asks for it, false when they close the window. */
export function askPermission(ask: PermissionAsk): Promise<boolean> {
  built ??= build();
  // A window that was open for another ask answers no for it.
  answer?.(false);
  setText(built.title, ask.title);
  built.tile.replaceChildren(icon(ask.glyph));
  setText(built.why, ask.why);
  setText(built.next, ask.next);
  setText(built.words, ask.action);
  drawIcons();
  built.window.open(ask.from, built.go);
  return new Promise(resolve => { answer = resolve; });
}

/** The permissions that Lazy Worker explains before macOS asks, each with its one window. Settings and the place that needs it say the same words. */
const asks = {
  microphone: { glyph: "mic", title: "permMicTitle", why: "permMicWhy", next: "permMicNext" },
  systemAudio: { glyph: "audio-lines", title: "permAudioTitle", why: "permAudioWhy", next: "permAudioNext" },
  screenRecording: { glyph: "monitor", title: "permScreenTitle", why: "permScreenWhy", next: "permScreenNext" },
  notifications: { glyph: "bell", title: "permNotifyTitle", why: "permNotifyWhy", next: "permNotifyNext" },
  // Only a Mac calls it Accessibility. The others let an app move the pointer.
  accessibility: { glyph: system.name === "macos" ? "accessibility" : "mouse-pointer-2", title: "permAccessTitle", why: "permAccessWhy", next: "permAccessNext" },
  localNetwork: { glyph: "wifi", title: "permNetworkTitle", why: "permNetworkWhy", next: "permNetworkNext" },
  screenSharing: { glyph: "monitor-up", title: "permScreenShareTitle", why: "permScreenShareWhy", next: "permScreenShareNext" },
  files: { glyph: "folder-open", title: "permFilesTitle", why: "permFilesWhy", next: "permFilesNext" },
} as const satisfies Record<string, { glyph: string; title: Message; why: Message; next: Message }>;

export type KnownPermission = keyof typeof asks;

/** Explains one of the known permissions with its own words, and resolves true when the person asks for it. */
export function askKnown(kind: KnownPermission, translate: (key: Message) => string, from?: HTMLElement): Promise<boolean> {
  const ask = asks[kind];
  return askPermission({
    from, glyph: ask.glyph, title: translate(ask.title), why: translate(ask.why), next: translate(ask.next), action: translate("permissionRequest"),
  });
}

/**
 * Whether the window of a permission that macOS cannot report was already shown once on this device. The store holds a
 * fixed flag per permission, never a name or a text. Without storage the window shows again, which asks nothing.
 */
export function wasExplained(kind: KnownPermission): boolean {
  try {
    return localStorage.getItem(`lazy-worker-${kind}-explained`) === "1";
  } catch {
    return true;
  }
}

export function rememberExplained(kind: KnownPermission): void {
  try {
    localStorage.setItem(`lazy-worker-${kind}-explained`, "1");
  } catch {
    // Shown again next time.
  }
}
