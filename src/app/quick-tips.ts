import type { Message } from "../i18n/messages";
import { fill, setAttribute } from "../ui/dom";
import type { ToolId } from "./modules";

/** What Quick start turns on for each tool, in the words its tip uses. */
const quickNames: Partial<Record<ToolId, Message>> = {
  caffeinate: "caffeinate",
  activity: "activity",
  proxy: "proxyPassThrough",
};

const QUICK_TIPS = "[data-quick-start-hint], [data-quick-tip]";

export type QuickTipsHost = {
  translate(key: Message): string;
  startToolsOnLaunch(): boolean;
};

/** Keeps every Quick start control's tooltip in step with its checked (or pressed) state, startup setting, and current view. */
export function mountQuickTips(host: QuickTipsHost) {
  /**
   * What a Quick start control says: with a name, what happens to that thing, by whether it is marked (`on`), the
   * startup setting, and where the person is (in Inicio, "Turn on selected" is on the page).
   */
  function quickStartHint(name?: string, on = true): string {
    const launch = host.startToolsOnLaunch();
    if (!name) return host.translate(launch ? "quickStartOnLaunch" : "quickStartOnDemand");
    const key: Message = launch ? (on ? "quickTipOnLaunch" : "quickTipOffLaunch") : (on ? "quickTipOnDemand" : "quickTipOffDemand");
    const home = document.querySelector('[data-module-view="tools"]:not([hidden])') ? "" : host.translate("quickTipInHome");
    return fill(host.translate(key), { name, home });
  }

  /** Writes the tip of one Quick start control from what it shows now. A pill that says why it is off keeps that. */
  function writeQuickTip(node: HTMLElement): void {
    if (node.classList.contains("reason")) return;
    const input = node.querySelector<HTMLInputElement | HTMLButtonElement>("input, button");
    const tool = input?.dataset.toolInclude as ToolId | undefined;
    const toolName = tool && quickNames[tool];
    const labelled = input?.getAttribute("aria-labelledby")?.split(" ").pop();
    const name = node.dataset.quickName || (toolName ? host.translate(toolName) : labelled ? document.getElementById(labelled)?.textContent?.trim() : undefined);
    setAttribute(node, node.hasAttribute("data-quick-tip") ? "data-tip" : "data-quick-start-hint", quickStartHint(name, input instanceof HTMLButtonElement ? input.ariaPressed === "true" : input?.checked ?? true));
  }

  // A control whose module drew it since the last render, or whose switch just moved, says the truth when looked at.
  for (const type of ["pointerover", "focusin", "change"] as const) {
    document.addEventListener(type, event => {
      const node = event.target instanceof Element ? event.target.closest<HTMLElement>(QUICK_TIPS) : null;
      if (node) writeQuickTip(node);
    }, true);
  }

  return {
    quickStartHint,
    writeQuickTip,
    refreshAll(): void {
      for (const node of document.querySelectorAll<HTMLElement>(QUICK_TIPS)) writeQuickTip(node);
    },
  };
}
