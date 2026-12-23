import { type ProxyNetwork, type AccessLevel, desktop, type CapabilityId } from "../bridge/desktop";
import { levelChoice, ownerChoice } from "./device-capabilities";
import { ownerOf, type OwnerLevels } from "./level-words";
import { type DurationKind, type FilesConfig, type SensitiveId, type SensitiveRow, minutesFor, sensitiveGroup, sensitiveIds, sensitiveRow } from "./device-sensitive";
import { type Message } from "../i18n/messages";
import { h, setText, note, icon, type Child, setAttribute, fill } from "../ui/dom";
import { hideNow, only, fadeText, setHidden } from "../ui/motion";
import { settingRow as settingRowOf, actionButton, copyButton } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { resultPanel, connectVisual } from "../ui/success";
import { formatSession } from "../ui/time";
import type { AppWindow } from "../ui/windows";
import type { DevicesContext } from "./device-context";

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
  const { addButton, allowButton, host, t, capabilityWindow, fileGrants, registry, bind, codeFilter, seconds, settleIcons, deviceList, setTip, select, openAdd } = ctx;
  const store = ctx.sensitive;

  const addTip = addButton.parentElement!;
  const allowTip = allowButton.parentElement!;
  const allowLabel = document.getElementById("allow-control-label")!;
  /** A device without an SSH server dials the one that controls it, so nothing here must be turned on first. */
  const dials = !desktop.system.can.remoteLogin;
  /** Whether this device must turn remote access on before another one can pair with it. */
  const accessMissing = (): boolean => {
    if (dials) return false;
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
  /** The device that paired, for the actions of the result. */
  let outcomePeer: string | undefined;
  let opening = false;
  let openFailed = false;
  let reach: ProxyNetwork | undefined;
  /** What the new device may do: a level, which starts as the app offers it. Screen is one capability of it. */
  const grant: { level: AccessLevel | undefined } = { level: undefined };
  const pairingLevel = (): AccessLevel => grant.level ?? ctx.overview?.thisDevice.pairingLevel ?? { kind: "paired" };

  /** Sends a change of the choices to the open window. The code and its time stay. */
  function applyGrant(): void {
    void desktop.setPairingPermissions({ level: pairingLevel() }).catch(error => host.fail(error));
  }
  /** The list that Custom brings back in the pairing window: the last one chosen there, or the one the app offers. */
  let pairCustom: CapabilityId[] | undefined;
  const offeredCustom = (): CapabilityId[] => {
    const offered = ctx.overview?.thisDevice.pairingLevel;
    return offered?.kind === "custom" ? offered.capabilities : [];
  };
  /** The two levels of "Is this device yours?", as this device offers them. Only the person here picks one; nothing a device sends does. */
  const offeredLevels = (): OwnerLevels | undefined => {
    const offered = ctx.overview?.thisDevice;
    return offered ? { recommended: offered.recommendedLevel, other: offered.pairingLevel } : undefined;
  };
  const recommendedList = (): CapabilityId[] | undefined => {
    const level = ctx.overview?.thisDevice.recommendedLevel;
    return level?.kind === "custom" ? level.capabilities : undefined;
  };
  const pairOwner = ownerChoice(t, who => {
    const levels = offeredLevels();
    if (!levels) return;
    const next = who === "mine" ? levels.recommended : levels.other;
    grant.level = next;
    pairCustom = next.kind === "custom" ? next.capabilities : undefined;
    renderPairLevel();
    applyGrant();
  });
  pairOwner.hint.id = "pair-owner-hint";
  pairOwner.group.setAttribute("aria-describedby", pairOwner.hint.id);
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
    // The window lists the capabilities only: the level and the sensitive permissions stay here, beside the code.
    capabilityWindow.open({ key: "pairing", name: t("pairNewDevice"), registry: registry(), custom: list }, from, {
      onChange: level => { if (level.kind === "custom") choose(level.capabilities); },
    });
  });
  pairLevel.hint.id = "pair-permission-level";
  pairLevel.group.setAttribute("aria-describedby", pairLevel.hint.id);
  const levelRow = h("div", { class: "pair-permission pair-level" },
    // The choice takes its own line under its label, so its three words keep their room in the narrow window.
    settingRowOf({ icon: "shield", label: bind(h("span"), "levelLabel") }),
    pairLevel.group, pairLevel.hint);
  const ownerRow = h("div", { class: "pair-permission pair-owner" },
    settingRowOf({ icon: "user-round", label: bind(h("span"), "ownerQuestion") }),
    pairOwner.group, pairOwner.hint);

  // Files and Terminal, as in the permissions window. The device does not exist here yet, so the choice waits and is
  // given at this device right after the pairing worked. They start off the first time, then as the last pairing left them.
  let sensitive: Partial<Record<SensitiveId, DurationKind>> = {};
  let pairFiles: FilesConfig | undefined;
  function resetSensitive(): void {
    pairFiles = store.lastFiles();
    sensitive = store.pairing();
    if (!pairFiles) delete sensitive.files;
  }
  resetSensitive();
  function setSensitive(id: SensitiveId, kind: DurationKind | undefined): void {
    if (kind) sensitive[id] = kind; else delete sensitive[id];
    store.setPairing(sensitive);
    renderPairLevel();
  }
  /** Chooses where Files reaches, for the device that pairs. Nothing is granted until it paired. */
  function chooseFiles(from: HTMLElement, kind: DurationKind): void {
    fileGrants.open({ name: t("pairNewDevice") }, from, {
      minutes: minutesFor(kind) ?? null, initial: pairFiles,
      onDone: config => {
        pairFiles = config;
        store.setLastFiles(config);
        setSensitive("files", kind);
      },
      onCancel: renderPairLevel,
    });
  }
  const pairRows = Object.fromEntries(sensitiveIds.map(id => [id, sensitiveRow(host, id, {
    onSwitch: (on, input) => {
      if (!on) return setSensitive(id, undefined);
      const kind = store.lastKind(id);
      if (id === "files" && !pairFiles) return chooseFiles(input, kind);
      setSensitive(id, kind);
    },
    onDuration: kind => {
      store.setLastKind(id, kind);
      setSensitive(id, kind);
    },
    onFolders: id === "files" ? from => chooseFiles(from, sensitive.files ?? store.lastKind("files")) : undefined,
  })])) as Record<SensitiveId, SensitiveRow>;
  const pairSensitive = sensitiveGroup(t, sensitiveIds.map(id => pairRows[id]));

  function renderPairLevel(): void {
    const level = pairingLevel();
    pairLevel.show(level, registry().length, pairCustom ?? offeredCustom(), recommendedList());
    const offered = offeredLevels();
    pairOwner.show(offered ? ownerOf(level, offered) : undefined, { n: recommendedList()?.length ?? 0, m: registry().length });
    pairSensitive.retranslate();
    for (const id of sensitiveIds) {
      const kind = sensitive[id];
      pairRows[id].set({ on: kind !== undefined, kind, files: id === "files" ? pairFiles : undefined });
    }
  }

  /** Gives the device that just paired what the person chose for it here, at this device, as the permissions window would. */
  let appliedFor: string | undefined;
  async function applySensitive(peer: string): Promise<void> {
    if (appliedFor === peer) return;
    appliedFor = peer;
    const chosen = { ...sensitive };
    const files = pairFiles;
    for (const id of sensitiveIds) {
      const kind = chosen[id];
      if (!kind) continue;
      const minutes = minutesFor(kind) ?? minutesFor("today")!;
      try {
        if (id === "shell") {
          const granted = await desktop.grantShell(peer, minutes);
          if (granted) store.granted(peer, id, granted.until, kind, false);
        } else if (files) {
          const granted = await desktop.grantFiles(peer, files.scope, files.folders, files.mode, minutes);
          store.granted(peer, id, granted.until, kind, false);
        }
      } catch (error) {
        host.fail(error);
      }
    }
    await ctx.refresh();
  }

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
    ownerRow,
    levelRow);

  const codeText = h("output", { class: "pair-code" });
  // One click copies the code, digits only, through the app's pasteboard (the web clipboard drops a click that waited).
  const codeCopy = copyButton({
    label: t("pairCodeCopy"), copied: () => t("pairCodeCopied"), class: "pair-code-copy",
    copy: () => shown ? desktop.copyText(shown.code.replace(/\D/g, "")) : Promise.reject(new Error("copyFailed")),
    onError: () => host.fail("copyFailed"),
  });
  const codeLine = h("div", { class: "pair-code-line" }, codeText, codeCopy.root);
  const codeHidden = bind(h("p", { class: "setting-note" }), "pairCodeHidden");
  const accountText = h("dd");
  const reachText = h("dd", { class: "pair-reach" });
  const nameText = h("dd");
  const timeText = h("span", { class: "pair-time" });
  const attemptsText = h("dd");
  const fact = (label: Message, ...value: Child[]) => [bind(h("dt"), label), ...value];
  // Two columns, so the whole step shows at once with no scrolling: the code and its facts on one side, what the new
  // device may do (whose it is, its access and the sensitive permissions) on the other.
  const openStage = h("div", { class: "pair-step pair-open" },
    h("div", { class: "pair-code-side" },
      h("div", { class: "pair-code-box" },
        bind(h("p", { class: "setting-note" }), "pairCodeLabel"), codeLine, codeHidden,
        bind(h("p", { class: "setting-note" }), "pairCodeCopyHint")),
      h("dl", { class: "pair-facts" },
        // The other device finds one that dials by its name on this network. It needs no account and no address.
        ...(dials ? fact("pairNameLabel", nameText) : [...fact("pairAccountLabel", accountText), ...fact("pairReachLabel", reachText)]),
        ...fact("pairTimeLeft", h("dd", {}, timeText)), ...fact("pairAttemptsLeft", attemptsText))),
    h("div", { class: "pair-choices-side" }, choices, pairSensitive.root));
  // The window has one way out: its close button, which also ends a pairing that waits, so no code waits unseen.

  const doneButton = actionButton({ icon: "check", label: bind(h("span"), "pairDone") });
  // What the person here can do now with the device that paired. The window stays until the person is done.
  const adjustButton = actionButton({ tone: "primary", icon: "shield", label: bind(h("span"), "pairAdjust") });
  const reverseButton = actionButton({ icon: "link", label: bind(h("span"), "pairReverse") });
  const reverseTitle = h("strong");
  const pairResult = resultPanel({
    visual: connectVisual(), actions: [adjustButton, doneButton],
    next: { icon: "arrow-left-right", title: reverseTitle, text: bind(h("span", { class: "setting-note" }), "pairReverseNote"), action: reverseButton },
  });
  /** The outcome the result shows now, so a new render does not play it again. */
  let resultShown: string | undefined;
  const doneStage = h("div", { class: "pair-step pair-result" }, pairResult.root);
  pairBody.append(setupStage, openStage, doneStage);

  /** Puts the choices back at the safe default, for the next window. */
  function resetGrant(): void {
    Object.assign(grant, { level: undefined });
    resetSensitive();
  }

  const pairOverlay = mountWindow(pairWindow, pairClose, { onClose: () => {
    if (ctx.overview?.thisDevice.pairing.open) {
      void desktop.closePairing().then(ctx.refresh, error => host.fail(error));
    }
    resultShown = undefined;
    stage = "setup";
    outcomeName = undefined;
    outcomePeer = undefined;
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
        outcomePeer = added.length ? added[added.length - 1].id : undefined;
        stage = "done";
        if (added.length) void applySensitive(added[added.length - 1].id);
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
      only([codeLine, codeHidden], [current ? codeLine : codeHidden]);
      // The tip follows the language, which can change while the window is open.
      if (!codeCopy.button.hasAttribute("data-copied")) codeCopy.setLabel(t("pairCodeCopy"));
      setText(nameText, ctx.overview?.thisDevice.name ?? "—");
      setText(accountText, current?.account ?? ctx.overview?.thisDevice.account ?? "—");
      const names = [reach?.hostname, ...(reach?.addresses ?? [])].filter((name): name is string => Boolean(name));
      reachText.replaceChildren(...(names.length ? names.map(name => h("span", {}, name)) : [h("span", {}, "—")]));
      setText(timeText, formatSession((state.expires ?? 0) - seconds()));
      setText(attemptsText, String(state.attemptsLeft));
    }
    const paired = stage === "done" && outcomeName !== undefined;
    setHidden(adjustButton, !paired);
    if (paired) setText(reverseTitle, fill(t("pairReverseTitle"), { name: outcomeName ?? "" }));
    setHidden(pairResult.next!, !paired);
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
      desktop.openPairing({ level: pairingLevel() }),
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
  // Adjust opens the window of what that device may do here, the one the list opens, for the device that just paired.
  adjustButton.addEventListener("click", () => {
    const peer = outcomePeer;
    pairOverlay.close(false);
    if (peer) ctx.openPermissions(peer, undefined, addButton);
  });
  // The other direction is the ordinary way in: Connect a device here, which finds that device once it shows its code.
  // Nothing is granted by this button, and that device decides at its own window.
  reverseButton.addEventListener("click", () => {
    pairOverlay.close(false);
    openAdd(addButton);
  });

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
    const isolated = ctx.overview.thisDevice.socket.error === "previewControlDisabled";
    allowButton.disabled = isolated;
    fadeText(allowLabel, t(open ? "showCode" : "pairButton"));
    // Without remote access it stays on: it leads to the place that turns it on.
    setTip(allowTip, t(isolated ? "previewControlDisabled" : needsTurnOn ? "allowControlNeedsAccess" : "allowControlTip"));
    setAttribute(allowButton, "aria-label", t(isolated ? "previewControlDisabled" : needsTurnOn ? "allowControlNeedsAccess" : open ? "showCode" : "pairButton"));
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
