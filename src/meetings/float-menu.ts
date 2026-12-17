/**
 * The ⋯ menu of the floating panel. It floats: it never changes the size or the place of the panel, so the pill keeps
 * its 46 points. In the app it shows in a small window of its own, a child of the panel (`floating-menu.html`,
 * `src-tauri/src/meetings/floating/menu.rs`); in a browser preview it is a layer over the page, placed at the button.
 * Either way it only shows: each choice goes to the panel (`MenuAction`), which carries it out and sends what the menu
 * shows again (`MenuState`).
 */
import { h, icon } from "../ui/dom";
import { mountPopover } from "../ui/menus";
import { setHidden } from "../ui/motion";
import { fillSegments, segmentsGroup, switchControl, type SegmentChoice } from "../ui/ui";
import type { Message } from "../i18n/messages";
import type { FloatingSize } from "./meeting-live";
import { SPEECH_MODELS, speechModelName, type SpeechEngine } from "./speech-model";

export type TextSize = "small" | "medium" | "large";

/** What the menu shows. `engines` are the speech models on this device; `actions` shows Open and Hide (not in a demo). */
export type MenuState = { size: FloatingSize; opacity: number; text: TextSize; engines: SpeechEngine[]; speech: SpeechEngine | null; liveFormat: boolean; actions: boolean };

/** A choice in the menu, which the panel carries out. */
export type MenuAction =
  | { kind: "size"; size: FloatingSize }
  | { kind: "opacity"; opacity: number }
  | { kind: "text"; text: TextSize }
  | { kind: "speech"; engine: SpeechEngine }
  | { kind: "liveFormat"; on: boolean }
  | { kind: "open" }
  | { kind: "hide" };

/** The ⋯ button, in points from the top left of the panel's page. */
export type MenuAnchor = { x: number; y: number; width: number; height: number };

/** How the panel reaches the menu window of the app. A browser preview has none and shows the menu in the page. */
export type MenuBridge = {
  open(anchor: MenuAnchor, state: MenuState): Promise<void>;
  update(state: MenuState): Promise<void>;
  close(): Promise<void>;
  listen(handlers: { action(action: MenuAction): void; closed(escape: boolean): void }): Promise<() => void>;
};

/** The sizes, from the smallest: the pill, the standard one and the expanded one. */
export const SIZES: readonly { size: FloatingSize; label: Message; glyph: string }[] = [
  { size: "minimal", label: "floatSizePill", glyph: "minus" },
  { size: "compact", label: "floatSizeStandard", glyph: "app-window" },
  { size: "expanded", label: "floatSizeExpanded", glyph: "columns-2" },
];

/** The reading sizes of the text of the panel, in pixels. They last as long as the window does. */
export const TEXT_SIZES: readonly { value: TextSize; label: Message; px: number }[] = [
  { value: "small", label: "floatTextSmall", px: 12 }, { value: "medium", label: "floatTextMedium", px: 13.5 }, { value: "large", label: "floatTextLarge", px: 16 },
];

export type FloatMenu = { root: HTMLElement; draw(state: MenuState): void };

