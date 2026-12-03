import { type ProxyNetwork, type AccessLevel, desktop, type CapabilityId } from "../bridge/desktop";
import { levelChoice, levels } from "./device-capabilities";
import { type Message } from "../i18n/messages";
import { h, setText, note, icon, type Child, setAttribute, fill } from "../ui/dom";
import { hideNow, only, fadeText } from "../ui/motion";
import { settingRow as settingRowOf, switchControl, actionButton } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { resultPanel, connectVisual } from "../ui/success";
import { formatSession } from "../ui/time";
import type { AppWindow } from "../ui/windows";
import type { DevicesContext } from "./device-context";
import { RESULT_CLOSE } from "./device-context";

// Every name and text below comes from data that other devices will send, so it is only ever set as text.
/** The least time a loader shows, in milliseconds, so a fast answer never flashes it. */
const MIN_LOADING = 2000;
type Stage = "setup" | "open" | "done";
/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type PairingApi = {
  accessMissing: () => boolean;
  openPairWindow: (trigger: HTMLElement) => void;
  renderPairWindow: () => void;
  pairOverlay: AppWindow;
  syncTicker: () => void;
  renderHeaderActions: () => void;
};

export function mountAllowControl(ctx: DevicesContext): PairingApi {
  const { addButton, allowButton, host, t, capabilityWindow, registry, bind, overlayRow, codeFilter, seconds, settleIcons, deviceList, setTip, select } = ctx;

  const addTip = addButton.parentElement!;
  const allowTip = allowButton.parentElement!;
  const allowLabel = document.getElementById("allow-control-label")!;
  /** Whether this device must turn remote access on before another Mac can pair with it. */
  const accessMissing = (): boolean => {
    const remote = ctx.overview?.thisDevice.remoteAccess;
    return !remote || remote.remoteLogin === "off" || remote.userAllowed === false || remote.passwordLogin !== "blocked";
  };

  // ---- Pair a device: this device shows a code for ten minutes ----
  const pairWindow = document.getElementById("pair-device-window")!;
  const pairBody = document.getElementById("pair-device-body")!;
  const pairClose = document.getElementById("pair-device-close") as HTMLButtonElement;
  let stage: Stage = "setup";
  let shown: { code: string; account: string; expires: number } | undefined;
  let baseline = new Set<string>();
  let outcomeName: string | undefined;
  let opening = false;
  let openFailed = false;
  let reach: ProxyNetwork | undefined;
  /** What the new device may do: a level, which starts as the app offers it, and the screen, which starts off. */
  const grant: { level: AccessLevel | undefined; screen: boolean } = { level: undefined, screen: false };
  const pairingLevel = (): AccessLevel => grant.level ?? ctx.overview?.thisDevice.pairingLevel ?? { kind: "paired" };

  const levelHint = h("p", { class: "setting-note pair-permission-hint", id: "pair-permission-level" });
  /** Sends a change of the choices to the open window. The code and its time stay. */
  function applyGrant(): void {
    void desktop.setPairingPermissions({ level: pairingLevel(), screen: grant.screen }).catch(error => host.fail(error));
  }
  /** The list that Custom brings back in the pairing window: the last one chosen there, or the one the app offers. */
  let pairCustom: CapabilityId[] | undefined;
  const offeredCustom = (): CapabilityId[] => {
    const offered = ctx.overview?.thisDevice.pairingLevel;
    return offered?.kind === "custom" ? offered.capabilities : [];
  };
  const pairLevel = levelChoice(t, (kind, from) => {
    if (kind !== "custom") {
      grant.level = { kind };
      renderPairLevel();
      applyGrant();
      return;
    }
    const current = pairingLevel();
    const list = current.kind === "custom" ? current.capabilities : pairCustom ?? offeredCustom();
    const choose = (capabilities: CapabilityId[]): void => {
      pairCustom = capabilities;
      grant.level = { kind: "custom", capabilities };
      renderPairLevel();
      applyGrant();
    };
    if (current.kind !== "custom") choose(list);
    capabilityWindow.open(t("pairNewDevice"), registry(), list, from, choose);
  });
  // In the pairing window each option is as wide as its words, so the long Custom keeps one line.
  pairLevel.group.setAttribute("data-fit", "");
  pairLevel.group.setAttribute("aria-describedby", levelHint.id);
  const levelRow = h("div", { class: "pair-permission pair-level" },
    // The choice takes its own line under its label, so its three words keep their room in the narrow window.
    settingRowOf({ icon: "shield", label: bind(h("span"), "levelLabel") }),
    pairLevel.group, levelHint);
  function renderPairLevel(): void {
    const level = pairingLevel();
    pairLevel.show(level, registry().length, pairCustom ?? offeredCustom());
    setText(levelHint, t(levels.find(item => item.kind === level.kind)!.hint));
  }

  function permissionSwitch(iconName: string, label: Message, hint: Message) {
    const toggle = switchControl();
    const input = toggle.input;
    input.checked = grant.screen;
    input.addEventListener("change", () => {
      grant.screen = input.checked;
      applyGrant();
    });
    const row = overlayRow(iconName, label, "label", toggle.root);
    // The sentence sits under the switch, so the choice is made with it in view.
    const sentence = bind(h("p", { class: "setting-note pair-permission-hint" }), hint);
    input.setAttribute("aria-describedby", "pair-permission-screen");
    sentence.id = "pair-permission-screen";
    return { root: h("div", { class: "pair-permission" }, row.root, sentence), input };
  }
  const screenSwitch = permissionSwitch("monitor", "permScreen", "permScreenHint");
  const openLabel = h("span");
  const openButton = actionButton({ tone: "primary", icon: "lock-keyhole-open", label: openLabel });
  const openError = note(true);
  // Allow control opens the window at once. While it opens, this step is a loader in the middle of the window; when
  // it could not open, it says so with a way to try again.
  const loader = h("div", { class: "pair-loader", role: "status" },
    h("span", { class: "pair-loader-spin", "aria-hidden": "true" }, icon("loader-circle")), bind(h("p", { class: "setting-note" }), "pairOpening"),
    bind(h("p", { class: "setting-note pair-wait" }), "pairOpenWait"));
  const retry = h("div", { class: "pair-retry" }, openError.root, h("div", { class: "guide-actions" }, openButton));
  const setupStage = h("div", { class: "pair-step pair-setup" }, loader, retry);
  // The choices start at the safe default and can change while the code waits. The device that pairs gets the last one.
  const choices = h("div", { class: "pair-step" },
    h("div", { class: "device-subhead" }, bind(h("h3"), "pairPermissionsTitle")),
    levelRow, screenSwitch.root,
    bind(h("p", { class: "setting-note pair-hint" }), "pairShellNever"));

  const codeText = h("output", { class: "pair-code" });
  const codeHidden = bind(h("p", { class: "setting-note" }), "pairCodeHidden");
  const accountText = h("dd");
  const reachText = h("dd", { class: "pair-reach" });
  const timeText = h("span", { class: "pair-time" });
  const attemptsText = h("dd");
  const fact = (label: Message, ...value: Child[]) => [bind(h("dt"), label), ...value];
  const openStage = h("div", { class: "pair-step" },
    h("div", { class: "pair-code-box" },
      bind(h("p", { class: "setting-note" }), "pairCodeLabel"), codeText, codeHidden,
      bind(h("p", { class: "setting-note" }), "pairCodeCopyHint")),
    h("dl", { class: "pair-facts" },
      ...fact("pairAccountLabel", accountText), ...fact("pairReachLabel", reachText),
      ...fact("pairTimeLeft", h("dd", {}, timeText)), ...fact("pairAttemptsLeft", attemptsText)),
    choices);
  // The window has one way out: its close button, which also ends a pairing that waits, so no code waits unseen.

  const doneButton = actionButton({ tone: "primary", icon: "check", label: bind(h("span"), "pairDone") });
  // A pairing that worked shows the two devices connect and closes by itself. One that ended without a device stays.
  const pairResult = resultPanel({ visual: connectVisual(), actions: [doneButton], closeAfter: RESULT_CLOSE, close: () => pairOverlay.close() });
  /** The outcome the result shows now, so a new render does not play it again. */
  let resultShown: string | undefined;
  const doneStage = h("div", { class: "pair-step pair-result" }, pairResult.root);
  pairBody.append(setupStage, openStage, doneStage);

  /** Puts the choices back at the safe default, for the next window. */
  function resetGrant(): void {
    Object.assign(grant, { level: undefined, screen: false });
    screenSwitch.input.checked = false;
  }

  const pairOverlay = mountWindow(pairWindow, pairClose, { onClose: () => {
    if (ctx.overview?.thisDevice.pairing.open) {
      void desktop.closePairing().then(ctx.refresh, error => host.fail(error));
    }
    pairResult.stop();
    resultShown = undefined;
    stage = "setup";
    outcomeName = undefined;
    openFailed = false;
    // A window that stays open keeps what the person chose for it.
    if (ctx.overview?.thisDevice.pairing.open !== true) resetGrant();
    renderPairWindow();
  } });

  function ids(): Set<string> {
    return new Set((ctx.overview?.thisDevice.controllers ?? []).map(({ id }) => id));
  }

  function stageNode(): HTMLElement {
    return stage === "setup" ? setupStage : stage === "open" ? openStage : doneStage;
  }

  /** Shows the stage at once, before the window opens, so it never fades from the stage it closed on. */
  function placeStage(): void {
    for (const node of [setupStage, openStage, doneStage]) hideNow(node, node !== stageNode());
  }

  function renderPairWindow(): void {
    renderPairLevel();
    const state = ctx.overview?.thisDevice.pairing;
    if (state) {
      // While it opens, the loader keeps its least time; `startPairing` moves on to the code.
      if (stage === "setup" && state.open && pairOverlay.isOpen() && !opening) stage = "open";
      if (stage === "open" && !state.open && !opening) {
        // The window ended: its time ran out, the code was entered, or the attempts ran out.
        const added = (ctx.overview?.thisDevice.controllers ?? []).filter(({ id }) => !baseline.has(id));
        outcomeName = added.length ? added[added.length - 1].name : undefined;
        stage = "done";
      }
    }
    only([setupStage, openStage, doneStage], [stageNode()]);
    setText(openLabel, t("pairTryAgain"));
    only([loader, retry], [openFailed && !opening ? retry : loader]);
    openError.set(openFailed ? t("pairOpenFailed") : "");
    // While a code waits, the close button says that it also ends the pairing.
    const closeKey = stage === "open" ? "pairClosePairing" : "close";
    if (pairClose.dataset.label !== closeKey) pairClose.dataset.label = closeKey;
    setAttribute(pairClose, "aria-label", t(closeKey));
    if (state && stage === "open") {
      const current = shown && shown.expires === state.expires ? shown : undefined;
      setText(codeText, current ? codeFilter(current.code) : "");
      only([codeText, codeHidden], [current ? codeText : codeHidden]);
      setText(accountText, current?.account ?? ctx.overview?.thisDevice.account ?? "—");
      const names = [reach?.hostname, ...(reach?.addresses ?? [])].filter((name): name is string => Boolean(name));
      reachText.replaceChildren(...(names.length ? names.map(name => h("span", {}, name)) : [h("span", {}, "—")]));
      setText(timeText, formatSession((state.expires ?? 0) - seconds()));
      setText(attemptsText, String(state.attemptsLeft));
    }
    const outcome = stage !== "done" ? undefined : outcomeName === undefined ? t("pairEnded") : fill(t("pairPaired"), { name: outcomeName });
    if (outcome !== resultShown) {
      resultShown = outcome;
      if (outcome !== undefined) pairResult.show(outcome, outcomeName !== undefined);
    }
    settleIcons();
  }

  /** Pair opens the window at once with the safe default. The person changes the choices beside the code. */
  function openPairWindow(trigger: HTMLElement): void {
    const already = ctx.overview?.thisDevice.pairing.open === true;
    stage = already ? "open" : "setup";
    baseline = ids();
    openFailed = false;
    reach = undefined;
    void desktop.getProxyNetwork().then(network => {
      reach = network;
      renderPairWindow();
    }, () => undefined);
    placeStage();
    renderPairWindow();
    pairOverlay.open(trigger, pairClose);
    syncTicker();
    if (!already) void startPairing();
  }

  async function startPairing(): Promise<void> {
    if (opening) return;
    opening = true;
    openFailed = false;
    baseline = ids();
    resetGrant();
    renderPairWindow();
    // The loader shows at least `MIN_LOADING`, so a fast answer does not flash it.
    const [answer] = await Promise.allSettled([
      desktop.openPairing({ level: pairingLevel(), screen: grant.screen }),
      new Promise(resolve => window.setTimeout(resolve, MIN_LOADING)),
    ]);
    if (answer.status === "fulfilled") {
      shown = answer.value;
      stage = "open";
    } else {
      openFailed = true;
    }
    await ctx.refresh();
    opening = false;
    renderPairWindow();
  }

  openButton.addEventListener("click", () => { void startPairing(); });
  doneButton.addEventListener("click", () => pairOverlay.close());

  /** While a pairing window is open, the view asks the app once a second, so the countdown and the outcome stay true. */
  let ticker: number | undefined;
  function syncTicker(): void {
    const visible = !deviceList.closest("[hidden]");
    const needed = visible && (pairOverlay.isOpen() || ctx.overview?.thisDevice.pairing.open === true);
    if (needed && ticker === undefined) {
      ticker = window.setInterval(() => {
        if (deviceList.closest("[hidden]")) syncTicker();
        else void ctx.refresh();
      }, 1000);
    } else if (!needed && ticker !== undefined) {
      window.clearInterval(ticker);
      ticker = undefined;
    }
  }

  /** The two ways into pairing at the top of the view, each with its tip. Allow control needs remote access here. */
  function renderHeaderActions(): void {
    if (!ctx.overview) return;
    const needsTurnOn = accessMissing();
    const open = ctx.overview.thisDevice.pairing.open;
    fadeText(allowLabel, t(open ? "showCode" : "pairButton"));
    // Without remote access it stays on: it leads to the place that turns it on.
    setTip(allowTip, t(needsTurnOn ? "allowControlNeedsAccess" : "allowControlTip"));
    setAttribute(allowButton, "aria-label", t(needsTurnOn ? "allowControlNeedsAccess" : open ? "showCode" : "pairButton"));
    setTip(addTip, t("addDeviceTip"));
  }
  allowButton.setAttribute("aria-haspopup", "dialog");
  allowButton.addEventListener("click", () => {
    if (!accessMissing()) {
      openPairWindow(allowButton);
      return;
    }
    ctx.pairAfterAccess = true;
    select("this");
    ctx.revealAccess?.();
  });
  return { accessMissing, openPairWindow, renderPairWindow, pairOverlay, syncTicker, renderHeaderActions };
}
