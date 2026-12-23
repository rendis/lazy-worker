import { withScreen } from "./device-capabilities";
import { type RemoteLogEntry, type Controller, type SavedAction, type DevicesOverview, desktop, levelAllows } from "../bridge/desktop";
import { formatBytes } from "../bridge/files";
import { type Message, messages } from "../i18n/messages";
import { h, icon, note, collapse, setAttribute, fill, setText } from "../ui/dom";
import { fadeText, only, setHidden, enterNode, spotlight } from "../ui/motion";
import { infoTip, actionButton, tip, settingRow as settingRowOf, notice } from "../ui/ui";
import { formatCountdown, formatLogMoment } from "../ui/time";
import type { DevicesContext } from "./device-context";
import { type WarningItem } from "./device-context";

/** How often the log is read while its tab shows, in milliseconds. */
const logPoll = 3000;
/** The outcomes that the log shows in words. Any other one shows as it is. */
const logOutcomes: Record<string, Message> = {
  ok: "remoteOutcomeOk", notPermitted: "remoteOutcomeNotPermitted", localOnly: "remoteOutcomeLocalOnly",
  notPaired: "remoteOutcomeNotPaired", badRequest: "remoteOutcomeBadRequest", failed: "remoteOutcomeFailed",
  stopped: "remoteOutcomeStopped", idle: "remoteOutcomeIdle", timedOut: "remoteOutcomeTimedOut", skipped: "remoteOutcomeSkipped",
};
/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type ThisApi = {
  watchLog: (now?: boolean) => void;
  thisDeviceBody: () => { root: HTMLDivElement; update(data: DevicesOverview["thisDevice"]): void; };
};

