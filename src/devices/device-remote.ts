import { type RemoteDevice, type RemoteTool, type SavedAction, desktop } from "../bridge/desktop";
import { type FileShare } from "../bridge/files";
import { tools } from "../app/modules";
import { h, icon, fill, setAttribute, collapse } from "../ui/dom";
import { fadeText, only, setHidden } from "../ui/motion";
import { mountPopover } from "../ui/menus";
import { copyButton, notice, whileOpening } from "../ui/ui";
import { type Message } from "../i18n/messages";
import { isLinkError, isRefusal } from "../bridge/remote";
import { formatClock } from "../ui/time";
import { offered } from "./device-live";
import type { DevicesContext } from "./device-context";
import { type AppItem } from "./device-context";

/** What a controller can ask the person at a device to turn on. Each has its own fixed note, built here and never typed. */
type Askable = "files" | "shell" | "screen" | "applications" | "actions";
const askNotes: Record<Askable, Message> = {
  files: "askNoteFiles", shell: "askNoteShell", screen: "askNoteScreen", applications: "askNoteApplications", actions: "askNoteActions",
};

/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type RemoteApi = {
  /** The body of a device that this one controls, and the actions of its header that it fills (Screen and Files). */
  remoteBody: (device: RemoteDevice) => { root: HTMLDivElement; actions: HTMLElement[]; update(current: RemoteDevice): void; };
};

