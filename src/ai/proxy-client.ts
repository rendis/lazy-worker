import {
  builtInClient, desktop, noClientModels, type ClientModels, type ClientRoute, type ProviderModels, type ProviderServerState, type ProxyApp,

} from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { moreMenu } from "../ui/menus";
import { errorKey, ModelPicker, modelName } from "../ui/model-picker";
import { only, setHidden } from "../ui/motion";
import { formatMoment } from "../ui/time";
import { actionButton, confirmInline, copyButton, iconButton, infoTip, quickStartSwitch, setOpening, settingRow, textField, textLink, tip } from "../ui/ui";
import { card, enter, glide, leave, places } from "../ui/cards";
import { collapse, disclosure, h, icon, setCollapse, setText } from "../ui/dom";
import type { ProxyContext } from "./proxy-context";
import { appIcon, element, routeFromKey, routeKey } from "./proxy-model";
import { connectionSummary, groupApps, providerKey, providerName, summaryState, wayOf, type ProviderGroup } from "./proxy-groups";
import { readCopies, readLine, refreshInstalls, lineSignature } from "./proxy-reads";
import { sharedOf, tlsView, tlsKeyOf, readRemoteModels, deviceName } from "./proxy-devices";
import { blocked, cardStatus, command, countText, defaultCommand, hubStreams, installed, isApp, kind, lostOf, nearShare, reasonText, runningApp, title } from "./proxy-rules";
import { chipLabel, createRouteList } from "./proxy-routes";

// The cards of the client tools in Open my apps and the panel that each one has in the app window.

/** The variables a command of the user's own gets with a provider. Names only: their values stay in the launch. */
export const commandVariables = ["OPENAI_BASE_URL", "OPENAI_API_KEY", "ANTHROPIC_BASE_URL", "ANTHROPIC_AUTH_TOKEN", "LW_MODEL"];
/** The models each kind of tool asks a provider for, and the server model each one falls back to. */
const clientModels: Record<"claude" | "codex" | "custom", [keyof ClientModels, Message, keyof ProviderServerState["models"]][]> = {
  claude: [["opus", "modelOpus", "opus"], ["sonnet", "modelSonnet", "sonnet"], ["haiku", "modelHaiku", "haiku"]],
  codex: [["model", "modelCodex", "codex"]],
  custom: [["model", "modelCustom", "sonnet"]],
};

/** A client tool has a card in the grid and a panel in the modal. Both keep their elements across updates. */
type Row = {
  root: HTMLElement;
  panel: HTMLElement;
  /** The quick way to open it, in the header of a collapsed card. */
  pill: HTMLElement;
  /** Where the app goes now (its caption and the state of its dot), for the summary of a collapsed card. */
  summary: { caption: string; state: string };
  update(app: ProxyApp): void;
};
type Rows = Map<string, { signature: string; row: Row }>;

export function updateApp(ctx: ProxyContext, id: string, change: (app: ProxyApp) => ProxyApp): void {
  ctx.host.update(current => ({ ...current, apps: current.apps.map(app => app.id === id ? change(app) : app) }));
}

export function quickInput(ctx: ProxyContext, app: ProxyApp): HTMLInputElement {
  return h("input", {
    type: "checkbox", role: "switch", "data-quick-start": true, "data-action": "quick", "data-app": app.id,
    "aria-label": `${ctx.host.translate("quickStart")} ${title(app)}`,
  });
}

export function quickSwitch(ctx: ProxyContext, app: ProxyApp): { root: HTMLElement; input: HTMLInputElement } {
  const input = quickInput(ctx, app);
  const made = quickStartSwitch({ input, hint: ctx.host.quickStartHint() });
  made.root.dataset.quickName = title(app);
  return made;
}

/**
 * The wrapper carries the tooltip, because a disabled button receives no pointer events. A desktop app whose port was
 * taken after a restart gets Reopen, which asks first in the same place: `question` puts the question beside it.
 */
