import type { Message } from "../i18n/messages";
import { h, icon, setText } from "../ui/dom";
import { setHidden } from "../ui/motion";
import type { Bridge } from "./meeting-bridge";

/** Reading choices last as long as this window. A test never changes the next recording. */
export function floatReading(t: (key: Message) => string, bridge: Bridge, fail: () => void) {
  const button = (glyph: string, label: Message) =>
    h("button", { class: "float-button", type: "button", "aria-label": t(label), title: t(label) }, icon(glyph));
  const toggle = button("settings-2", "floatReading");
  const down = button("minus", "floatZoomOut");
  const up = button("plus", "floatZoomIn");
  const reset = h("button", { class: "float-zoom", type: "button", "aria-label": t("floatResetZoom"), title: t("floatResetZoom") });
  const amount = h("output");
  const slider = h("input", { type: "range", min: "0", max: "60", step: "5", value: "0", "aria-label": t("floatTransparency") });
  const panel = h("div", { class: "float-reading", id: "float-reading", role: "group", "aria-label": t("floatReading"), hidden: true },
    h("div", {}, t("floatTextSize"), down, reset, up),
    h("label", {}, t("floatTransparency"), amount, slider));
  const root = h("div", { class: "float-reading-anchor" }, toggle, panel);
  const show = (open: boolean) => {
    toggle.setAttribute("aria-expanded", String(open));
    panel.inert = !open;
    setHidden(panel, !open);
  };
  toggle.setAttribute("aria-controls", panel.id);
  show(false);
  toggle.onclick = () => show(panel.inert);
  document.addEventListener("pointerdown", event => {
    if (!panel.inert && !root.contains(event.target as Node)) show(false);
  });
  let zoom = 100;
  function scale(value: number) {
    zoom = Math.max(80, Math.min(180, value));
    document.documentElement.style.setProperty("--float-font", (14 * zoom / 100) + "px");
    setText(reset, zoom + "%");
    down.disabled = zoom === 80;
    up.disabled = zoom === 180;
  }
  down.onclick = () => scale(zoom - 10);
  up.onclick = () => scale(zoom + 10);
  reset.onclick = () => scale(100);
  scale(100);
  document.addEventListener("keydown", event => {
    if (event.key === "Escape" && !panel.inert) {
      show(false);
      toggle.focus();
    }
    if (!(event.metaKey || event.ctrlKey) || !["+", "=", "-", "0"].includes(event.key)) return;
    event.preventDefault();
    scale(event.key === "0" ? 100 : zoom + (event.key === "-" ? -10 : 10));
  });
  let applied = 0;
  let moving = false;
  const update = () => {
    amount.value = slider.value + "%";
    slider.setAttribute("aria-valuetext", amount.value);
  };
  update();
  slider.oninput = async () => {
    update();
    if (moving) return;
    moving = true;
    try {
      while (applied !== slider.valueAsNumber) {
        const next = slider.valueAsNumber;
        await bridge.setOpacity(100 - next);
        applied = next;
      }
    } catch {
      slider.valueAsNumber = applied;
      update();
      fail();
    } finally {
      moving = false;
    }
  };
  return root;
}