/** Builds the rows of the menu. `act` gets each choice; the menu shows it at once and `draw` confirms it. */
export function floatMenu(t: (key: Message) => string, act: (action: MenuAction) => void): FloatMenu {
  let state: MenuState = { size: "compact", opacity: 100, text: "medium", engines: [], speech: null, liveFormat: false, actions: false };
  const choose = (action: MenuAction, next: Partial<MenuState>) => {
    draw({ ...state, ...next });
    act(action);
  };

  const head = (glyph: string, label: Message, ...end: HTMLElement[]) => h("div", { class: "float-menu-head" }, icon(glyph), h("span", {}, t(label)), ...end);

  const sizeGroup = segmentsGroup({ name: "view", label: t("floatSize"), icons: true, class: "float-menu-segments" });
  fillSegments(sizeGroup, { name: "view" }, SIZES.map((choice): SegmentChoice => ({ value: choice.size, label: t(choice.label), icon: choice.glyph })));
  sizeGroup.addEventListener("click", event => {
    const size = (event.target as Element).closest<HTMLElement>("[data-view]")?.dataset.view as FloatingSize | undefined;
    if (size && size !== state.size) choose({ kind: "size", size }, { size });
  });

  const amount = h("output", {});
  const slider = h("input", { type: "range", min: "20", max: "100", step: "1", value: "100", "aria-label": t("floatTransparency") });
  // While the person drags, an answer of the panel that is one step behind never pulls the knob back.
  let dragging = false;
  slider.addEventListener("pointerdown", () => { dragging = true; });
  slider.addEventListener("pointerup", () => { dragging = false; });
  slider.addEventListener("pointercancel", () => { dragging = false; });
  slider.addEventListener("input", () => choose({ kind: "opacity", opacity: slider.valueAsNumber }, { opacity: slider.valueAsNumber }));

  const textGroup = segmentsGroup({ name: "text", label: t("floatTextSize"), class: "float-menu-segments" });
  // Three letters A of growing size, each named for a screen reader: they fit on the line of the row.
  fillSegments(textGroup, { name: "text" }, TEXT_SIZES.map((choice): SegmentChoice => ({
    value: choice.value, label: [h("span", { class: "float-a", "data-step": choice.value, "aria-hidden": "true" }, "A")], attributes: { "aria-label": t(choice.label), title: t(choice.label) },
  })));
  textGroup.addEventListener("click", event => {
    const text = (event.target as Element).closest<HTMLElement>("[data-text]")?.dataset.text as TextSize | undefined;
    if (text && text !== state.text) choose({ kind: "text", text }, { text });
  });

  const speechGroup = segmentsGroup({ name: "speech", label: t("liveSpeechModel"), class: "float-menu-segments" });
  speechGroup.addEventListener("click", event => {
    const engine = (event.target as Element).closest<HTMLElement>("[data-speech]")?.dataset.speech as SpeechEngine | undefined;
    if (engine && engine !== state.speech) choose({ kind: "speech", engine }, { speech: engine });
  });
  const speechRow = h("div", { class: "float-menu-row", "data-row": "speech" }, head("audio-lines", "liveSpeechModel"), speechGroup);

  // Live correction: the words and the note share one column, so the note always starts where the words do, and the
  // cost stands out from the rest of the note.
  const hint = h("p", { class: "float-menu-hint", id: "float-menu-correction-hint" },
    h("span", {}, t("floatLiveCorrectionAbout")), " ", h("strong", { class: "float-menu-cost" }, t("floatLiveCorrectionCost")));
  const correction = switchControl({ attributes: { "aria-label": t("floatLiveCorrection"), "aria-describedby": hint.id } });
  correction.input.addEventListener("change", () => choose({ kind: "liveFormat", on: correction.input.checked }, { liveFormat: correction.input.checked }));
  const correctionRow = h("div", { class: "float-menu-row float-menu-switch-row" },
    icon("spell-check"), h("span", { class: "float-menu-label" }, t("floatLiveCorrection")), correction.root, hint);

  const footButton = (glyph: string, label: Message, action: MenuAction) => {
    const button = h("button", { type: "button", class: "float-menu-button" }, icon(glyph), h("span", {}, t(label)));
    button.addEventListener("click", () => act(action));
    return button;
  };
  const foot = h("div", { class: "float-menu-foot" }, footButton("external-link", "liveOpen", { kind: "open" }), footButton("eye-off", "floatHide", { kind: "hide" }));

  const root = h("div", { class: "float-menu", role: "group", "aria-label": t("floatMenu") },
    h("div", { class: "float-menu-row" }, head("app-window", "floatSize"), sizeGroup),
    h("div", { class: "float-menu-row" }, head("sun-medium", "floatTransparency", amount), slider),
    h("div", { class: "float-menu-row float-menu-inline" }, head("a-large-small", "floatTextSize"), textGroup),
    speechRow,
    correctionRow,
    foot);

  const press = (group: HTMLElement, key: string, value: string | null) => {
    for (const button of group.querySelectorAll<HTMLElement>(`[data-${key}]`)) button.setAttribute("aria-pressed", String(button.dataset[key] === value));
  };

  function draw(next: MenuState): void {
    state = next;
    press(sizeGroup, "view", state.size);
    if (!dragging) slider.value = String(state.opacity);
    amount.value = `${state.opacity} %`;
    slider.setAttribute("aria-valuetext", amount.value);
    press(textGroup, "text", state.text);
    // Only models that are on this device, and only when there is something to choose between.
    const shown = state.engines.length > 1;
    setHidden(speechRow, !shown);
    const key = state.engines.join();
    if (shown && speechGroup.dataset.engines !== key) {
      speechGroup.dataset.engines = key;
      fillSegments(speechGroup, { name: "speech" }, state.engines.map((engine): SegmentChoice => ({ value: engine, label: speechModelName(SPEECH_MODELS[engine]) })));
    }
    press(speechGroup, "speech", state.speech);
    correction.input.checked = state.liveFormat;
    setHidden(foot, !state.actions);
  }

  draw(state);
  return { root, draw };
}