export function mountThisDevice(ctx: DevicesContext): ThisApi {
  const { t, bind, iconButton, confirmAsk, setPermissions, list, host, controllerRow, warningRow, searchField, windows, tabBody, actionSignature, actionRow, deviceTabs, tabColumn, watchActions, setTip, seconds, filterActions, actionCount, deviceList, showsTab, smoothRow, requestMirrorAccess } = ctx;

  /** Set after Cut all access, until a device is paired again. Remote Login may still be on. */
  let afterCut = false;
  let logEntries: RemoteLogEntry[] = [];
  /** Changes when the entries or the language change, so a list that shows an older version draws again. */
  let logVersion = 0;
  let logTicker: number | undefined;

  function thisDeviceBody() {
    // With an SSH server, the others dial this device and its person turns that on here. Without one, this device dials
    // them, so nothing has to be turned on, and nothing here waits for a connection.
    const { remoteLogin } = desktop.system.can;
    const accessInfo = infoTip();
    const accessLabel = h("span", { class: "setting-label" }, t("remoteAccess"), " ", accessInfo);
    const warnIcon = h("span", { class: "access-icon", "data-kind": "warn" }, icon("triangle-alert"));
    const okIcon = h("span", { class: "access-icon", "data-kind": "ok" }, icon("check"));
    const accessMessage = h("span", {});
    const accessNote = h("p", { class: "setting-note access-note" }, warnIcon, okIcon, accessMessage);
    // After Cut all access, Remote Login may stay on. The note says so, and the button opens Sharing settings.
    const cutWords = h("span");
    const cutNote = h("p", { class: "setting-note access-note", role: "status", hidden: true }, cutWords);
    const enableLabel = h("span", {}, t("remoteAccessEnable"));
    const enable = actionButton({ tone: "primary", attributes: { "data-attention": "" }, icon: "power", label: enableLabel });
    // Each way to change remote access says in its tip what it does.
    const enableTip = tip({}, enable);
    const sharing = iconButton(t("openSharingSettings"), "square-arrow-out-up-right", "outlined");
    // Remote access turns off with one clear button, which asks first at the button.
    const disableLabel = bind(h("span"), "remoteAccessDisable");
    const disable = actionButton({ icon: "power", label: disableLabel });
    const passwords = { root: tip({}, disable), button: disable };
    // A Cancel clears only its own question: opening another question cancels this one after that one took `confirming`.
    const disableDetail = h("span");
    const passwordAsk = confirmAsk(bind(h("span"), "remoteAccessDisableConfirm"), t("remoteAccessDisableAccept"), () => { void ctx.disableAccess(); }, () => {
      if (ctx.confirming !== "passwords") return;
      ctx.confirming = undefined;
      ctx.render();
    }, { icon: "power", detail: disableDetail });
    const accessText = h("div", { class: "access-text" }, accessLabel, accessNote, cutNote);
    const access = {
      root: settingRowOf({
        icon: "shield-check", label: accessText, plain: true, class: "device-access",
        control: h("div", { class: "device-end" }, enableTip, sharing.root, passwords.root),
      }),
    };
    enable.addEventListener("click", () => { void ctx.enableAccess(enable); });
    sharing.button.addEventListener("click", () => { void ctx.openSharing(); });
    passwords.button.addEventListener("click", () => {
      ctx.confirming = "passwords";
      passwordAsk.open(passwords.button);
      ctx.render();
    });
    const screenInfo = infoTip();
    const screenLabel = h("span", { class: "setting-label" }, t("screenSharing"), " ", screenInfo);
    const screenWarn = h("span", { class: "access-icon", "data-kind": "warn" }, icon("triangle-alert"));
    const screenOk = h("span", { class: "access-icon", "data-kind": "ok" }, icon("check"));
    const screenMessage = h("span", {});
    const screenNote = h("p", { class: "setting-note access-note" }, screenWarn, screenOk, screenMessage);
    const screenEnableLabel = h("span", {}, t("screenSharingEnable"));
    const screenEnable = actionButton({ tone: "primary", attributes: { "data-attention": "" }, icon: "power", label: screenEnableLabel });
    // Where the switch is ours, the row turns it off too. A system that has its own leads to its settings.
    const screenDisable = actionButton({ icon: "power", label: bind(h("span"), "screenSharingDisable") });
    const screenSettings = iconButton(t("openSharingSettings"), "square-arrow-out-up-right", "outlined");
    // Right after Screen Sharing turns on, one button lets the device that controls this one open it.
    // With more than one such device, it leads to their list, where the person picks.
    const screenAllowLabel = h("span", { class: "screen-allow-label" });
    const screenAllow = actionButton({ tone: "primary", class: "screen-allow", attributes: { "data-attention": "" }, icon: "monitor", label: screenAllowLabel });
    const screenAllowTip = tip({ class: "screen-allow-tip", attributes: { hidden: true } }, screenAllow);
    let screenFor: Controller | undefined;
    const screenText = h("div", { class: "access-text" }, screenLabel, screenNote);
    const screenRow = settingRowOf({
      icon: "monitor", label: screenText, plain: true, class: "device-access",
      control: h("div", { class: "device-end" }, screenEnable, screenAllowTip, screenDisable, screenSettings.root),
    });
    screenEnable.addEventListener("click", () => { void ctx.enableScreen(screenEnable); });
    screenAllow.addEventListener("click", () => {
      ctx.offerScreen = false;
      if (screenFor) void setPermissions(screenFor, withScreen(screenFor.permissions.level)).catch(() => undefined);
      else {
        ctx.render();
        tabs.select("who", true);
      }
    });
    screenDisable.addEventListener("click", () => { void ctx.disableScreen(); });
    screenSettings.button.addEventListener("click", () => { void ctx.openScreenSettings(); });
    // Using an application here needs two permissions of this device. The row only shows while a controller may do it.
    const mirrorInfo = infoTip();
    const mirrorLabel = h("span", { class: "setting-label" }, bind(h("span"), "useApps"), " ", mirrorInfo);
    const mirrorWarn = h("span", { class: "access-icon", "data-kind": "warn" }, icon("triangle-alert"));
    const mirrorOk = h("span", { class: "access-icon", "data-kind": "ok" }, icon("check"));
    const mirrorMessage = h("span", {});
    const mirrorNote = h("p", { class: "setting-note access-note" }, mirrorWarn, mirrorOk, mirrorMessage);
    const mirrorRequest = actionButton({ tone: "primary", attributes: { "data-attention": "" }, icon: "shield-check", label: [bind(h("span"), "permissionRequest")] });
    const mirrorBox = collapse(settingRowOf({
      icon: "app-window", label: h("div", { class: "access-text" }, mirrorLabel, mirrorNote), plain: true, class: "device-access",
      control: h("div", { class: "device-end" }, mirrorRequest),
    }));
    mirrorRequest.addEventListener("click", () => { void requestMirrorAccess(mirrorRequest); });
    const smoothBox = smoothRow();
    const pairingLabel = h("span", { class: "setting-label" }, t("addDeviceTitle"));
    // The count of paired devices leads to the Permissions tab, where each of them is listed.
    const pairingCount = h("span", {});
    const pairingLink = h("button", { type: "button", class: "paired-link" }, pairingCount, icon("chevron-right"));
    const pairingState = h("p", { class: "setting-note pairing-state" }, pairingLink);
    pairingLink.addEventListener("click", () => tabs.select("who", true));
    // Allow control, at the top of the view, opens the window. This row says how many devices are paired.
    const pairingText = h("div", { class: "access-text" }, pairingLabel, pairingState);
    const pairingRow = settingRowOf({ icon: "lock-keyhole", label: pairingText, plain: true, class: "device-access" });

    const socketNote = note();
    const controllerRows = h("div", { class: "device-rows" });
    const controllerList = list<Controller>(
      controllerRows, controller => JSON.stringify([host.language(), controller.name, controller.kind]), controllerRow);
    const warningRows = h("div", { class: "device-rows" });
    const warningList = list<WarningItem>(warningRows, warning => JSON.stringify([host.language(), warning.name]), warningRow);

    const actionsSummary = h("span", { class: "section-summary" });
    const actionSearch = searchField("searchActions", () => ctx.render());
    const addAction = iconButton(t("addAction"), "plus", "outlined add-action");
    addAction.button.setAttribute("aria-haspopup", "dialog");
    addAction.button.addEventListener("click", () => windows.openForm(undefined, addAction.button));
    const actionRows = h("div", { class: "device-rows" });
    const actionsBody = tabBody(actionRows);
    const actionList = list<SavedAction>(actionRows, actionSignature, actionRow(undefined));

    const logCount = h("span", { class: "setting-note" });
    const logList = h("ol", { class: "proxy-log device-log-list", "data-mode": "log" });
    const logBody = tabBody(logList, bind(h("p", { class: "setting-note" }), "remoteLogNote"));
    // With remote access off, the paired Macs stay, but none of them can connect: a warning says so and leads to the
    // place that turns it on, and their rows dim and take no input, so nothing reads as active.
    const pausedText = bind(h("span", {}), "controllersPaused");
    const pausedLabel = bind(h("span", {}), "controllersPausedGo");
    const pausedGo = actionButton({ tone: "primary", icon: "power", label: pausedLabel });
    pausedGo.addEventListener("click", () => ctx.revealAccess?.());
    const pausedBox = collapse(notice({ icon: "lock-keyhole", text: pausedText, tone: "warning", class: "controllers-paused", action: pausedGo }));
    const controllersBody = tabBody(pausedBox.root, controllerRows);
    let logDrawn = -1;

    const cutLabel = h("span", { class: "setting-label" }, t("cutAll"));
    const cutButton = settingRowOf({ icon: "hand", label: cutLabel, as: "button", class: "device-cut" }) as HTMLButtonElement;
    const cutTip = tip({ class: "device-cut-tip" }, cutButton);
    const cutAsk = confirmAsk(t("cutConfirm"), t("cutAll"), () => { void cutAll(); }, () => {
      if (ctx.confirming !== "cut") return;
      ctx.confirming = undefined;
      ctx.render();
    }, { icon: "hand" });
    const cut = h("div", { class: "device-cut-box" }, cutTip);
    cutButton.addEventListener("click", () => {
      ctx.confirming = "cut";
      cutAsk.open(cutButton);
      ctx.render();
    });

    // The warnings and the note of the socket are alerts, so they stay above the tabs whichever tab shows.
    const dialsText = h("div", { class: "access-text" }, bind(h("span", { class: "setting-label" }), "thisDialsTitle"),
      bind(h("p", { class: "setting-note" }), "thisDialsText"));
    const dialsRow = settingRowOf({ icon: "shield-check", label: dialsText, plain: true, class: "device-access" });
    const limit = bind(h("p", { class: "setting-note ways-limit" }), "thisControlLimit");
    const accessBody = remoteLogin
      ? tabBody(access.root, desktop.system.can.screenSharing && screenRow, mirrorBox.root, smoothBox.root, pairingRow, cut)
      : tabBody(dialsRow, pairingRow, cut, limit);
    // Allow control without remote access leads here: the Access tab opens and its Turn on button takes the focus.
    ctx.revealAccess = () => {
      tabs.select("access", true);
      window.setTimeout(() => {
        spotlight(enable.closest<HTMLElement>(".setting-row, .settings-row, .notice-wash") ?? enable);
        enable.focus({ preventScroll: true });
      }, 320);
    };
    const tabs = deviceTabs("this", t("tabListThis"), [
      { id: "access", title: "tabAccess", icon: "shield-check", panel: tabColumn(accessBody) },
      { id: "who", title: "tabWho", icon: "user-round", panel: tabColumn(controllersBody) },
      {
        id: "actions", title: "sectionActions", icon: "square-terminal",
        panel: tabColumn(actionsBody, h("div", { class: "tab-head" }, actionSearch.root, actionsSummary, addAction.root)),
      },
      { id: "log", title: "deviceLog", icon: "scroll-text", panel: tabColumn(logBody, h("div", { class: "tab-head" }, logCount)) },
    ], false, () => {
      watchActions(true);
      watchLog(true);
    });
    // The log has nothing to focus, so its area takes the focus to scroll with the keys.
    logBody.scroll.tabIndex = 0;
    logBody.scroll.setAttribute("role", "region");
    logBody.scroll.setAttribute("aria-label", t("deviceLog"));
    const root = h("div", { class: "device-body" }, warningRows, socketNote.root, tabs.root);

    /** The rows of what a device with an SSH server turns on for the others: remote access, the screen and its applications. */
    function updateServer(data: DevicesOverview["thisDevice"]): void {
      const remote = data.remoteAccess;
      const isolated = data.socket.error === "previewControlDisabled";
      const off = remote.remoteLogin === "off";
      // The devices that dial this one come in through remote access, so turning it off also ends their control from here.
      const names = (ctx.overview?.devices ?? []).filter(device => device.held).map(device => device.name).join(", ");
      setText(disableDetail, names ? fill(t("remoteAccessDisableHeld"), { names }) : t("remoteAccessDisableDetail"));
      setText(cutWords, names ? fill(t("cutAllRemoteLoginHeld"), { names }) : t("cutAllRemoteLoginOn"));
      const noUser = remote.userAllowed === false;
      const needsTurnOn = off || noUser || remote.passwordLogin !== "blocked";
      // An older drop-in still keeps passwords out, so pairing stays open. The same prompt updates it.
      const outdated = !needsTurnOn && remote.managedFile && !remote.managedCurrent;
      const note: Message = off ? "remoteNoteOff" : noUser ? "remoteNoteUser"
        : remote.passwordLogin === "allowed" ? "remoteNotePasswords"
        : remote.passwordLogin === "unknown" ? "remoteNoteUnknown"
        : outdated ? "remoteNoteOutdated" : remote.sshProtected ? "remoteNoteProtected" : "remoteNoteKeys";
      fadeText(accessMessage, t(note));
      const warn = noUser || remote.passwordLogin === "allowed";
      only([warnIcon, okIcon], warn ? [warnIcon] : needsTurnOn || outdated ? [] : [okIcon]);
      accessNote.toggleAttribute("data-warning", warn);
      setTip(accessInfo, t("remoteAccessHelp"));
      setAttribute(accessInfo, "aria-label", t("remoteAccessHelp"));
      // Remote Login that macOS already has on, without our protection, needs protecting, not turning on.
      const unprotected = needsTurnOn && remote.remoteLogin === "on";
      const exposed = unprotected && remote.passwordLogin === "allowed";
      accessNote.toggleAttribute("data-urgent", exposed);
      enable.toggleAttribute("data-urgent", exposed);
      fadeText(enableLabel, t(outdated ? (ctx.enabling ? "remoteAccessUpdating" : "remoteAccessUpdate")
        : unprotected ? (ctx.enabling ? "remoteAccessProtecting" : "remoteAccessProtect")
        : ctx.enabling ? "remoteAccessEnabling" : "remoteAccessEnable"));
      setHidden(enableTip, isolated || (!needsTurnOn && !outdated));
      setTip(enableTip, t(outdated ? "remoteAccessUpdateTip" : unprotected ? "remoteAccessProtectTip" : "remoteAccessEnableTip"));
      // Protecting or updating keeps it on, so its icon is the shield of Access; turning on is power.
      // The icon library swaps each `<i>` for an `<svg>` that keeps its `data-lucide`, so read it from the button.
      const wantIcon = unprotected || outdated ? "shield-check" : "power";
      const shownIcon = enable.firstElementChild;
      if (shownIcon && shownIcon.getAttribute("data-lucide") !== wantIcon) {
        shownIcon.replaceWith(icon(wantIcon));
        ctx.host.refreshIcons();
      }
      setTip(passwords.root, t("remoteAccessDisableTip"));
      if (enable.disabled !== ctx.enabling) enable.disabled = ctx.enabling;
      enable.toggleAttribute("data-attention", !ctx.enabling);
      enable.setAttribute("aria-busy", String(ctx.enabling));
      if (afterCut && (off || data.controllers.length > 0)) afterCut = false;
      setHidden(cutNote, !afterCut);
      setHidden(sharing.root, !(off || noUser || afterCut));
      const canAllow = !isolated && remote.remoteLogin === "on";
      if (ctx.confirming === "passwords" && !canAllow) ctx.confirming = undefined;
      setHidden(passwords.root, !canAllow);
      if (ctx.confirming !== "passwords") passwordAsk.close();
      const screen = ctx.localScreen;
      const screenOff = screen !== undefined && !screen.on;
      const screenNoUser = screen?.on === true && screen.userAllowed === false;
      // Until the first answer the note says nothing, so it never shows a state that is not known.
      const screenKey: Message | undefined = !screen ? undefined : screenOff ? "screenNoteOff" : screenNoUser ? "screenNoteUser" : "screenNoteOn";
      fadeText(screenMessage, screenKey ? t(screenKey) : "");
      only([screenWarn, screenOk], screenNoUser ? [screenWarn] : screen?.on ? [screenOk] : []);
      screenNote.toggleAttribute("data-warning", screenNoUser);
      setTip(screenInfo, t("screenSharingHelp"));
      setAttribute(screenInfo, "aria-label", t("screenSharingHelp"));
      fadeText(screenEnableLabel, t(ctx.enablingScreen ? "screenSharingEnabling" : "screenSharingEnable"));
      setHidden(screenEnable, isolated || !screenOff);
      if (screenEnable.disabled !== ctx.enablingScreen) screenEnable.disabled = ctx.enablingScreen;
      screenEnable.toggleAttribute("data-attention", !ctx.enablingScreen);
      screenEnable.setAttribute("aria-busy", String(ctx.enablingScreen));
      setHidden(screenDisable, isolated || !(screen?.ours && screen.on));
      setHidden(screenSettings.root, screen?.ours || !(screenOff || screenNoUser));
      const waiting = data.controllers.filter(controller => !controller.permissions.screen);
      if (ctx.offerScreen && (screen?.on !== true || screenNoUser || waiting.length === 0)) ctx.offerScreen = false;
      screenFor = data.controllers.length === 1 ? waiting[0] : undefined;
      const allowText = screenFor ? fill(t("screenAllowOne"), { name: screenFor.name }) : t("screenAllowChoose");
      if (ctx.offerScreen) {
        fadeText(screenAllowLabel, allowText);
        setTip(screenAllowTip, allowText);
        setAttribute(screenAllow, "aria-label", allowText);
      }
      setHidden(screenAllowTip, !ctx.offerScreen);
      const lets = data.controllers.some(controller => levelAllows(controller.permissions.level, "useApplications"));
      mirrorBox.set(lets);
      smoothBox.update({ shown: lets });
      const mirror = ctx.localMirror();
      const mirrorReady = mirror?.supported === true && mirror.screenRecording && mirror.accessibility;
      const mirrorKey: Message | undefined = !mirror ? undefined : !mirror.supported ? "useAppsUnsupported" : mirrorReady ? "useAppsReady" : mirror.signOut ? "useAppsSignOut"
        : !mirror.screenRecording && !mirror.accessibility ? "useAppsMissingBoth" : !mirror.screenRecording ? "useAppsMissingScreen" : "useAppsMissingAccess";
      fadeText(mirrorMessage, mirrorKey ? t(mirrorKey) : "");
      only([mirrorWarn, mirrorOk], !mirror ? [] : mirrorReady ? [mirrorOk] : [mirrorWarn]);
      mirrorNote.toggleAttribute("data-warning", mirror !== undefined && !mirrorReady);
      setTip(mirrorInfo, t("useAppsHelp"));
      setAttribute(mirrorInfo, "aria-label", t("useAppsHelp"));
      setHidden(mirrorRequest, !(mirror?.supported === true && !mirrorReady && !mirror.signOut));
      ctx.syncGuide();
    }

    return {
      root,
      update(data: DevicesOverview["thisDevice"]): void {
        if (remoteLogin) updateServer(data);
        const paired = data.controllers.length;
        const pairingText = data.pairing.open && data.pairing.expires !== null
          ? fill(t("pairingWaiting"), { time: formatCountdown(data.pairing.expires - seconds()) })
          : fill(t(paired === 0 ? "pairedNone" : paired === 1 ? "pairedOne" : "pairedMany"), { count: String(paired) });
        // The countdown changes every second and only sets the text. A change of wording fades.
        const pairingKind = data.pairing.open ? "open" : `closed:${paired}`;
        if (pairingState.dataset.kind === pairingKind) setText(pairingCount, pairingText);
        else fadeText(pairingCount, pairingText);
        // While the pairing window counts down, or with no device yet, there is nothing to open.
        const linkOff = data.pairing.open || paired === 0;
        if (pairingLink.disabled !== linkOff) pairingLink.disabled = linkOff;
        pairingState.dataset.kind = pairingKind;
        addAction.disable(ctx.localActionsError ? t("actionsUnavailable") : undefined, t("addAction"));
        if (logDrawn !== logVersion) {
          logDrawn = logVersion;
          renderLog(logList, logCount, logBody);
        }
        if (ctx.confirming && ctx.confirming !== "cut" && ctx.confirming !== "passwords" && ctx.confirming !== "update-all" && !ctx.confirming.startsWith("drop:") &&
          !(ctx.confirming.startsWith("action:") && ctx.localActions.some(({ id }) => `action:${id}` === ctx.confirming))) ctx.confirming = undefined;
        warningList.sync(data.warnings.map(warning => ({ ...warning, id: String(warning.id) })));
        if (data.controllers.length === 0 && ctx.confirming === "cut") ctx.confirming = undefined;
        controllerList.sync(data.controllers);
        controllersBody.say(data.controllers.length === 0 ? t("noControllers") : "");
        const paused = remoteLogin && data.remoteAccess.remoteLogin === "off" && data.controllers.length > 0;
        pausedBox.set(paused);
        controllerRows.toggleAttribute("data-paused", paused);
        controllerRows.inert = paused;
        const reason = data.socket.error;
        socketNote.set(data.socket.listening ? "" : fill(t("socketUnavailable"), {
          reason: reason && Object.prototype.hasOwnProperty.call(messages.en, reason) ? t(reason as Message) : reason ?? "",
        }));
        const matching = filterActions(ctx.localActions, actionSearch.query());
        actionList.sync(ctx.localActionsError ? [] : matching);
        fadeText(actionsSummary, ctx.localActionsError ? "" : actionCount(ctx.localActions));
        actionsBody.say(ctx.localActionsError ? errorText(ctx.localActionsError)
          : ctx.localActions.length === 0 ? t("noActions") : matching.length === 0 ? t("actionsNoMatch") : "", ctx.localActionsError !== undefined);
        const nobody = data.controllers.length === 0;
        const asking = ctx.confirming === "cut";
        if (cutButton.disabled !== nobody) cutButton.disabled = nobody;
        if (nobody) setTip(cutTip, t("noControllers"));
        else cutTip.removeAttribute("data-tip");
        if (!asking) cutAsk.close();
      },
    };
  }

  async function cutAll(): Promise<void> {
    ctx.confirming = undefined;
    try {
      await desktop.cutAllAccess();
      afterCut = true;
    } catch (error) {
      host.fail(error);
    }
    await ctx.refresh();
  }

  /** A code that a device sent, in words. A code that has no words shows the generic text. */
  function errorText(code: string): string {
    return Object.prototype.hasOwnProperty.call(messages.en, code) ? t(code as Message) : t("actionsUnavailable");
  }

  function outcomeText(outcome: string): string {
    // An own key only: a word such as `constructor` must not reach the prototype.
    if (Object.prototype.hasOwnProperty.call(logOutcomes, outcome)) return t(logOutcomes[outcome]);
    return Object.prototype.hasOwnProperty.call(messages.en, outcome) ? t(outcome as Message) : outcome;
  }

  /** A request or event name in words. A name that has none shows as it is. */
  function eventText(name: string): string {
    const key = `remoteLogEvent${name.charAt(0).toUpperCase()}${name.slice(1)}`;
    return Object.prototype.hasOwnProperty.call(messages.en, key) ? t(key as Message) : name;
  }

  /** What a file event touched: a path and a size, or for a grant its two choices in words. Text from outside, so only ever set as text. */
  function detailText(entry: RemoteLogEntry): string {
    if (!entry.detail) return "";
    if (entry.request === "filesGranted") {
      const [scope, mode] = entry.detail.split(" ");
      return `${t(scope === "disk" ? "filesScopeDisk" : scope === "home" ? "filesScopeHome" : "filesScopeFolders")} · ${t(mode === "readWrite" ? "filesModeWrite" : "filesModeRead")}`;
    }
    // A use, a refusal, or a gateway change names its server. Each shows the name the server has here.
    if (["providerStream", "providerStreamRefused", "providerGatewayOn", "providerGatewayOff"].includes(entry.request)) return ctx.providerNames.get(entry.detail) ?? entry.detail;
    // A shared service names what it was: the Pass-through, or a provider server of this Mac.
    if (entry.request === "hubShareServed" || entry.request === "hubShareRefused") {
      if (entry.detail === "passthrough") return t("hubSharePassThrough");
      if (entry.detail.startsWith("provider:")) {
        const id = entry.detail.slice("provider:".length);
        return ctx.providerNames.get(id) ?? id;
      }
    }
    return entry.size === undefined ? entry.detail : `${entry.detail} · ${formatBytes(entry.size, host.language())}`;
  }

  /** Names and request names come from other devices, so they are only ever set as text. */
  function logItem(entry: RemoteLogEntry): HTMLElement {
    const event = eventText(entry.request);
    const detail = detailText(entry);
    return h("li", { class: "proxy-log-entry", "data-outcome": entry.outcome === "ok" ? "ok" : "refused" },
      h("time", {}, formatLogMoment(entry.time, host.language())),
      h("span", { class: "proxy-log-target" }, entry.name ?? "—"),
      h("span", { class: "proxy-log-target" }, event,
        entry.count && entry.count > 1
          ? h("span", { class: "log-count", "aria-label": fill(t("remoteLogRepeated"), { count: entry.count }) }, `×${entry.count}`)
          : "",
        detail !== "" && h("span", { class: "log-detail" }, detail)),
      h("span", { class: "proxy-log-outcome" }, outcomeText(entry.outcome)));
  }

  /** The entries that the list showed already, so only a new one enters with a motion. `undefined` before the first drawing. */
  let logSeen: Set<string> | undefined;
  let logLoaded = false;
  function renderLog(list: HTMLElement, count: HTMLElement, body: { say(text: string): void }): void {
    // Until the first read there is nothing to say, not even that the log is empty.
    if (!logLoaded) {
      setText(count, "");
      return;
    }
    setText(count, fill(t("remoteLogEntries"), { count: logEntries.length }));
    const seen = logSeen;
    const keys = new Set<string>();
    const items = logEntries.map(entry => {
      const item = logItem(entry);
      const key = JSON.stringify([entry.time, entry.peer, entry.request, entry.name, entry.outcome, entry.count, entry.detail, entry.size]);
      keys.add(key);
      if (seen && !seen.has(key)) window.requestAnimationFrame(() => enterNode(item));
      return item;
    });
    logSeen = keys;
    list.replaceChildren(...items);
    body.say(items.length ? "" : t("remoteLogEmpty"));
  }

  /** Reads the log while its tab shows. A failed read keeps the entries that were shown. */
  async function readLog(): Promise<void> {
    try {
      logEntries = await desktop.getRemoteLog();
    } catch (error) {
      host.fail(error);
      return;
    }
    logLoaded = true;
    logVersion++;
    ctx.render();
  }

  function logShows(): boolean {
    return !deviceList.closest("[hidden]") && ctx.overview !== undefined && showsTab("this", "log", "access");
  }

  /** Starts or stops the reading of the log. It reads at once when it starts, and when `now` says so. */
  function watchLog(now = false): void {
    if (!logShows()) {
      if (logTicker !== undefined) window.clearInterval(logTicker);
      logTicker = undefined;
      return;
    }
    const starting = logTicker === undefined;
    logTicker ??= window.setInterval(() => {
      if (logShows()) void readLog();
      else watchLog();
    }, logPoll);
    if (starting || now) void readLog();
  }
  return { watchLog, thisDeviceBody };
}