export function openButton(ctx: ProxyContext, app: ProxyApp, question = false) {
  const s = ctx.state;
  const button = actionButton({
    icon: "play", label: h("span", {}, ctx.host.translate("open")), attributes: { "data-action": "open", "data-app": app.id },
  });
  const label = button.querySelector("span");
  const openTip = tip({}, button);
  const asking = h("span");
  const ask = confirmInline({
    question: asking, yes: ctx.host.translate("reopenConfirm"), yesIcon: "rotate-ccw", class: "proxy-reopen-confirm", hidden: true,
    yesAttributes: { "data-action": "confirm-reopen", "data-app": app.id }, noAttributes: { "data-action": "cancel-reopen", "data-app": app.id },
  });
  if (!question) asking.remove();
  const confirm = ask.root;
  const root = h("span", { class: "proxy-open-slot" }, openTip, confirm);
  return {
    root,
    button,
    update(current: ProxyApp): void {
      const blockedBy = blocked(ctx, current);
      // A desktop app that kept running through a restart but lost its port moves only by Reopen.
      const reopen = lostOf(ctx, current)?.reopen === true;
      const confirming = reopen && s.reopening === current.id;
      only([openTip, confirm], confirming ? [confirm] : [openTip]);
      if (confirming) {
        const text = ctx.host.translate("reopenQuestion").replace("{tool}", () => title(current));
        if (asking.textContent !== text) asking.textContent = text;
      }
      button.dataset.action = reopen ? "reopen" : "open";
      // An app that is open already says so on the button, so it never looks like one that is missing.
      const isRunning = blockedBy === undefined && !reopen && runningApp(ctx, current);
      const reason = blockedBy ?? (isRunning ? "clientAppRunning" : undefined);
      // While the app opens, its button says so: a connection through another device takes a moment.
      const opening = s.openingApp === current.id || s.reopenBusy === current.id;
      button.disabled = reason !== undefined || s.reopenBusy === current.id;
      button.toggleAttribute("data-running", isRunning);
      setOpening(button, opening);
      const word = ctx.host.translate(opening ? "appsOpening" : reopen ? "reopen" : isRunning ? "openRunning" : "open");
      if (label && label.textContent !== word) label.textContent = word;
      button.setAttribute("aria-label", `${ctx.host.translate(reopen ? "reopen" : "open")} ${title(current)}`);
      // Through a device whose network inspects encrypted traffic, Open still works, and its tip warns first.
      const tlsKey = tlsKeyOf(current.route);
      const inspected = !reason && tlsKey ? tlsView(ctx, tlsKey) : undefined;
      if (reason) {
        root.dataset.tip = reasonText(ctx, current, reason);
        button.setAttribute("aria-description", reasonText(ctx, current, reason));
      } else if (inspected?.state === "inspected") {
        root.dataset.tip = inspected.text!;
        button.setAttribute("aria-description", inspected.text!);
      } else {
        delete root.dataset.tip;
        button.removeAttribute("aria-description");
      }
      const shape = reopen ? "rotate-ccw" : isRunning ? "circle-check" : s.launchedApp === current.id ? "check" : "play";
      if (setIcon(button, shape)) ctx.host.refreshIcons();
    },
  };
}

/** Swaps a button's icon only when it changes, so a steady state keeps its element. */
export function setIcon(button: HTMLElement, name: string): boolean {
  if ((button.dataset.icon ?? "play") === name) return false;
  button.dataset.icon = name;
  button.firstElementChild!.replaceWith(icon(name));
  return true;
}

export function tipButton(ctx: ProxyContext, action: string, app: ProxyApp, name: string, label: Message, variant = ""): HTMLElement {
  return iconButton({
    icon: name, label: ctx.host.translate(label), class: variant || undefined, attributes: { "data-action": action, "data-app": app.id },
  }).root;
}