/** The reading size of a choice, in pixels. */
export function textPixels(text: TextSize): number {
  return (TEXT_SIZES.find(choice => choice.value === text) ?? TEXT_SIZES[1]).px;
}

export type MenuHost = { isOpen(): boolean; refresh(): void; close(): void };

/**
 * Opens the menu from `trigger`: in its own window when the app gives one (`bridge`), or as a layer of the page that
 * stands at the button and stays inside the page. Neither changes the size of the panel.
 */
export function mountFloatMenu(trigger: HTMLElement, options: {
  t: (key: Message) => string;
  bridge?: MenuBridge;
  /** Where the layer of the page goes: outside the panel, so the panel's edges never cut it. */
  layer: HTMLElement;
  state(): MenuState;
  act(action: MenuAction): void;
  onOpen(): void;
  fail(): void;
  drawIcons(): void;
}): MenuHost {
  const { bridge } = options;
  if (!bridge) return pageMenu(trigger, options);
  let open = false;
  let sent = "";
  trigger.setAttribute("aria-haspopup", "true");
  trigger.setAttribute("aria-expanded", "false");
  const settle = (next: boolean) => {
    open = next;
    trigger.setAttribute("aria-expanded", String(next));
  };
  void bridge.listen({
    action: options.act,
    closed(escape) {
      settle(false);
      if (escape) trigger.focus({ preventScroll: true });
    },
  });
  const host: MenuHost = {
    isOpen: () => open,
    refresh() {
      if (!open) return;
      const state = options.state();
      const words = JSON.stringify(state);
      if (words === sent) return;
      sent = words;
      bridge.update(state).catch(() => undefined);
    },
    close() {
      if (!open) return;
      settle(false);
      bridge.close().catch(() => undefined);
    },
  };
  trigger.addEventListener("click", () => {
    if (open) {
      host.close();
      return;
    }
    settle(true);
    options.onOpen();
    const box = trigger.getBoundingClientRect();
    const state = options.state();
    sent = JSON.stringify(state);
    bridge.open({ x: box.left, y: box.top, width: box.width, height: box.height }, state).catch(() => {
      settle(false);
      options.fail();
    });
  });
  // A press anywhere else in the panel closes the menu. A press in another app closes it in the app (it loses the keyboard).
  document.addEventListener("pointerdown", event => {
    if (open && !trigger.contains(event.target as Node)) host.close();
  }, true);
  return host;
}

/** The browser preview: the menu is a layer of the page at the button, under it or above it, always inside the page. */
function pageMenu(trigger: HTMLElement, options: Parameters<typeof mountFloatMenu>[1]): MenuHost {
  const menu = floatMenu(options.t, action => {
    if (action.kind === "open" || action.kind === "hide") popover.close();
    options.act(action);
  });
  menu.root.dataset.layer = "";
  options.layer.append(menu.root);
  options.drawIcons();
  const place = () => {
    const at = trigger.getBoundingClientRect();
    const width = menu.root.offsetWidth;
    const height = menu.root.scrollHeight;
    const room = { below: innerHeight - at.bottom - 6 - 8, above: at.top - 6 - 8 };
    const above = height > room.below && room.above > room.below;
    menu.root.toggleAttribute("data-above", above);
    const top = above ? Math.max(8, at.top - 6 - height) : Math.max(8, Math.min(at.bottom + 6, innerHeight - 8 - height));
    const left = Math.max(8, Math.min(at.right - width, innerWidth - 8 - width));
    menu.root.style.setProperty("top", `${top}px`);
    menu.root.style.setProperty("left", `${left}px`);
  };
  const popover = mountPopover(trigger, menu.root, {
    onOpen() {
      options.onOpen();
      menu.draw(options.state());
      queueMicrotask(place);
    },
  });
  return {
    isOpen: popover.isOpen,
    refresh() {
      if (popover.isOpen()) menu.draw(options.state());
    },
    close: popover.close,
  };
}