export function mountRemoteDevice(ctx: DevicesContext): RemoteApi {
  const { list, host, bindTip, toolRow, appRow, smoothRow, autoCloseRow, actionSignature, actionRow, searchField, tabBody, iconButton, t, explorer, shareTab, deviceTabs, tabColumn, live, appsOf, shownApps, actionsOf, filterActions, seconds } = ctx;

  /** The asks that were sent, by device and capability, so one press leaves one note until what it asked for is on. */
  const asked = new Set<string>();

  function remoteBody(device: RemoteDevice) {
    const key = `r:${device.id}`;
    let latest = device;

    // "Ask for access" leaves a fixed note in the Mailbox of that device, when that device lets this one use it. It
    // grants nothing: the person at that device reads it as text and decides there.
    function askControl(what: Askable) {
      const mark = `${device.id}:${what}`;
      const button = ctx.labelButton(t("askAccess"), "hand");
      const text = h("span", { class: "setting-note ask-note" });
      const root = h("span", { class: "ask-access", hidden: true }, button.root, text);
      button.button.addEventListener("click", () => {
        asked.add(mark);
        draw();
        void desktop.mailboxSendText({ device: latest.id }, t(askNotes[what]), false).catch(error => {
          asked.delete(mark);
          draw();
          host.fail(error);
        });
      });
      let off = false;
      function draw(): void {
        const online = latest.online === true;
        const mailbox = ctx.mailboxOf({ device: latest.id })?.granted === true;
        const sent = asked.has(mark);
        // Nothing to ask while the device is out of reach: the view already says so, with Try again.
        setHidden(root, !off || !online);
        setHidden(button.root, sent || !mailbox);
        const words = sent ? fill(t("askAccessSent"), { name: latest.name }) : mailbox ? "" : fill(t("askAccessNoMailbox"), { name: latest.name });
        fadeText(text, words);
        setHidden(text, words === "");
        button.disable(undefined, t("askAccess"));
        button.root.dataset.tip = fill(t("askAccessTip"), { name: latest.name });
      }
      return {
        root,
        /** `off` is whether the thing is off there and could be asked for. */
        update(isOff: boolean): void {
          if (!isOff) asked.delete(mark);
          off = isOff;
          draw();
        },
      };
    }

    const toolRows = h("div", {});
    const toolList = list<RemoteTool>(toolRows, tool => JSON.stringify([host.language(), tool.id, device.name]),
      tool => toolRow(device, tool));
    const appHost = h("div", {});
    const appList = list<AppItem>(appHost, app => JSON.stringify([host.language(), app.name, app.version, app.use]), appRow(device));
    const appSearch = searchField("appsSearch", () => ctx.render());
    const actionHost = h("div", {});
    const actionList = list<SavedAction>(actionHost, actionSignature, actionRow(device));
    const actionSearch = searchField("searchActions", () => ctx.render());
    const smooth = smoothRow();
    const autoClose = autoCloseRow();
    // Both settings are this device's own and apply to the applications of every device, so they sit behind one gear
    // at the end of the search line instead of above the list.
    const gear = iconButton(t("appSettings"), "sliders-horizontal");
    bindTip(gear, "appSettings");
    const settingsPanel = h("div", { class: "app-settings-panel", role: "dialog", id: `app-settings-${device.id}` },
      h("p", { class: "setting-note app-settings-all" }, t("appSettingsAll")), smooth.root, autoClose.root);
    const gearBox = h("div", { class: "app-settings-box" }, gear.root, settingsPanel);
    setAttribute(gear.button, "aria-controls", settingsPanel.id);
    const settings = mountPopover(gear.button, settingsPanel);

    const appsBody = tabBody(appHost);
    const appsHead = h("div", { class: "tab-head" }, appSearch.root, gearBox);
    const actionsBody = tabBody(actionHost);
    const appsAsk = askControl("applications");
    appsHead.append(appsAsk.root);
    const actionsAsk = askControl("actions");

    // ---- The ways into the device: Terminal, Screen and Files. Screen and Files are also buttons of the header. ----
    const shellNote = h("span", { class: "setting-note" });
    const terminal = iconButton(t("openTerminalDefault"), "terminal", "outlined");
    const copy = copyButton({
      label: t("copyShellCommand"), class: "outlined", copied: t("shellCommandCopied"),
      // The app writes the pasteboard. The webview loses the click after an awaited call, so it could not.
      copy: () => desktop.copyShellCommand(latest.id), onError: error => host.fail(error),
    });
    terminal.button.addEventListener("click", () => {
      void whileOpening([terminal], () => desktop.openShell(latest.id)).catch(error => host.fail(error));
    });
    const terminalAsk = askControl("shell");
    const terminalRow = h("div", { class: "device-row" },
      h("span", { class: "action-icon" }, icon("square-terminal")),
      h("div", { class: "device-row-text" }, h("strong", {}, t("connectTerminal")), shellNote, terminalAsk.root),
      h("div", { class: "device-end" }, terminal.root, copy.root));
    const screenState = h("span", { class: "setting-note" });
    const screen = iconButton(t("openScreenTip"), "monitor-up", "outlined");
    const headScreen = ctx.labelButton(t("connectScreen"), "monitor");
    // Both buttons open the same screen, so both say that it opens: macOS shows its window a few seconds later.
    for (const trigger of [screen.button, headScreen.button]) trigger.addEventListener("click", () => {
      void whileOpening([screen, { ...headScreen, opening: t("appsOpening") }], () => desktop.openScreen(latest.id)).catch(error => host.fail(error));
    });
    const screenAsk = askControl("screen");
    const screenRow = h("div", { class: "device-row", "data-connect-screen": "" },
      h("span", { class: "action-icon" }, icon("monitor")),
      h("div", { class: "device-row-text" }, h("strong", {}, t("connectScreen")), screenState, screenAsk.root),
      h("div", { class: "device-end shell-buttons" }, screen.root));
    const filesState = h("span", { class: "setting-note" });
    const filesOpen = iconButton(t("openFilesTip"), "folder-open", "outlined");
    const headFiles = ctx.labelButton(t("connectFiles"), "folder");
    for (const trigger of [filesOpen.button, headFiles.button]) {
      trigger.addEventListener("click", () => explorer.open({ id: latest.id, name: latest.name }, trigger));
    }
    const filesAsk = askControl("files");
    const filesRow = h("div", { class: "device-row" },
      h("span", { class: "action-icon" }, icon("folder")),
      h("div", { class: "device-row-text" }, h("strong", {}, t("connectFiles")), filesState, filesAsk.root),
      h("div", { class: "device-end shell-buttons" }, filesOpen.root));
    const { screenSharing, remoteFiles, deviceWindows } = desktop.system.can;
    // What this system lacks to open them, or what the system of that device lacks to offer them.
    const waysLimit = h("p", { class: "setting-note ways-limit", hidden: deviceWindows }, deviceWindows ? "" : t("deviceWaysLimit"));
    const waysIn = h("section", { class: "device-ways" },
      h("div", { class: "device-subhead" }, h("h3", {}, t("deviceWaysIn"))),
      h("div", { class: "device-rows" }, terminalRow, screenSharing && screenRow, remoteFiles && filesRow),
      waysLimit);

    // The tools of the device, then the ways into it. A message about the tools takes the place of the list only.
    const toolsNote = h("p", { class: "setting-note tools-note", hidden: true });
    const toolsPanel = tabColumn(tabBody(h("div", { class: "tools-pane" }, toolRows, toolsNote, waysIn)));
    const share = shareTab(device);
    const tabs = deviceTabs(key, fill(t("tabListOther"), { name: device.name }), [
      { id: "tools", title: "tools", icon: "layout-grid", panel: toolsPanel },
      { id: "apps", title: "sectionApplications", icon: "app-window", panel: tabColumn(appsBody, appsHead) },
      { id: "actions", title: "sectionActions", icon: "square-terminal", panel: tabColumn(actionsBody, h("div", { class: "tab-head" }, actionSearch.root, actionsAsk.root)) },
      // What this device lends to the other is saved here, so it stays editable while the other device is out of reach.
      { id: "share", title: "tabShare", icon: "share-2", panel: share.panel },
    ], true, () => {});

    // An offline device keeps its view: what needs the link waits, and the one reason says so, with Try again. What is
    // saved on this device, such as what it shares with that device, stays as it is.
    const check = ctx.labelButton(t("deviceTryAgain"), "refresh-cw");
    check.button.addEventListener("click", () => {
      void whileOpening([{ ...check, opening: t("deviceChecking") }], () => ctx.checkReach(latest.id));
    });
    // A device that dials needs remote access on here, so while it is off the notice says it and turns it on.
    const access = ctx.labelButton(t("remoteAccessEnable"), "shield-check");
    access.button.addEventListener("click", () => { void ctx.enableAccess(access.button); });
    const offlineText = h("span", {});
    const offlineBox = collapse(notice({ text: offlineText, icon: "plug-zap", action: device.held ? h("div", { class: "device-end" }, access.root, check.root) : check.root, tone: "pending", class: "device-offline" }));
    const root = h("div", { class: "device-body", "data-remote": "" }, offlineBox.root, tabs.root);

    return {
      root,
      actions: [...(screenSharing ? [headScreen.root] : []), ...(remoteFiles ? [headFiles.root] : [])],
      update(current: RemoteDevice): void {
        latest = current;
        const offline = current.online !== true;
        const offlineReason = t("deviceOfflineTip");
        const waits = t("deviceOfflineWaits");
        offlineBox.set(offline);
        const own = ctx.overview?.thisDevice.remoteAccess;
        const closed = current.held === true && own !== undefined && (own.remoteLogin === "off" || own.userAllowed === false);
        if (current.held) only([access.root, check.root], closed ? [access.root] : [check.root]);
        access.disable(ctx.enabling ? t("remoteAccessEnabling") : undefined, t("remoteAccessEnableTip"));
        fadeText(offlineText, fill(t(closed ? "heldAccessOff" : current.held ? "heldOfflineLead" : "deviceOfflineLead"), { name: current.name }));
        const found = live.get(current.id);
        const known = (found?.tools ?? current.tools).filter(tool => tools.some(({ id }) => id === tool.id));
        toolList.sync(offline ? [] : known);
        // A device that refuses, or a link that fails, says so where the tools would count.
        const toolsError = !offline && found?.error
          ? (isLinkError(found.error) ? t("remoteLost") : fill(t(found.error as "localOnly"), { name: current.name }))
          : "";
        const toolsMessage = offline ? waits : toolsError || (known.length === 0 ? t("toolsNone") : "");
        if (toolsMessage) fadeText(toolsNote, toolsMessage);
        toolsNote.toggleAttribute("data-warning", toolsError !== "");
        setHidden(toolsNote, toolsMessage === "");
        const toolsOn = known.filter(tool => tool.running).length;
        tabs.summary("tools", offline || toolsError ? "" : fill(t("tabToolsSummary"), { on: toolsOn, total: known.length }), false,
          offline || toolsError ? "" : fill(t("tabToolsTip"), { on: toolsOn, total: known.length }));

        const shareState = share.update(current);
        // The tab shows a dot while the connections wait ready there, and three dots while they open.
        const shareOpening = !shareState.ready && shareState.shared && current.online === true;
        tabs.summary("share", shareState.ready ? t("hubShareReady") : shareOpening ? "…" : "", shareState.ready, shareState.ready ? t("tabShareReadyTip") : shareOpening ? t("tabSharePendingTip") : "");
        const state = appsOf(current.id);
        const listed = state.apps ?? [];
        // A device that keeps its link here has none of the three until it answers what it offers.
        const has = found?.offers || !current.held ? offered(found) : { screen: false, files: false, applications: false };
        const denied = has.applications && !offline && state.permitted === false;
        const lacksWays = !has.screen && !has.files;
        if (deviceWindows) {
          if (lacksWays) fadeText(waysLimit, fill(t("deviceWaysLacks"), { name: current.name }));
          setHidden(waysLimit, !lacksWays);
        }
        for (const node of [headScreen.root, screenRow]) setHidden(node, !has.screen);
        for (const node of [headFiles.root, filesRow]) setHidden(node, !has.files);
        const use = deviceWindows && found?.permissions?.capabilities?.includes("useApplications") === true;
        // The device says whether its shell is on. Only the person at that device turns it on. Until it has
        // answered, a terminal is not held back: the device itself refuses one that needs the shell.
        const grant = found?.shell ?? null;
        const on = grant !== null && (grant.until === "untilOff" || grant.until > seconds());
        const shown = denied || offline || !has.applications ? [] : shownApps(current, listed, appSearch.query(), on || !found);
        appList.sync(shown);
        // The device says whether it allowed applications. Until it answers, the tab says that it is reading.
        let message = "";
        if (!has.applications) message = fill(t("appsNotOffered"), { name: current.name });
        else if (offline) message = waits;
        else if (denied) message = fill(t("appsNotAllowed"), { name: current.name });
        else if (!state.apps) message = state.error ? t(isLinkError(state.error) ? "remoteLost" : "appsUnavailable") : t("appsLoading");
        if (!message && listed.length === 0) message = t("appsNone");
        if (!message && shown.length === 0) message = t("appsEmpty");
        appsBody.say(message);
        appsAsk.update(denied);
        setHidden(appSearch.root, denied || !has.applications);
        setHidden(appsHead, !has.applications);
        // The lines only show for a device that lets this one use its applications, and while its list shows.
        const showMirrorSettings = use && has.applications && !denied && !offline && state.apps !== undefined;
        setHidden(gearBox, !showMirrorSettings);
        if (!showMirrorSettings) settings.close();
        smooth.update({ shown: showMirrorSettings, name: current.name, remote: state.smooth });
        autoClose.update({ shown: showMirrorSettings });
        // Off says so inside the tab, so the tab name keeps its room.
        const appsOpen = listed.filter(app => app.open).length;
        tabs.summary("apps", has.applications && !denied && !offline && state.apps ? String(appsOpen) : "", false, has.applications && !denied && !offline && state.apps ? fill(t("tabAppsTip"), { n: appsOpen }) : "");

        const actionState = actionsOf(current.id);
        const actionsDenied = !offline && actionState.permitted === false;
        const listedActions = actionsDenied || offline ? [] : actionState.actions ?? [];
        const matching = filterActions(listedActions, actionSearch.query());
        actionList.sync(matching);
        // The device says whether it allowed actions. Until it answers, the tab says that it is reading.
        let actionsMessage = "";
        if (offline) actionsMessage = waits;
        else if (actionsDenied) actionsMessage = fill(t("actionsNotAllowed"), { name: current.name });
        else if (!actionState.actions) {
          actionsMessage = actionState.error ? t(isLinkError(actionState.error) ? "remoteLost" : "actionsUnavailable") : t("actionsLoading");
        }
        if (!actionsMessage && actionState.actions) {
          actionsMessage = listedActions.length === 0 ? t("remoteActionsNone") : matching.length === 0 ? t("actionsNoMatch") : "";
        }
        actionsBody.say(actionsMessage);
        actionsAsk.update(actionsDenied);
        setHidden(actionSearch.root, actionsDenied);
        tabs.summary("actions", actionsDenied || offline || !actionState.actions ? "" : String(listedActions.length), false,
          actionsDenied || offline || !actionState.actions ? "" : fill(t("tabActionsTip"), { n: listedActions.length }));

        const until = !on ? t("off") : grant.until === "untilOff" ? t("deviceShellOnUntilOff")
          : fill(t("deviceShellOn"), { time: formatClock(grant.until, host.language()) });
        const { screenText, screenReady, screenOff, filesText, filesReady, filesOff } = connectState(current);
        // The banner says why once; the buttons say it in their tips, so the rows add no second line while offline.
        fadeText(shellNote, offline ? "" : on ? until : t("connectOff"));
        terminal.disable(offline ? offlineReason : on ? undefined : t("connectOff"), t("openTerminalTip"));
        copy.disable(offline ? offlineReason : on ? undefined : t("connectOff"), t("copyShellCommand"));
        terminalAsk.update(!offline && found !== undefined && !on);

        const filesWhy = offline ? offlineReason : filesText;
        const screenWhy = offline ? offlineReason : screenText;
        fadeText(filesState, offline ? "" : filesWhy);
        headFiles.disable(filesReady && !offline ? undefined : filesWhy);
        filesOpen.disable(filesReady && !offline ? undefined : filesWhy, t("openFilesTip"));
        setAttribute(filesOpen.button, "aria-label", filesReady && !offline ? t("openFilesTip") : filesWhy);
        filesAsk.update(!offline && filesOff);
        fadeText(screenState, offline ? "" : screenWhy);
        headScreen.disable(screenReady && !offline ? undefined : screenWhy);
        screen.disable(screenReady && !offline ? undefined : screenWhy, t("openScreenTip"));
        setAttribute(screen.button, "aria-label", screenReady && !offline ? t("openScreenTip") : screenWhy);
        screenAsk.update(!offline && screenOff);
      },
    };
  }

  /**
   * What the Screen and Files ways into a device say, whether they open, and whether they are off there, which a note can
   * ask about. The Tools tab and the header buttons read it here, so both say the same. Only the person at that device
   * turns either on.
   */
  function connectState(current: RemoteDevice) {
    const found = live.get(current.id);
    const sharing = found?.files?.on === true && (found.files.until === "untilOff" || found.files.until > seconds()) ? found.files : undefined;
    const screenFound = found?.screen;
    const screenError = found?.screenError;
    const screenText = screenError
      ? (isLinkError(screenError) ? t("remoteLost") : screenError === "notPermitted" ? t("screenNotAllowed") : isRefusal(screenError) ? fill(t(screenError), { name: current.name }) : t("screenOpenFailed"))
      : !screenFound ? t("screenReading")
      : !screenFound.on ? t("screenOffThere")
      : screenFound.userAllowed === false ? t("screenNoUserThere") : t("screenOn");
    const screenReady = !screenError && screenFound?.on === true && screenFound.userAllowed !== false;
    // Off there, and not a failure of the link: this is what the person at that device can turn on.
    const screenOff = screenError === "notPermitted" || (!screenError && screenFound !== undefined && !screenReady);
    const filesError = found?.filesError;
    const filesText = filesError
      ? (isLinkError(filesError) ? t("remoteLost") : isRefusal(filesError) ? fill(t(filesError), { name: current.name }) : t("filesIo"))
      : !found?.files ? t("filesReading") : !sharing ? t("filesOffThere") : filesSummary(sharing);
    const filesReady = !filesError && sharing !== undefined;
    const filesOff = filesError === "notPermitted" || (!filesError && found?.files !== undefined && !sharing);
    return { sharing, screenText, screenReady, screenOff, filesText, filesReady, filesOff };
  }

  /** `2 shared folders · read and write`, `Home folder · read only`, or `Whole disk · read only`. */
  function filesSummary(files: FileShare & { on: true }): string {
    const mode = t(files.mode === "read" ? "filesModeReadShort" : "filesModeWriteShort");
    if (files.scope === "disk") return fill(t("filesOnDisk"), { mode });
    if (files.scope === "home") return fill(t("filesOnHome"), { mode });
    return files.roots.length === 1 ? fill(t("filesOnFolder"), { mode }) : fill(t("filesOnFolders"), { mode, count: files.roots.length });
  }
  return { remoteBody };
}