function createClientRow(ctx: ProxyContext, app: ProxyApp): Row {
  const s = ctx.state;
  const routeBody = element("proxy-route-body");
  const routeTitle = element("proxy-route-title");
  const custom = defaultCommand(app) === undefined;
  const t = ctx.host.translate;
  const toolKind = kind(app);
  const cardQuick = { input: quickInput(ctx, app) };
  const quick = quickSwitch(ctx, app);
  const cardOpen = openButton(ctx, app);
  const open = openButton(ctx, app, true);
  // On a hub route, how many connections its link carries now, of how many it can.
  const streamsValue = h("span", { class: "proxy-streams-value" });
  const streamsRow = h("div", { class: "collapse", inert: true }, h("div", {},
    settingRow({
      icon: "activity",
      label: h("span", { class: "route-head-title" }, h("span", { class: "setting-label" }, t("linkStreams")), infoTip({ text: "" })),
      control: streamsValue,
    })));
  // The card and the modal each copy the line the route runs. The wrapper holds the tip of a disabled button.
  // The app copies the line itself: a key goes to the pasteboard only, marked concealed, and never to this page.
  const lineCopy = () => copyButton({
    label: t("copyCommand"),
    copy: () => ctx.host.saved().then(() => desktop.copyProxyCommand(app.id)).then(copied => { if (copied.session) void readCopies(ctx); }),
    onError: error => ctx.host.fail(errorKey(error, "copyFailed")),
  });
  const copy = lineCopy();
  const cardCopy = lineCopy();
  const code = h("code");
  const field = (textField({ class: "proxy-command-field", attributes: { type: "text", "data-command": app.id, hidden: true, "aria-label": t("proxyCommand"), autocomplete: "off", spellcheck: "false" } }) as HTMLInputElement);
  // A built-in tool is copy only: its line is the one its route runs.
  // Copy is the main action of the line. Edit and Delete are in its More menu, and Delete asks in its row, because it cannot be undone.
  const more = custom && moreMenu({
    label: t("proxyCommandMore"), class: "outlined", fail: error => ctx.host.fail(errorKey(error, "saveFailed")),
    choices: () => [{
      glyph: "pencil", label: t("edit"), run: () => {
        if (s.locked) return;
        s.editingApp = app.id;
        ctx.calls.render();
        field.focus();
      },
    }, {
      glyph: "trash-2", label: t("remove"), danger: true, question: t("proxyDeleteConfirm"),
      run: () => { if (!s.locked) ctx.host.update(current => ({ ...current, apps: current.apps.filter(entry => entry.id !== app.id) })); },
    }],
  });
  const viewLinks = h("span", { class: "proxy-app-links" }, copy.root, more ? more.root : undefined);
  // A copied line with a key of its own is listed under the command while it lives: when, the line with its key
  // masked, and Revoke, like an API key.
  const copyList = h("ul", { class: "copy-list", "aria-label": t("copiedLines") });
  const copyBlock = h("div", { class: "collapse copy-block", inert: true }, h("div", {}, copyList));
  const editLinks = h("span", { class: "proxy-app-links", hidden: true },
    tipButton(ctx, "save", app, "check", "save", "confirm"), tipButton(ctx, "cancel", app, "x", "cancel"));
  const hint = h("p", { class: "setting-note proxy-command-hint", hidden: true }, t("proxyCommandHint"));

  // Where it goes: a chip on the card opens the list of every server, grouped by the computer it leaves from.
  const chipDot = h("span", { class: "route-chip-dot", "aria-hidden": "true" });
  const chipText = h("span", { class: "route-chip-text" });
  const chip = h("button", {
    type: "button", class: "route-chip", "data-action": "pick", "data-app": app.id, "aria-haspopup": "dialog",
    "aria-expanded": "false", "aria-controls": "proxy-route-window",
  }, chipDot, chipText, icon("chevron-down"));
  const chipTip = tip({ class: "route-chip-tip" }, chip);
  const routes = createRouteList(ctx, app);
  const chipWrap = h("div", { class: "route-chip-wrap" }, chipTip);

  // The models of the chosen provider server, in the modal: they come from that server unless the user picks others.
  const pickers = clientModels[toolKind].map(([field, label, fallback]) => ({
    field, label, fallback,
    picker: new ModelPicker(t, value => updateApp(ctx, app.id, current => ({ ...current, models: { ...current.models, [field]: value } }))),
  }));
  const variables = toolKind === "custom" && h("div", { class: "client-variables" },
    h("span", { class: "setting-label" }, t("variablesTitle")),
    h("ul", {}, ...commandVariables.map(name => h("li", {}, h("code", {}, name)))),
    h("p", { class: "setting-note" }, t("variablesNote")));
  const modelsWrap = h("div", { class: "collapse", inert: true }, h("div", {},
    settingRow({
      icon: "layers", class: "route-models-row", plain: true,
      label: h("div", { class: "route-models" },
        h("span", { class: "setting-label route-models-title" }, t("routeModels")),
        h("div", { class: "route-models-lines" }, ...pickers.map(({ label, picker }) => h("div", { class: "client-line" },
          h("span", { class: "provider-model-label" }, t(label)), picker.root))),
        variables),
    })));

  /** The models of the server a route names, its template, and the lists it answered, while it is on. */
  function modelSource(route: ClientRoute): {
    models: ProviderModels; template: string; listed?: { anthropic: string[]; responses: string[] }; loading?: string; note?: string;
  } | undefined {
    if (route.kind === "provider") {
      const server = ctx.providers.servers().find(entry => entry.id === route.server);
      return server?.on ? { models: server.models, template: server.template, listed: ctx.providers.models(server.id) } : undefined;
    }
    if (route.kind === "hubProvider") {
      const server = sharedOf(ctx, route);
      return server?.on && server.models ? { models: server.models, template: server.template } : undefined;
    }
    if (route.kind !== "deviceProvider") return undefined;
    // Its full list comes from that device, which asks its provider with its own key there.
    const server = sharedOf(ctx, route);
    if (!server?.on || !server.models) return undefined;
    const list = s.remoteModels.get(`${route.device} ${server.id}`);
    return {
      models: server.models, template: server.template,
      listed: typeof list === "object" ? list : undefined,
      loading: list === "loading" ? t("modelLoading").replace("{device}", () => deviceName(ctx, route.device)) : undefined,
      note: list === "failed" ? t("modelListFailed") : undefined,
    };
  }

  function renderModels(current: ProxyApp, isOpen: boolean): void {
    const { route } = current;
    if (isOpen && route.kind === "deviceProvider" && !blocked(ctx, current) && s.locked === undefined) void readRemoteModels(ctx, route.device, route.server);
    const latest = modelSource(route);
    setCollapse(modelsWrap, latest !== undefined);
    if (!latest) return;
    // Claude Code takes the provider's Anthropic ids, Codex its Responses ids, and a command of its own both.
    const { listed, models: own } = latest;
    const recommended = ctx.providers.recommended(latest.template);
    const side = toolKind === "claude" ? ["anthropic"] as const : toolKind === "codex" ? ["responses"] as const
      : ["anthropic", "responses"] as const;
    const serverModels = toolKind === "codex" ? [own.codex, own.codexReview ?? "", own.codexSubagent ?? ""]
      : toolKind === "claude" ? [own.opus, own.sonnet, own.haiku]
        : [own.opus, own.sonnet, own.haiku, own.codex];
    for (const { field, label, fallback, picker } of pickers) {
      const set = own[fallback] ?? "";
      picker.set({
        label: t(label),
        recommended: [...serverModels, ...side.flatMap(name => recommended[name])],
        options: listed ? side.flatMap(name => listed[name]) : [],
        value: current.models[field],
        empty: set ? t("modelServer").replace("{model}", modelName(set)) : t("modelServerNone"),
        disabled: s.locked !== undefined,
        loading: latest.loading,
        note: latest.note,
      });
    }
  }

  // One line, always there, so a card keeps its height whatever it says. A long one ends with an ellipsis and its tip.
  const status = h("span", { class: "proxy-card-status" });
  const statusTip = tip({ class: "proxy-card-status-tip" }, icon("triangle-alert"), status);
  // What kind of app it is, under its name: a command for the terminal, or an app of the desktop.
  const sub = h("span", { class: "visually-hidden proxy-card-sub" });
  // A small bolt at the end of that line says the app is marked for Quick start.
  const quickMark = tip({ class: "proxy-card-quick", text: t("quickLegend"), attributes: { role: "img", "aria-label": t("quickLegend") } }, icon("zap"));
  // An app that is not installed offers its official install page in place of a disabled Open.
  const install = actionButton({
    icon: "book-open", label: h("span", {}, t("installHow")), class: "install-button", attributes: { "data-action": "install", "data-app": app.id },
  });
  const installTip = tip({ class: "proxy-install-tip", text: t("installHowTip"), attributes: { hidden: true } }, install);
  cardOpen.root.classList.add("proxy-card-open");
  // Inside its provider's card, an app reads as its way: the desktop app, the terminal tool, or the terminal for an added app.
  const way = wayOf(app);
  const wayWords = t(way === "app" ? "wayApp" : way === "code" ? "wayCode" : "clientKindTerminal");
  // A collapsed card opens each way from a pill: its icon says what a press does, and a terminal tool copies its line beside it.
  // The four icons share one place and cross-fade by `data-shape` (play, check, install, reopen); a green dot grows in when it is open.
  const pillWord = h("span", {}, wayWords);
  const pillButton = h("button", { type: "button", class: "proxy-pill", "data-action": "open", "data-app": app.id },
    h("span", { class: "proxy-pill-glyph" }, icon("play"), icon("circle-check"), icon("book-open"), icon("rotate-ccw")),
    h("i", { class: "proxy-pill-dot", "aria-hidden": "true" }), pillWord);
  // An open app disables its pill with `aria-disabled`, so its tip still shows on hover.
  const pillTip = tip({ class: "proxy-pill-tip" }, pillButton);
  const pillCopy = lineCopy();
  const pill = h("span", { class: "proxy-pill-group", "data-shape": "play" }, pillTip, !isApp(app) && pillCopy.root);
  const summary = { caption: "", state: "none" };
  const { root, link } = card({
    id: `proxy-app-${app.id}`,
    className: "proxy-card proxy-app-card proxy-way",
    link: { "data-action": "toggle", "data-app": app.id, "aria-haspopup": "dialog", "aria-expanded": "false", "aria-controls": "proxy-modal" },
    icon: icon(way === "app" ? "app-window" : "terminal"),
    name: wayWords,
    afterName: quickMark,
    middle: [sub, chipWrap, statusTip],
    end: [h("span", { class: "proxy-card-actions" }, !isApp(app) && cardCopy.root, installTip, cardOpen.root)],
  });
  // Quick start lives in the app's window, so a card holds only what it is, where it goes, and its action.
  sub.id = `proxy-app-${app.id}-kind`;
  link.setAttribute("aria-describedby", sub.id);
  // The link names the app in full (`Claude Code`), since its visible name is only the way.
  link.removeAttribute("aria-labelledby");
  link.setAttribute("aria-label", app.name);
  // The route also changes from inside the window, first among its rows.
  const routeValue = h("span", { class: "route-link-text" });
  const routeLink = textLink({
    label: [routeValue, icon("chevron-right")], class: "route-link",
    attributes: { "data-action": "pick", "data-app": app.id, "aria-haspopup": "dialog", "aria-controls": "proxy-route-window" },
  });
  const routeRow = settingRow({ icon: "route", label: h("span", { class: "setting-label" }, t("routeRow")), control: routeLink });
  // The line the route runs, to copy for any terminal. Its copies with a key list under it while they live.
  const commandRow = settingRow({
    icon: "terminal", class: "proxy-command-row", plain: true,
    label: h("div", { class: "proxy-command-main" },
      h("span", { class: "proxy-command-title" }, h("span", { class: "setting-label" }, t("proxyCommand")), infoTip({ text: t("clientCommandTip") })),
      code, field, hint, copyBlock),
    control: h("span", { class: "proxy-command-actions" }, viewLinks, editLinks),
  });
  // The line for a terminal is for one who wants it, so it waits in a disclosure.
  const terminal = disclosure({ label: [h("span", { class: "setting-label" }, t("terminalUse"))] }, commandRow);
  // `data-door` names the control that opens this part of the window, so the search finds its rows and gets to them.
  const panel = h("div", { class: "proxy-modal-panel", "data-app": app.id, "data-door": `.tool-row-link[data-app="${CSS.escape(app.id)}"]`, hidden: true },
    routeRow,
    modelsWrap,
    streamsRow,
    settingRow({ icon: "zap", label: h("span", { class: "setting-label" }, t("quickStart")), control: quick.root }),
    terminal.trigger, terminal.root,
    h("footer", { class: "proxy-modal-footer" }, open.root));

  return {
    root,
    panel,
    pill,
    summary,
    update(current) {
      const present = installed(ctx, current);
      const isOpen = s.modalOpen && s.subject?.kind === "app" && s.subject.id === current.id;
      const editing = isOpen && s.editingApp === current.id;
      const picking = s.pickerApp === current.id;
      root.toggleAttribute("data-missing", !present);
      root.toggleAttribute("data-picking", picking);
      link.setAttribute("aria-expanded", String(isOpen));
      const route = current.route;
      const selected = routeKey(route);
      const off = s.locked !== undefined;
      // The chip: a gray dot for no proxy, green while the route can open, amber while it cannot.
      const reason = blocked(ctx, current);
      const label = chipLabel(ctx, route);
      const caption = route.kind === "plan" ? t("thisDevice") : label;
      if (chipText.textContent !== caption) chipText.textContent = caption;
      chipDot.dataset.state = route.kind === "plan" ? "none" : reason && reason !== "proxyNotDetected" ? "warning" : "ok";
      summary.caption = caption;
      summary.state = chipDot.dataset.state;
      chip.setAttribute("aria-expanded", String(picking));
      chip.setAttribute("aria-label", t("routeChipLabel").replace("{tool}", () => title(current)).replace("{route}", () => label));
      chip.disabled = off;
      routeLink.disabled = off;
      if (routeValue.textContent !== label) routeValue.textContent = label;
      const missing = s.installs !== undefined && !present && builtInClient(current.id) !== undefined;
      only([installTip, cardOpen.root, cardCopy.root], missing ? [installTip] : [cardOpen.root, cardCopy.root]);
      // The pill: install when missing, the row's own question after a lost port, else open (a running app only says so).
      const lost = lostOf(ctx, current)?.reopen === true;
      const running = !missing && !lost && blocked(ctx, current) === undefined && runningApp(ctx, current);
      setText(pillWord, missing ? t("installHow") : wayWords);
      pillButton.dataset.action = missing ? "install" : lost ? "expand" : "open";
      pill.toggleAttribute("data-on", running);
      pill.toggleAttribute("data-missing", missing);
      pill.toggleAttribute("data-opening", s.openingApp === current.id);
      pill.dataset.shape = missing ? "install" : lost ? "reopen" : running || s.launchedApp === current.id ? "check" : "play";
      // An app that is open, or whose route cannot open it, keeps its pill but says so, with the reason the open row gives.
      const stopped = missing || lost ? undefined : blocked(ctx, current);
      const pillReason = stopped ? reasonText(ctx, current, stopped) : running ? t("alreadyOpen") : undefined;
      pillButton.setAttribute("aria-disabled", String(running || stopped !== undefined));
      pillButton.setAttribute("aria-busy", String(s.openingApp === current.id));
      pillButton.setAttribute("aria-label", `${t(missing ? "installHow" : lost ? "reopen" : "open")} ${title(current)}`);
      if (pillReason) {
        pillTip.dataset.tip = pillReason;
        pillButton.setAttribute("aria-description", pillReason);
      } else {
        delete pillTip.dataset.tip;
        pillButton.removeAttribute("aria-description");
      }
      install.disabled = s.locked !== undefined;
      quickMark.toggleAttribute("data-on", current.quickStart);
      quickMark.tabIndex = current.quickStart ? 0 : -1;
      quickMark.setAttribute("aria-hidden", String(!current.quickStart));
      const kindWord = t(isApp(current) ? "clientKindApp" : "clientKindTerminal");
      if (sub.textContent !== kindWord) sub.textContent = kindWord;
      if (off) chipTip.dataset.tip = s.locked!;
      else chipTip.dataset.tip = label;
        if (picking && routes.root.parentElement !== routeBody) {
          routeBody.replaceChildren(routes.root);
          routeTitle.textContent = title(current);
        }
        if (picking) routes.update(current, selected, off);
      const line = cardStatus(ctx, current);
      if (status.textContent !== line.text) status.textContent = line.text;
      statusTip.toggleAttribute("data-warning", line.warning);
      // An open app lights up: its mark takes its brand color and its line a teal dot.
      statusTip.toggleAttribute("data-running", line.running === true);
      root.toggleAttribute("data-running", line.running === true);
      if (line.tip) {
        statusTip.dataset.tip = line.tip;
        statusTip.tabIndex = 0;
      } else {
        delete statusTip.dataset.tip;
        statusTip.removeAttribute("tabindex");
      }
      for (const { input } of [quick, cardQuick]) {
        input.checked = current.quickStart;
        input.disabled = !present || s.locked !== undefined;
      }
      if (more) {
        more.button.disabled = s.locked !== undefined;
        more.setLabel(s.locked ?? t("proxyCommandMore"));
      }
      open.update(current);
      cardOpen.update(current);
      const inUse = hubStreams(ctx, current);
      setCollapse(streamsRow, inUse !== undefined);
      if (inUse !== undefined) {
        const value = countText(ctx, "linkStreamsOf", inUse);
        if (streamsValue.textContent !== value) streamsValue.textContent = value;
        streamsValue.toggleAttribute("data-warning", inUse >= s.linkStreams.limit * nearShare);
        const info = streamsRow.querySelector<HTMLElement>(".option-info");
        if (info) {
          info.dataset.tip = countText(ctx, "linkStreamsTip", inUse);
          info.setAttribute("aria-label", info.dataset.tip);
        }
      }
      // The modal keeps the panel it shows while it closes.
      setHidden(panel, s.subject?.kind !== "app" || s.subject.id !== current.id);
      renderModels(current, isOpen);
      // Through the Pass-through of a device, a desktop app gets a proxy that lives only while it runs, so no line holds it.
      const throughDevice = route.kind === "devicePlan" || route.kind === "hubPassThrough";
      // The line is the one the route runs, as the app builds it: `•••` stands for a key, `<port>` for a port of each launch.
      if (isOpen) readLine(ctx, current);
      const known = s.commandLines.get(current.id);
      const fresh = known?.signature === lineSignature(ctx, current) ? known : undefined;
      const lineText = fresh?.line?.line ?? (fresh?.error ? reasonText(ctx, current, fresh.error) : command(current));
      if (code.textContent !== lineText) code.textContent = lineText;
      code.toggleAttribute("data-muted", fresh?.line === undefined);
      if (!editing) field.value = command(current);
      only([code, field], editing ? [field] : [code]);
      // A command that is being edited stays in view.
      if (editing) terminal.set(true);
      // A route with a key copies a line with a key of its own. A desktop app through a device cannot use one.
      const keyed = route.kind !== "plan";
      const copyOff: Message | undefined = s.locked !== undefined ? undefined : throughDevice && isApp(current) ? "copyNeedsCode"
        : keyed ? blocked(ctx, current) : undefined;
      for (const { button, root: tip } of [copy, cardCopy, pillCopy]) {
        button.disabled = s.locked !== undefined || copyOff !== undefined;
        tip.dataset.tip = s.locked ?? (copyOff ? reasonText(ctx, current, copyOff) : t(keyed ? "copyKeyedLine" : "copyLine"));
        button.setAttribute("aria-label", t(keyed ? "copyKeyedLine" : "copyLine"));
      }
      // The copied lines of this tool, newest first. Each one ends with Revoke, its idle time, or its route.
      const own = s.copies.filter(entry => entry.app === current.id).sort((a, b) => b.at - a.at);
      const copiesKey = JSON.stringify([own, document.documentElement.lang]);
      if (copyList.dataset.copies !== copiesKey) {
        copyList.dataset.copies = copiesKey;
        copyList.replaceChildren(...own.map(entry => {
          const revoke = iconButton({
            icon: "shield-off", label: t("copyRevokeOne"), class: "danger",
            attributes: { "data-action": "revoke-copy", "data-app": current.id, "data-copy": entry.id },
          }).root;
          // The line came from the app with its key masked. It is set as text.
          return h("li", {},
            h("time", { class: "setting-note" }, formatMoment(entry.at, document.documentElement.lang)),
            h("code", { class: "copy-line" }, entry.line),
            revoke);
        }));
        ctx.host.refreshIcons();
      }
      setCollapse(copyBlock, own.length > 0);
      only([viewLinks, editLinks], editing ? [editLinks] : [viewLinks]);
      setHidden(hint, !editing);
    },
  };
}


