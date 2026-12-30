import { type Controller, type RemoteDevice, type RemoteTool, type SavedAction, desktop } from "../bridge/desktop";
import { type FileShare } from "../bridge/files";
import { tools } from "../app/modules";
import { h, fill, setAttribute, setText, collapse } from "../ui/dom";
import { fadeText, only, setHidden } from "../ui/motion";
import { type MenuChoice, mountPopover } from "../ui/menus";
import { actionButton, notice, settingRow, whileOpening } from "../ui/ui";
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
  /** The body of a device that this one controls, the actions of its header that it fills (Screen, Files and Terminal), and what they add to its More menu. */
  remoteBody: (device: RemoteDevice) => { root: HTMLDivElement; actions: HTMLElement[]; choices(): MenuChoice[]; update(current: RemoteDevice, peer: Controller | undefined): void; dispose(): void };
  /** The body of a device that only controls this one, or only writes to it: what it may do here. */
  peerBody: (id: string) => { root: HTMLDivElement; update(peer: Controller): void; dispose(): void };
};

export function mountRemoteDevice(ctx: DevicesContext): RemoteApi {
  const { list, host, bindTip, toolRow, appRow, smoothRow, autoCloseRow, actionSignature, actionRow, searchField, tabBody, iconButton, t, explorer, lendSection, permissionsView, deviceTabs, tabColumn, live, appsOf, shownApps, actionsOf, filterActions, seconds } = ctx;

  /** The asks that were sent, by device and capability, so one press leaves one note until what it asked for is on. */
  const asked = new Set<string>();

  function peerBody(id: string) {
    const body = tabBody();
    const view = permissionsView(id, () => {}, { title: "permsHere" });
    const title = h("span");
    const control = actionButton({ icon: "link", label: t("otherWayControl"), onClick: () => ctx.openConnect(control, "control") });
    body.scroll.append(settingRow({ icon: "arrow-left-right", label: title, note: t("otherWayMineNote"), control }), view.root, view.remove);
    return {
      root: h("div", { class: "device-body" }, h("div", { class: "peer-page" }, tabColumn(body))),
      update(peer: Controller): void {
        setText(title, fill(t("otherWayMine"), { name: peer.name }));
        view.update(peer, false);
      },
      dispose: view.dispose,
    };
  }

  function remoteBody(device: RemoteDevice) {
    const key = `r:${device.id}`;
    let latest = device;

    // "Ask for access" leaves a fixed note in the Mailbox of that device, when that device lets this one use it. It
    // grants nothing: the person at that device reads it as text and decides there.
    const canAsk = (): boolean => ctx.mailboxOf({ device: latest.id })?.granted === true;
    async function ask(what: Askable): Promise<void> {
      const mark = `${device.id}:${what}`;
      asked.add(mark);
      try {
        await desktop.mailboxSendText({ device: latest.id }, t(askNotes[what]), false);
      } catch (error) {
        asked.delete(mark);
        throw error;
      } finally {
        ctx.render();
      }
    }
    function askControl(what: Askable) {
      const mark = `${device.id}:${what}`;
      const button = ctx.labelButton(t("askAccess"), "hand");
      const text = h("span", { class: "setting-note ask-note" });
      const root = h("span", { class: "ask-access", hidden: true }, button.root, text);
      button.button.addEventListener("click", () => {
        void ask(what).catch(error => host.fail(error));
        draw();
      });
      let off = false;
      function draw(): void {
        const online = latest.online === true;
        const mailbox = canAsk();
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

    // ---- The ways into the device: Screen, Files and Terminal, the buttons of its header. ----
    const { screenSharing, remoteFiles, deviceWindows } = desktop.system.can;
    const headScreen = ctx.labelButton(t("connectScreen"), "monitor");
    headScreen.button.addEventListener("click", () => {
      void whileOpening([{ ...headScreen, opening: t("appsOpening") }], () => desktop.openScreen(latest.id)).catch(error => host.fail(error));
    });
    const headFiles = ctx.labelButton(t("connectFiles"), "folder");
    headFiles.button.addEventListener("click", () => explorer.open({ id: latest.id, name: latest.name }, headFiles.button));
    const headTerminal = ctx.labelButton(t("connectTerminal"), "square-terminal");
    headTerminal.button.addEventListener("click", () => {
      void whileOpening([{ ...headTerminal, opening: t("appsOpening") }], () => desktop.openShell(latest.id)).catch(error => host.fail(error));
    });
    /** The ways that are off there, which the person at that device can turn on: the More menu asks for each. */
    let offThere: Askable[] = [];
    let shellOn = false;
    /** Why a way does not open, and how to ask for it when only that device can turn it on. */
    function offWords(why: string, what: Askable): string {
      const how = asked.has(`${device.id}:${what}`) ? t("askAccessAsked") : canAsk() ? t("askAccessWhere") : fill(t("askAccessNoMailbox"), { name: latest.name });
      return `${why.replace(/\.$/, "")}. ${how}`;
    }

    // The tools of the device. A message about them takes the place of the list.
    const toolsNote = h("p", { class: "setting-note tools-note", hidden: true });
    // What this system lacks to open the screen and the files, or what the system of that device lacks to offer them.
    const waysLimit = h("p", { class: "setting-note ways-limit", hidden: deviceWindows }, deviceWindows ? "" : t("deviceWaysLimit"));
    const toolsPanel = tabColumn(tabBody(h("div", { class: "tools-pane" }, toolRows, toolsNote, waysLimit)));

    // What the device may do here. One that does not control this one says so, with the way to let it, and only takes
    // what this device lends it. All of it is saved here, so it stays editable while the other device is out of reach.
    const permissionsBody = tabBody();
    const allow = actionButton({ icon: "arrow-down-left", label: t("otherWayAllow"), onClick: () => ctx.openConnect(allow, "allow") });
    const oneWay = settingRow({ icon: "arrow-left-right", label: t("otherWayNone"), note: t("otherWayNoneNote"), control: desktop.system.can.controlled ? allow : undefined });
    const lend = lendSection(device);
    const permissions = permissionsView(device.id, () => tabs.select("permissions"));
    permissionsBody.scroll.append(oneWay, permissions.root, lend.root, permissions.remove);
    const tabs = deviceTabs(key, fill(t("tabListOther"), { name: device.name }), [
      { id: "tools", title: "tools", icon: "layout-grid", panel: toolsPanel },
      { id: "apps", title: "sectionApplications", icon: "app-window", panel: tabColumn(appsBody, appsHead) },
      { id: "actions", title: "sectionActions", icon: "square-terminal", panel: tabColumn(actionsBody, h("div", { class: "tab-head" }, actionSearch.root, actionsAsk.root)) },
      { id: "permissions", title: "permsHere", icon: "shield", panel: tabColumn(permissionsBody) },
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
    const deniedEnd = ctx.deniedActions(device, () => ctx.controllerOf(device.id) !== undefined);
    const offlineBox = collapse(notice({ text: offlineText, icon: "plug-zap", action: h("div", { class: "device-end" }, device.held && access.root, check.root, deniedEnd), tone: "pending", class: "device-offline" }));
    const root = h("div", { class: "device-body", "data-remote": "" }, offlineBox.root, tabs.root);

    return {
      root,
      actions: [...(screenSharing ? [headScreen.root] : []), ...(remoteFiles ? [headFiles.root] : []), headTerminal.root],
      choices(): MenuChoice[] {
        const words: Partial<Record<Askable, string>> = { files: t("connectFiles"), shell: t("connectTerminal"), screen: t("connectScreen") };
        return [
          ...(shellOn ? [{
            glyph: "copy", label: t("copyShellCommand"), done: { glyph: "check", label: t("shellCommandCopied") },
            // The app writes the pasteboard. The webview loses the click after an awaited call, so it could not.
            run: () => desktop.copyShellCommand(latest.id),
          }] : []),
          ...(canAsk() ? offThere.filter(what => !asked.has(`${device.id}:${what}`)).map(what => ({
            glyph: "hand", label: fill(t("askAccessFor"), { what: words[what] ?? "" }), tip: fill(t("askAccessTip"), { name: latest.name }),
            done: { glyph: "check", label: t("askAccessDone") }, run: () => ask(what),
          })) : []),
        ];
      },
      dispose: permissions.dispose,
      update(current: RemoteDevice, peer: Controller | undefined): void {
        latest = current;
        // One that refuses this device is no more within reach than one that is off. Its permissions here stay.
        const refused = current.refusal === "denied" ? t("deviceDeniedLine") : current.refusal === "remoteOff" ? t("deviceRemoteOffLine") : undefined;
        const offline = current.online !== true || refused !== undefined;
        const offlineReason = refused ?? t("deviceOfflineTip");
        const waits = t("deviceOfflineWaits");
        offlineBox.set(offline);
        const own = ctx.overview?.thisDevice.remoteAccess;
        const closed = current.held === true && own !== undefined && (own.remoteLogin === "off" || own.userAllowed === false);
        only([access.root, check.root, deniedEnd], [current.refusal === "denied" ? deniedEnd : current.held && closed ? access.root : check.root]);
        access.disable(ctx.enabling ? t("remoteAccessEnabling") : undefined, t("remoteAccessEnableTip"));
        fadeText(offlineText, refused ?? fill(t(closed ? "heldAccessOff" : current.held ? "heldOfflineLead" : "deviceOfflineLead"), { name: current.name }));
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

        lend.update(current, peer !== undefined);
        for (const node of [permissions.root, permissions.remove]) setHidden(node, peer === undefined);
        setHidden(oneWay, peer !== undefined);
        if (peer) permissions.update(peer, true);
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
        setHidden(headScreen.root, !has.screen);
        setHidden(headFiles.root, !has.files);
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
        shellOn = on && !offline;
        const shellOff = !offline && found !== undefined && !on;
        offThere = [
          ...(shellOff ? ["shell" as const] : []),
          ...(!offline && has.screen && screenSharing && screenOff ? ["screen" as const] : []),
          ...(!offline && has.files && remoteFiles && filesOff ? ["files" as const] : []),
        ];
        // What is on is forgotten as asked, so it can be asked for again when it goes off.
        for (const what of ["shell", "screen", "files"] as const) {
          if (!offline && found !== undefined && !offThere.includes(what)) asked.delete(`${device.id}:${what}`);
        }
        // The banner says once why nothing opens; each button says it, and what is on there, in its tip.
        headTerminal.disable(offline ? offlineReason : on ? undefined : offWords(t("connectOff"), "shell"), `${t("openTerminalTip")} ${until}.`);
        headScreen.disable(offline ? offlineReason : screenReady ? undefined : screenOff ? offWords(screenText, "screen") : screenText, screenText);
        headFiles.disable(offline ? offlineReason : filesReady ? undefined : filesOff ? offWords(filesText, "files") : filesText, filesText);
      },
    };
  }

  /**
   * What the Screen and Files ways into a device say, whether they open, and whether they are off there, which a note can
   * ask about. Only the person at that device turns either on.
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
  return { remoteBody, peerBody };
}
