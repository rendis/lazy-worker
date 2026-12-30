import { type ProxyNetwork, type AccessLevel, desktop } from "../bridge/desktop";
import { type DurationKind, type FilesConfig, type SensitiveId, type SensitiveRow, minutesFor, sensitiveGroup, sensitiveIds, sensitiveLabel, sensitiveRow } from "./device-sensitive";
import { permissionsPanel, sensitiveSummary } from "./device-permissions";
import { levelName } from "./level-words";
import { type Message } from "../i18n/messages";
import { h, setText, note, icon, setAttribute, fill } from "../ui/dom";
import { focusShown, hideNow, only, fadeText, setHidden } from "../ui/motion";
import { actionButton, copyButton, emptyState, settingRow } from "../ui/ui";
import { askKnown, rememberExplained, wasExplained } from "../ui/permission";
import { resultPanel, connectVisual } from "../ui/success";
import { formatSession } from "../ui/time";
import type { DevicesContext } from "./device-context";

// The half of Connect a device that lets another one control this one: it shows a code and says what that device may do.
// Every name and text below comes from data that other devices will send, so it is only ever set as text.
/** The least time a loader shows, in milliseconds, so a fast answer never flashes it. */
const MIN_LOADING = 2000;
type Stage = "access" | "setup" | "open" | "done";
/** The screens while a code waits: the code, what the new device may do, every permission, and how to reach this device. */
type Screen = "code" | "allowed" | "each" | "reach";
const screenTitles: Record<Screen, Message> = { code: "modeAllow", allowed: "permsWill", each: "permsFold", reach: "pairReachTitle" };
/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type PairingApi = {
  accessMissing: () => boolean;
  /** The screens of this half, for the window that holds them. */
  allowBody: HTMLElement;
  /** Shows this half and asks for a code, or keeps the one that waits. */
  startAllow: () => void;
  /** Leaves this half. A code that waits ends, so none waits unseen. */
  stopAllow: () => void;
  allowStage: () => Stage;
  /** The title of the screen that shows. */
  allowTitle: () => Message;
  /** Goes one screen back while a code waits. False when the code itself shows, so the window decides. */
  allowBack: () => boolean;
  renderPairWindow: () => void;
  syncTicker: () => void;
};

/** What the window says when it closed and nobody paired. */
const endedWords = { ended: "pairEnded", pairingKnownHere: "pairKnownHere", pairingKnownThere: "pairKnownThere" } as const;