/** The cards of Open my apps. They keep their elements, and the card of a tool that is added opens in its place. */
export function mountClients(ctx: ProxyContext) {
  const s = ctx.state;
  const apps = element("proxy-apps");
  const appPanels = element("proxy-app-panels");
  const routeBody = element("proxy-route-body");
  const clientRows: Rows = new Map();

  async function launch(app: ProxyApp): Promise<void> {
    // A desktop app that runs is open already, so Quick start leaves it as it is.
    if (!installed(ctx, app) || runningApp(ctx, app)) return;
    const reason = blocked(ctx, app);
    if (reason) {
      ctx.host.fail(reason === "providerOffOn" ? "providerOff" : reason === "passThroughOffOn" ? "passThroughOff" : reason);
      return;
    }
    if (s.openingApp === app.id) return;
    s.openingApp = app.id;
    ctx.calls.render();
    try {
      if (["provider", "deviceProvider", "hubProvider"].includes(app.route.kind)) {
        await desktop.launchWithProvider(app.id, app.models.model || null);
      } else {
        await desktop.launchProxyApp(app.id);
      }
      s.launchedApp = app.id;
      window.setTimeout(() => {
        if (s.launchedApp === app.id) s.launchedApp = undefined;
        ctx.calls.render();
        // A desktop app that opened runs now, so its Open waits.
        if (isApp(app)) refreshInstalls(ctx);
      }, 1400);
    } catch (error) {
      ctx.host.fail(errorKey(error, "proxyLaunchFailed"));
    }
    s.openingApp = undefined;
    ctx.calls.render();
  }

  /**
   * The card of each provider. Collapsed it is one line: its mark and name, a pill for each way of opening it, and where
   * they go. Expanded it is the row of each way, under the state of the provider. Each card keeps its own state while the
   * page lives.
   */
  type Card = {
    root: HTMLElement; name: HTMLElement; pills: HTMLElement; rows: HTMLElement; body: ReturnType<typeof collapse>;
    summaryDot: HTMLElement; summaryText: HTMLElement; liveText: HTMLElement; chevron: ReturnType<typeof iconButton>; signature: string;
    /** The provider's name, which the chevron's label carries. */
    title: string;
  };
  const cards = new Map<string, Card>();
  const expanded = new Set<string>();

  function setExpanded(key: string, open: boolean): void {
    if (open) expanded.add(key);
    else expanded.delete(key);
    const card = cards.get(key);
    if (!card) return;
    const t = ctx.host.translate;
    card.root.toggleAttribute("data-open", open);
    card.body.set(open);
    // What the header offers follows the state at once, so a press during the motion turns it round.
    card.pills.inert = open;
    card.chevron.button.setAttribute("aria-expanded", String(open));
    card.chevron.setLabel(`${t(open ? "aiCollapse" : "aiExpand")} ${card.title}`);
  }

  function providerCard(group: ProviderGroup): Card {
    const name = providerName(group);
    const signature = JSON.stringify([name, group.apps[0].icon, document.documentElement.lang]);
    let entry = cards.get(group.key);
    if (!entry) {
      const nameBox = h("div", { class: "proxy-provider-name" });
      const pills = h("div", { class: "proxy-provider-pills" });
      const summaryDot = h("span", { class: "route-chip-dot", "aria-hidden": "true" });
      const summaryText = h("span");
      const liveText = h("span");
      const chevron = iconButton({ icon: "chevron-down", label: ctx.host.translate("aiExpand"), class: "proxy-provider-chevron", attributes: { "aria-expanded": "false" } });
      const rows = h("div", { class: "proxy-provider-rows" });
      const body = collapse(rows);
      body.root.classList.add("proxy-provider-body");
      const head = h("div", { class: "proxy-provider-head" }, nameBox, pills,
        h("div", { class: "proxy-provider-summary" }, summaryDot, summaryText),
        h("div", { class: "proxy-provider-live" }, h("i", { "aria-hidden": "true" }), liveText),
        chevron.root);
      const root = h("section", { class: "proxy-provider-card", "data-provider": group.key }, head, body.root);
      chevron.button.setAttribute("aria-controls", `proxy-provider-${group.key}`);
      rows.id = `proxy-provider-${group.key}`;
      chevron.button.addEventListener("click", () => setExpanded(group.key, !expanded.has(group.key)));
      // The empty part of the header toggles too, as a convenience for the pointer: the chevron stays the control for the keyboard.
      head.addEventListener("click", event => {
        if (event.target instanceof Element && event.target.closest("button, a, input, select, label, [role=menu], [role=menuitem], .proxy-pill-group, .tip")) return;
        setExpanded(group.key, !expanded.has(group.key));
      });
      entry = { root, name: nameBox, pills, rows, body, summaryDot, summaryText, liveText, chevron, signature: "", title: name };
      cards.set(group.key, entry);
    }
    if (entry.signature !== signature) {
      entry.signature = signature;
      entry.title = name;
      entry.root.setAttribute("aria-label", name);
      entry.name.replaceChildren(appIcon(group.apps[0]), h("strong", {}, name));
      ctx.host.refreshIcons();
      // The chevron says the name and the language of the moment (a new card, a renamed provider, a language switch).
      setExpanded(group.key, expanded.has(group.key));
    }
    return entry;
  }

  /** Keeps each provider's card and each app's row across updates, so their controls can animate between states. */
  function reconcile(container: HTMLElement, rows: Rows, build: (app: ProxyApp) => Row): void {
    const first = rows.size === 0;
    const groups = groupApps(s.settings!.apps);
    // Measuring costs a layout, so it happens only when a card arrives.
    const before = !first && groups.some(group => !cards.has(group.key)) ? places(container) : undefined;
    const added: HTMLElement[] = [];
    const labels = [
      ctx.host.translate("open"), ctx.host.translate("proxyMissing"), ctx.host.translate("clientCommandTip"), ctx.host.translate("routeNormal"),
      ctx.host.translate("wayApp"), ctx.host.translate("wayCode"), ctx.host.translate("clientKindTerminal"),
    ];
    let built = false;
    for (const group of groups) {
      const isNew = !cards.has(group.key);
      const card = providerCard(group);
      if (isNew && !first) added.push(card.root);
      for (const app of group.apps) {
        const signature = JSON.stringify([app.name, app.icon, labels]);
        let entry = rows.get(app.id);
        if (entry?.signature !== signature) {
          const row = build(app);
          if (entry) {
            entry.row.root.replaceWith(row.root);
            entry.row.panel.replaceWith(row.panel);
            entry.row.pill.replaceWith(row.pill);
          } else {
            appPanels.append(row.panel);
            card.rows.append(row.root);
            card.pills.append(row.pill);
          }
          entry = { signature, row };
          rows.set(app.id, entry);
          built = true;
        }
        entry.row.update(app);
      }
      // The ways in their saved order inside the card.
      group.apps.forEach((app, index) => {
        const root = rows.get(app.id)!.row.root;
        if (card.rows.children[index] !== root) card.rows.insertBefore(root, card.rows.children[index] ?? null);
        const pill = rows.get(app.id)!.row.pill;
        if (card.pills.children[index] !== pill) card.pills.insertBefore(pill, card.pills.children[index] ?? null);
      });
      // The header says where the ways go and whether the provider is open, in the language of the moment.
      const states = group.apps.map(app => rows.get(app.id)!.row.summary);
      const t = ctx.host.translate;
      const summaryText = connectionSummary(states.map(entry => entry.caption), count => t("connectionsCount").replace("{n}", String(count)));
      if (card.summaryText.textContent !== summaryText) card.summaryText.textContent = summaryText;
      card.summaryDot.dataset.state = summaryState(states.map(entry => entry.state));
      const live = group.apps.some(app => runningApp(ctx, app));
      card.liveText.parentElement!.toggleAttribute("data-on", live);
      const liveWords = t(live ? "liveApp" : "statusOpensAsUsual");
      if (card.liveText.textContent !== liveWords) card.liveText.textContent = liveWords;
    }
    for (const [id, entry] of rows) {
      if (s.settings!.apps.every(app => app.id !== id)) {
        entry.row.panel.remove();
        entry.row.root.remove();
        entry.row.pill.remove();
        rows.delete(id);
      }
    }
    for (const [key, card] of cards) {
      if (groups.some(group => group.key === key)) continue;
      leave(card.root);
      cards.delete(key);
    }
    // A card that is closing keeps its place and does not count for the order.
    groups.forEach((group, index) => {
      const root = cards.get(group.key)!.root;
      const placed = [...container.children].filter(child => !child.hasAttribute("data-leaving"));
      if (placed[index] !== root) container.insertBefore(root, placed[index] ?? null);
    });
    // An app is running when any way of its provider is, so the mark takes its brand color.
    for (const group of groups) {
      cards.get(group.key)!.root.toggleAttribute("data-running", group.apps.some(app => runningApp(ctx, app)));
    }
    if (built) ctx.host.refreshIcons();
    added.forEach(enter);
    if (before) glide(before);
  }

  function renderApps(): void {
    reconcile(apps, clientRows, app => createClientRow(ctx, app));
  }

  function findApp(target: EventTarget | null): { action: string; app: ProxyApp } | undefined {
    const control = target instanceof Element ? target.closest<HTMLElement>("[data-action]") : null;
    const app = s.settings?.apps.find(entry => entry.id === control?.dataset.app);
    return control && app ? { action: control.dataset.action!, app } : undefined;
  }

  function act(event: Event): void {
    const found = findApp(event.target);
    if (!found) return;
    const { action, app } = found;
    const control = event.target as HTMLInputElement;
    // A switch or radio reports its new value in `change`. Rendering on its click would undo it first.
    if (event.type === "click" && ["quick", "route"].includes(action)) return;
    // Every one of these saves the list of clients, which only the person at that device may change.
    const saving = ["quick", "route", "save", "revoke-copy", "reopen", "confirm-reopen"];
    if (s.locked && saving.includes(action)) return;
    if (event.type === "change") {
      if (action === "quick") updateApp(ctx, app.id, current => ({ ...current, quickStart: control.checked }));
      // Another provider starts from its own models.
      const route = action === "route" ? routeFromKey(control.value) : undefined;
      if (route) {
        updateApp(ctx, app.id, current => ({ ...current, route, models: noClientModels }));
        // A choice closes the list, and the focus goes back to its chip.
        ctx.calls.setPicker(undefined, true);
      }
      return;
    }
    if (action === "pick") {
      ctx.calls.setPicker(s.pickerApp === app.id ? undefined : app.id, false);
      return;
    }
    if (action === "open") void launch(app);
    // A way that needs its question (a lost port) is answered in its own row, so the card opens to it.
    if (action === "expand") {
      setExpanded(providerKey(app), true);
      // The pill goes inert with the card open, so the focus moves to the button of the row it asked for.
      clientRows.get(app.id)?.row.root.querySelector<HTMLElement>('button[data-action="reopen"], button[data-action="open"]')?.focus({ preventScroll: true });
      return;
    }
    if (action === "install") void desktop.openProxyInstallPage(app.id).catch(error => ctx.host.fail(errorKey(error, "proxyLaunchFailed")));
    // Reopen quits an app, which cannot be undone, so it asks first in the same place.
    if (action === "reopen") s.reopening = app.id;
    if (action === "cancel-reopen") s.reopening = undefined;
    if (action === "confirm-reopen") {
      s.reopening = undefined;
      s.reopenBusy = app.id;
      void desktop.reopenProxyApp(app.id)
        .then(() => {
          s.launchedApp = app.id;
          window.setTimeout(() => {
            if (s.launchedApp === app.id) s.launchedApp = undefined;
            ctx.calls.render();
          }, 1400);
        })
        .catch(error => ctx.host.fail(errorKey(error, "proxyLaunchFailed")))
        .finally(() => {
          s.reopenBusy = undefined;
          refreshInstalls(ctx);
          ctx.calls.render();
        });
    }
    if (action === "revoke-copy") {
      const id = (event.target as Element).closest<HTMLElement>("[data-copy]")?.dataset.copy;
      if (id) void desktop.revokeProxyCopy(id).catch(() => {}).then(() => readCopies(ctx));
    }
    if (action === "toggle") {
      ctx.calls.setPicker(undefined, false);
      ctx.calls.setModal({ kind: "app", id: app.id }, (event.target as Element).closest<HTMLElement>("[data-action]")!);
      return;
    }
    if (action === "cancel") s.editingApp = undefined;
    if (action === "save") {
      const value = appPanels.querySelector<HTMLInputElement>(`[data-command="${app.id}"]`)!.value.trim();
      if (!value) return;
      updateApp(ctx, app.id, current => ({ ...current, command: value === defaultCommand(app) ? null : value }));
      s.editingApp = undefined;
    }
    ctx.calls.render();
    // The focus follows the question of Reopen and comes back to its button.
    const slot = (event.target as Element).closest(".proxy-open-slot");
    if (action === "reopen") slot?.querySelector<HTMLElement>('[data-action="confirm-reopen"]')?.focus();
    if (action === "cancel-reopen") slot?.querySelector<HTMLElement>('[data-action="reopen"]')?.focus();
  }

  for (const container of [apps, appPanels, routeBody]) {
    container.addEventListener("click", act);
    container.addEventListener("change", act);
  }
  appPanels.addEventListener("keydown", event => {
    const field = event.target instanceof HTMLInputElement && event.target.dataset.command;
    if (!field) return;
    if (event.key === "Enter") appPanels.querySelector<HTMLElement>(`[data-action="save"][data-app="${field}"]`)?.click();
    if (event.key === "Escape") {
      // Escape leaves the edit first. The modal stays open.
      event.stopPropagation();
      appPanels.querySelector<HTMLElement>(`[data-action="cancel"][data-app="${field}"]`)?.click();
    }
  });

  return { render: renderApps, launch };
}
