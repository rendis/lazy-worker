import { type RemoteDevice, type RemoteTool, type SavedAction, desktop } from "../bridge/desktop";
import { type FileShare } from "../bridge/files";
import { tools } from "../app/modules";
import { h, icon, fill, setAttribute } from "../ui/dom";
import { only, fadeText, setHidden } from "../ui/motion";
import { mountPopover } from "../ui/menus";
import { copyButton, emptyState, whileOpening } from "../ui/ui";
import { isLinkError, isRefusal } from "../bridge/remote";
import { formatClock } from "../ui/time";
import type { DevicesContext } from "./device-context";
import { type AppItem } from "./device-context";

/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type RemoteApi = {
  remoteBody: (device: RemoteDevice, quickMail: HTMLElement) => { root: HTMLDivElement; update(current: RemoteDevice): void; };
};

export function mountRemoteDevice(ctx: DevicesContext): RemoteApi {
  const { list, host, bindTip, toolRow, appRow, smoothRow, autoCloseRow, actionSignature, actionRow, searchField, tabBody, iconButton, t, explorer, shareTab, deviceTabs, tabColumn, live, appsOf, shownApps, actionsOf, filterActions, seconds } = ctx;


  function remoteBody(device: RemoteDevice, quickMail: HTMLElement) {
    const key = `r:${device.id}`;
    const toolRows = h("div", {});
    const toolList = list<RemoteTool>(toolRows, tool => JSON.stringify([host.language(), tool.id, device.name]),
      tool => toolRow(device, tool));
    const appHost = h("div", {});
    const appList = list<AppItem>(appHost, app => JSON.stringify([host.language(), app.name, app.version, app.use]), appRow(device));
    const appSearch = searchField("appsSearch", () => ctx.render());
    let latest = device;
    const actionHost = h("div", {});
    const actionList = list<SavedAction>(actionHost, actionSignature, actionRow(device));
    const actionSearch = searchField("searchActions", () => ctx.render());
    const toolsBody = tabBody(toolRows);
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
    const actionsBody = tabBody(actionHost);

    const shellNote = h("span", { class: "setting-note" });
    const terminal = iconButton(t("openTerminalDefault"), "terminal", "outlined");
    const copyMade = copyButton({
      label: t("copyShellCommand"), class: "outlined", copied: t("shellCommandCopied"),
      // The app writes the pasteboard. The webview loses the click after an awaited call, so it could not.
      copy: () => desktop.copyShellCommand(latest.id), onError: error => host.fail(error),
    });
    const copy = copyMade;
    terminal.button.addEventListener("click", () => {
      void whileOpening([terminal], () => desktop.openShell(latest.id)).catch(error => host.fail(error));
    });
    // Each way into the other device is one row. A new way is another row in this list.
    const terminalRow = h("div", { class: "device-row" },
      h("span", { class: "action-icon" }, icon("square-terminal")),
      h("div", { class: "device-row-text" }, h("strong", {}, t("connectTerminal")), shellNote),
      h("div", { class: "device-end" }, terminal.root, copy.root));
    const screenState = h("span", { class: "setting-note" });
    const screen = iconButton(t("openScreenTip"), "monitor-up", "outlined");
    const quickScreen = ctx.labelButton(t("connectScreen"), "monitor");
    // Both buttons open the same screen, so both say that it opens: macOS shows its window a few seconds later.
    for (const trigger of [screen.button, quickScreen.button]) trigger.addEventListener("click", () => {
      void whileOpening([screen, { ...quickScreen, opening: t("appsOpening") }], () => desktop.openScreen(latest.id)).catch(error => host.fail(error));
    });
    const screenRow = h("div", { class: "device-row", "data-connect-screen": "" },
      h("span", { class: "action-icon" }, icon("monitor")),
      h("div", { class: "device-row-text" }, h("strong", {}, t("connectScreen")), screenState),
      h("div", { class: "device-end shell-buttons" }, screen.root));
    const filesState = h("span", { class: "setting-note" });
    const filesOpen = iconButton(t("openFilesTip"), "folder-open", "outlined");
    const quickFiles = ctx.labelButton(t("connectFiles"), "folder");
    for (const trigger of [filesOpen.button, quickFiles.button]) {
      trigger.addEventListener("click", () => explorer.open({ id: latest.id, name: latest.name }, trigger));
    }
    const filesRow = h("div", { class: "device-row" },
      h("span", { class: "action-icon" }, icon("folder")),
      h("div", { class: "device-row-text" }, h("strong", {}, t("connectFiles")), filesState),
      h("div", { class: "device-end shell-buttons" }, filesOpen.root));
    const connectBody = tabBody(h("div", { class: "device-rows" }, terminalRow, screenRow, filesRow));

    const toolsPanel = tabColumn(toolsBody);
    toolsPanel.append(h("section", { class: "device-shortcuts" }, h("h3", {}, t("deviceShortcuts")),
      h("div", {}, quickScreen.root, quickFiles.root, quickMail)));
    const share = shareTab(device);
    const tabs = deviceTabs(key, fill(t("tabListOther"), { name: device.name }), [
      { id: "tools", title: "tools", icon: "layout-grid", panel: toolsPanel },
      { id: "apps", title: "sectionApplications", icon: "app-window", panel: tabColumn(appsBody, h("div", { class: "tab-head" }, appSearch.root, gearBox)) },
      { id: "actions", title: "sectionActions", icon: "square-terminal", panel: tabColumn(actionsBody, h("div", { class: "tab-head" }, actionSearch.root)) },
      { id: "connect", title: "tabConnect", icon: "plug-zap", panel: tabColumn(connectBody) },
      { id: "share", title: "tabShare", icon: "share-2", panel: share.panel },
    ], true, () => {});

    // An offline device says so and offers the check here, not only in the menu.
    const check = ctx.labelButton(t("deviceCheckNow"), "refresh-cw");
    check.button.addEventListener("click", () => {
      void whileOpening([{ ...check, opening: t("deviceChecking") }], () => ctx.checkReach(latest.id));
    });
    const offline = emptyState({ icon: "plug-zap", title: t("deviceOffline"), text: t("deviceOfflineNote"), action: check.root, class: "device-offline" });
    const root = h("div", { class: "device-body", "data-remote": "" }, tabs.root, offline);

    return {
      root,
      update(current: RemoteDevice): void {
        only([tabs.root, offline], [current.online === true ? tabs.root : offline]);
        const found = live.get(current.id);
        const known = (found?.tools ?? current.tools).filter(tool => tools.some(({ id }) => id === tool.id));
        toolList.sync(known);
        // A device that refuses, or a link that fails, says so where the tools would count.
        const toolsError = found?.error
          ? (isLinkError(found.error) ? t("remoteLost") : fill(t(found.error as "localOnly"), { name: current.name }))
          : "";
        toolsBody.say(toolsError || (known.length === 0 ? t("toolsNone") : ""), toolsError !== "");
        const toolsOn = known.filter(tool => tool.running).length;
        tabs.summary("tools", toolsError ? "" : fill(t("tabToolsSummary"), { on: toolsOn, total: known.length }), false,
          toolsError ? "" : fill(t("tabToolsTip"), { on: toolsOn, total: known.length }));

        latest = current;
        const shareState = share.update(current);
        // The tab shows a dot while the connections wait ready there, and three dots while they open.
        const shareOpening = !shareState.ready && shareState.shared && current.online === true;
        tabs.summary("share", shareState.ready ? t("hubShareReady") : shareOpening ? "…" : "", shareState.ready, shareState.ready ? t("tabShareReadyTip") : shareOpening ? t("tabSharePendingTip") : "");
        const state = appsOf(current.id);
        const listed = state.apps ?? [];
        const denied = state.permitted === false;
        const use = found?.permissions?.capabilities?.includes("useApplications") === true;
        // The device says whether its shell is on. Only the person at that device turns it on. Until it has
        // answered, a terminal is not held back: the device itself refuses one that needs the shell.
        const grant = found?.shell ?? null;
        const on = grant !== null && (grant.until === "untilOff" || grant.until > seconds());
        const shown = denied ? [] : shownApps(current, listed, appSearch.query(), on || !found);
        appList.sync(shown);
        // The device says whether it allowed applications. Until it answers, the tab says that it is reading.
        let message = "";
        if (denied) message = fill(t("appsNotAllowed"), { name: current.name });
        else if (!state.apps) message = state.error ? t(isLinkError(state.error) ? "remoteLost" : "appsUnavailable") : t("appsLoading");
        if (!message && listed.length === 0) message = t("appsNone");
        if (!message && shown.length === 0) message = t("appsEmpty");
        appsBody.say(message);
        // The lines only show for a device that lets this one use its applications, and while its list shows.
        const showMirrorSettings = use && !denied && state.apps !== undefined;
        setHidden(gearBox, !showMirrorSettings);
        if (!showMirrorSettings) settings.close();
        smooth.update({ shown: showMirrorSettings, name: current.name, remote: state.smooth });
        autoClose.update({ shown: showMirrorSettings });
        // Off says so inside the tab, so the tab name keeps its room.
        const appsOpen = listed.filter(app => app.open).length;
        tabs.summary("apps", !denied && state.apps ? String(appsOpen) : "", false, !denied && state.apps ? fill(t("tabAppsTip"), { n: appsOpen }) : "");

        const actionState = actionsOf(current.id);
        const actionsDenied = actionState.permitted === false;
        const listedActions = actionsDenied ? [] : actionState.actions ?? [];
        const matching = filterActions(listedActions, actionSearch.query());
        actionList.sync(matching);
        // The device says whether it allowed actions. Until it answers, the tab says that it is reading.
        let actionsMessage = "";
        if (actionsDenied) actionsMessage = fill(t("actionsNotAllowed"), { name: current.name });
        else if (!actionState.actions) {
          actionsMessage = actionState.error ? t(isLinkError(actionState.error) ? "remoteLost" : "actionsUnavailable") : t("actionsLoading");
        }
        if (!actionsMessage && actionState.actions) {
          actionsMessage = listedActions.length === 0 ? t("remoteActionsNone") : matching.length === 0 ? t("actionsNoMatch") : "";
        }
        actionsBody.say(actionsMessage);
        tabs.summary("actions", actionsDenied || !actionState.actions ? "" : String(listedActions.length), false,
          actionsDenied || !actionState.actions ? "" : fill(t("tabActionsTip"), { n: listedActions.length }));

        const until = !on ? t("off") : grant.until === "untilOff" ? t("deviceShellOnUntilOff")
          : fill(t("deviceShellOn"), { time: formatClock(grant.until, host.language()) });
        const { sharing, screenText, screenReady, filesText, filesReady } = connectState(current);
        // The tab shows a dot while a way in is on, and nothing while all are off.
        tabs.summary("connect", on || sharing ? t("tabOn") : "", on || sharing !== undefined, on || sharing ? t("somethingOn") : "");
        fadeText(shellNote, on ? until : t("connectOff"));
        terminal.disable(on ? undefined : t("connectOff"), t("openTerminalTip"));
        copy.disable(on ? undefined : t("connectOff"), t("copyShellCommand"));

        fadeText(filesState, filesText);
        quickFiles.disable(filesReady ? undefined : filesText);
        quickScreen.disable(screenReady ? undefined : screenText);
        filesOpen.disable(filesReady ? undefined : filesText, t("openFilesTip"));
        setAttribute(filesOpen.button, "aria-label", filesReady ? t("openFilesTip") : filesText);
        fadeText(screenState, screenText);
        screen.disable(screenReady ? undefined : screenText, t("openScreenTip"));
        setAttribute(screen.button, "aria-label", screenReady ? t("openScreenTip") : screenText);
      },
    };
  }

  /**
   * What the Screen and Files ways into a device say, and whether they open. The Connect tab and the buttons of the row
   * read it here, so both say the same. Only the person at that device turns either on.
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
    const filesError = found?.filesError;
    const filesText = filesError
      ? (isLinkError(filesError) ? t("remoteLost") : isRefusal(filesError) ? fill(t(filesError), { name: current.name }) : t("filesIo"))
      : !found?.files ? t("filesReading") : !sharing ? t("filesOffThere") : filesSummary(sharing);
    const filesReady = !filesError && sharing !== undefined;
    return { sharing, screenText, screenReady, filesText, filesReady };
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