export function mountAllowControl(ctx: DevicesContext): PairingApi {
  const { host, t, fileGrants, registry, bind, codeFilter, seconds, settleIcons, deviceList } = ctx;
  const store = ctx.sensitive;

  /** A device without an SSH server dials the one that controls it, so nothing here must be turned on first. */
  const dials = !desktop.system.can.remoteLogin;
  /** Whether this device must turn remote access on before another one can pair with it. */
  const accessMissing = (): boolean => {
    if (dials) return false;
    const remote = ctx.overview?.thisDevice.remoteAccess;
    return !remote || remote.remoteLogin === "off" || remote.userAllowed === false || remote.passwordLogin !== "blocked";
  };

  // ---- Pair a device: this device shows a code for ten minutes ----
  let stage: Stage = "setup";
  /** Whether the window shows this half now. */
  let active = false;
  let shown: { code: string; account: string; expires: number } | undefined;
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
  // Files and Terminal, as on the page of a device. The device does not exist here yet, so the choice waits and is given
  // at this device right after the pairing worked. They start off for every new device.
  let sensitive: Partial<Record<SensitiveId, DurationKind>> = {};
  let pairFiles: FilesConfig | undefined = store.lastFiles();
  function setSensitive(id: SensitiveId, kind: DurationKind | undefined): void {
    if (kind) sensitive[id] = kind; else delete sensitive[id];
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
  /** What the new device gets now, in the row that leads to the choice. */
  const allowedName = h("span");
  const allowedWords = h("span", { class: "setting-note" });
  const panel = permissionsPanel(t, {
    title: "permsWill", onList: () => showScreen("each"), sensitive: pairSensitive.root,
    onChange: level => {
      grant.level = level;
      renderPairLevel();
      applyGrant();
    },
    onMessages: () => {
      sensitive = {};
      renderPairLevel();
    },
  });

  function renderPairLevel(): void {
    const on = sensitiveIds.filter(id => sensitive[id] !== undefined);
    const words = sensitiveSummary(t, sensitiveIds.map(sensitiveLabel), on.map(sensitiveLabel));
    fadeText(allowedName, fill(t("pairMayDo"), { level: t(levelName(pairingLevel(), ctx.overview?.thisDevice.recommendedLevel, on.length > 0)) }));
    fadeText(allowedWords, words.charAt(0).toUpperCase() + words.slice(1));
    panel.update({
      level: pairingLevel(), offered: registry().map(({ id }) => id), recommended: ctx.overview?.thisDevice.recommendedLevel ?? { kind: "paired" },
      sensitive: on.length > 0, sensitiveWords: words,
    });
    pairSensitive.retranslate();
    for (const id of sensitiveIds) {
      const kind = sensitive[id];
      pairRows[id].set({ on: kind !== undefined, kind, files: id === "files" ? pairFiles : undefined });
    }
  }

  /** Gives the device that just paired what the person chose for it here, at this device, as its page would. */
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
  // While the code comes, this step is a loader in the middle of the window; when it could not come, it says so with a
  // way to try again.
  const loader = h("div", { class: "pair-loader", role: "status" },
    h("span", { class: "pair-loader-spin", "aria-hidden": "true" }, icon("loader-circle")), bind(h("p", { class: "setting-note" }), "pairOpening"),
    bind(h("p", { class: "setting-note pair-wait" }), "pairOpenWait"));
  const retry = h("div", { class: "pair-retry" }, openError.root, h("div", { class: "guide-actions" }, openButton));
  const setupStage = h("div", { class: "pair-step pair-setup" }, loader, retry);
  // Another device comes in through remote access, so with it off that goes first, with what it is and what the system asks.
  const accessLabel = h("span");
  const accessEnable = actionButton({ tone: "primary", icon: "shield-check", label: accessLabel });
  const accessStage = h("div", { class: "pair-step pair-result" }, emptyState({
    icon: "shield-check", title: bind(h("h2"), "allowAccessTitle"), text: bind(h("p", { class: "setting-note" }), "allowAccessWhy"), action: accessEnable,
  }));
  accessEnable.addEventListener("click", () => {
    void ctx.enableAccess(accessEnable).then(renderPairWindow);
    renderPairWindow();
  });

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
  const nameText = h("strong");
  const timeText = h("span", { class: "pair-time" });
  const attemptsText = h("span");
  // The first screen has only the code. What the new device may do, and how to reach this one, wait behind a row each, so
  // the window keeps its size. The choices can change while the code waits, and the device that pairs gets the last one.
  const stepRow = (glyph: string, label: HTMLElement, words: HTMLElement | undefined, to: Screen): HTMLElement => {
    const row = settingRow({ as: "button", icon: glyph, label, note: words, control: icon("chevron-right"), class: "step-row" });
    row.addEventListener("click", () => showScreen(to));
    return row;
  };
  const allowedRow = stepRow("shield", allowedName, allowedWords, "allowed");
  const codeScreen = h("div", { class: "pair-code-screen" },
    h("div", { class: "pair-code-box" },
      bind(h("p", { class: "setting-note" }), "pairCodeLabel"), codeLine, codeHidden,
      bind(h("p", { class: "setting-note" }), "pairCodeCopyHint"),
      // The other device finds one that dials by its name on this network. It needs no account and no address.
      dials && h("p", { class: "setting-note" }, bind(h("span"), "pairNameLabel"), " ", nameText),
      h("p", { class: "setting-note pair-facts-line" },
        h("span", {}, bind(h("span"), "pairTimeLeft"), " ", timeText), h("span", {}, bind(h("span"), "pairAttemptsLeft"), " ", attemptsText))),
    h("div", { class: "step-rows" }, allowedRow, !dials && stepRow("circle-help", bind(h("span"), "pairNotFound"), undefined, "reach")));
  const reachScreen = h("div", {},
    bind(h("p", { class: "setting-note" }), "pairReachWhy"),
    h("dl", { class: "pair-facts" }, bind(h("dt"), "pairAccountLabel"), accountText, bind(h("dt"), "pairReachLabel"), reachText));
  const screens: Record<Screen, HTMLElement> = { code: codeScreen, allowed: panel.root, each: panel.list!, reach: reachScreen };
  const openStage = h("div", { class: "pair-step pair-open" }, ...Object.values(screens));
  let screen: Screen = "code";
  function showScreen(next: Screen): void {
    screen = next;
    only(Object.values(screens), [screens[next]]);
    ctx.renderConnect();
  }
  function allowBack(): boolean {
    if (stage !== "open" || screen === "code") return false;
    const back = screen === "each" ? "allowed" : "code";
    showScreen(back);
    if (back === "code") focusShown(allowedRow);
    return true;
  }

  const doneButton = actionButton({ icon: "check", label: bind(h("span"), "pairDone") });
  // What the person here can do now with the device that paired. The window stays until the person is done.
  const adjustButton = actionButton({ tone: "primary", icon: "shield", label: bind(h("span"), "pairAdjust") });
  // The device where the code was typed gives its own access, there. This one only says where, and then that it came.
  const mutualWords = h("span", { class: "setting-note" });
  const mutualRow = settingRow({ icon: "arrow-left-right", label: bind(h("span"), "relationMutual"), note: mutualWords, class: "mutual-row" });
  mutualRow.setAttribute("aria-live", "polite");
  const pairResult = resultPanel({ visual: connectVisual(), actions: [adjustButton, doneButton], next: mutualRow });
  /** The outcome the result shows now, so a new render does not play it again. */
  let resultShown: string | undefined;
  const doneStage = h("div", { class: "pair-step pair-result" }, pairResult.root);
  const stages: Record<Stage, HTMLElement> = { access: accessStage, setup: setupStage, open: openStage, done: doneStage };
  const allowBody = h("div", { class: "connect-half" }, ...Object.values(stages));

  /** Puts the choices back for the next window: the recommended permissions, never Files nor Terminal. */
  function resetGrant(): void {
    grant.level = ctx.overview?.thisDevice.recommendedLevel;
    sensitive = {};
    pairFiles = store.lastFiles();
    screen = "code";
  }

  function stopAllow(): void {
    if (!active) return;
    active = false;
    if (ctx.overview?.thisDevice.pairing.open) void desktop.closePairing().then(ctx.refresh, error => host.fail(error));
    resultShown = undefined;
    stage = "setup";
    outcomeName = undefined;
    outcomePeer = undefined;
    openFailed = false;
    resetGrant();
    syncTicker();
  }

  function renderPairWindow(): void {
    renderPairLevel();
    const state = ctx.overview?.thisDevice.pairing;
    // Remote access is on now, here or in the settings of the system: the code comes by itself.
    if (active && stage === "access" && !accessMissing()) {
      stage = "setup";
      void startPairing();
    }
    if (state) {
      // While it opens, the loader keeps its least time; `startPairing` moves on to the code.
      if (stage === "setup" && state.open && active && !opening) stage = "open";
      if (stage === "open" && !state.open && !opening) {
        // The window ended: its time ran out, the code was entered, or the attempts ran out.
        // Only the device that proved the code gets what was chosen here, never one that came to the list meanwhile.
        const added = ctx.overview?.thisDevice.controllers.find(({ id }) => id === state.paired);
        outcomeName = added?.name;
        outcomePeer = added?.id;
        stage = "done";
        if (added) void applySensitive(added.id);
      }
    }
    only(Object.values(stages), [stages[stage]]);
    fadeText(accessLabel, t(ctx.enabling ? "remoteAccessEnabling" : "remoteAccessEnable"));
    accessEnable.disabled = ctx.enabling;
    setAttribute(accessEnable, "aria-busy", String(ctx.enabling));
    setText(openLabel, t("pairTryAgain"));
    only([loader, retry], [openFailed && !opening ? retry : loader]);
    openError.set(openFailed ? t("pairOpenFailed") : "");
    ctx.renderConnect();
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
    const mine = ctx.overview?.devices.some(({ id }) => id === outcomePeer) === true;
    if (paired) fadeText(mutualWords, fill(t(mine ? "mutualCame" : "mutualThere"), { name: outcomeName ?? "" }));
    setHidden(mutualRow, !paired);
    const outcome = stage !== "done" ? undefined : outcomeName === undefined ? t(endedWords[state?.refused ?? "ended"]) : fill(t("pairPaired"), { name: outcomeName });
    if (outcome !== resultShown) {
      resultShown = outcome;
      if (outcome !== undefined) pairResult.show(outcome, outcomeName !== undefined);
    }
    settleIcons();
  }

  function startAllow(): void {
    const already = ctx.overview?.thisDevice.pairing.open === true;
    active = true;
    stage = already ? "open" : accessMissing() ? "access" : "setup";
    openFailed = false;
    reach = undefined;
    void desktop.getProxyNetwork().then(network => {
      reach = network;
      renderPairWindow();
    }, () => undefined);
    // The stage shows at once, so it never fades from the one this half was left on.
    for (const [name, node] of Object.entries(stages)) hideNow(node, name !== stage);
    screen = "code";
    for (const [name, node] of Object.entries(screens)) hideNow(node, name !== screen);
    renderPairWindow();
    syncTicker();
    if (stage === "setup") void startPairing();
  }

  async function startPairing(): Promise<void> {
    if (opening) return;
    opening = true;
    openFailed = false;
    // This device announces its code on the network, and macOS may ask for that. The first time says what for. The code
    // works without it: the other device then needs the address.
    if (desktop.system.name === "macos" && !wasExplained("localNetwork") && await askKnown("localNetwork", t)) rememberExplained("localNetwork");
    if (!active) {
      opening = false;
      return;
    }
    appliedFor = undefined;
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
    // The person left this half while the code came, so it does not wait unseen.
    if (!active) {
      if (answer.status === "fulfilled") void desktop.closePairing().then(ctx.refresh, () => undefined);
      return;
    }
    renderPairWindow();
  }

  openButton.addEventListener("click", () => { void startPairing(); });
  doneButton.addEventListener("click", () => ctx.addOverlay.close());
  // Adjust opens the page of the device that just paired, on what it may do here.
  adjustButton.addEventListener("click", () => {
    const peer = outcomePeer;
    ctx.addOverlay.close(false);
    if (peer) ctx.openPermissions(peer);
  });

  /** While a pairing window is open, the view asks the app once a second, so the countdown and the outcome stay true. */
  let ticker: number | undefined;
  function syncTicker(): void {
    const visible = !deviceList.closest("[hidden]");
    const needed = visible && (active || ctx.overview?.thisDevice.pairing.open === true);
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

  return { accessMissing, allowBody, startAllow, stopAllow, allowStage: () => stage, renderPairWindow, syncTicker,
    allowTitle: () => stage === "open" ? screenTitles[screen] : stage === "done" ? "addDevice" : "modeAllow", allowBack };
}
