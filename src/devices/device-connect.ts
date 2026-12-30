import { type DiscoveredDevice, desktop } from "../bridge/desktop";
import { type Message } from "../i18n/messages";
import { note, h, icon, fill, setText, setAttribute } from "../ui/dom";
import { fadeText, focusShown, hideNow, only, setHidden } from "../ui/motion";
import { textField, settingRow as settingRowOf, infoTip, tip, actionButton, emptyState } from "../ui/ui";
import { askKnown, rememberExplained, wasExplained } from "../ui/permission";
import { mountWindow } from "../ui/windows";
import { resultPanel, connectVisual } from "../ui/success";
import { mutualSection } from "./device-mutual";
import type { AppWindow } from "../ui/windows";
import type { DevicesContext } from "./device-context";
import { type Row } from "./device-context";

/** The codes that a failed pairing can end with, in plain words. Any other code shows the generic text. */
const pairErrors: Record<string, Message> = {
  wrongCode: "pairWrongCode", pairingCodeInvalid: "pairCodeShort", pairingClosed: "pairClosedThere", pairingBusy: "pairBusy",
  pairingHostMismatch: "pairHostMismatch", pairingFailed: "pairFailed", pairingSaveFailed: "pairSaveFailed", pairingSelf: "pairSelf",
  pairingKnownHere: "pairKnownHere", pairingKnownThere: "pairKnownThere",
  sshUnreachable: "pairUnreachable", sshRefused: "pairRemoteOff", sshDenied: "pairDenied", sshTimeout: "pairTimeout", pairingTimeout: "pairTimeout",
  sshHostKeyChanged: "pairHostKeyChanged", sshHostKeyUnknown: "pairHostKeyUnknown", destinationInvalid: "addressInvalid",
  secretStoreFailed: "secretStoreFailed",
};
/** After these the window does not let the user press Pair again until the user goes back or changes a field. */
const stopErrors = new Set(["pairingHostMismatch", "sshHostKeyChanged"]);
type Found = DiscoveredDevice & { id: string };
type Chosen = { name: string; host: string; port: number; pairing: DiscoveredDevice["pairing"] };
type AddStep = "client" | "choose" | "address" | "access" | "pair" | "done";
/** The two halves of the window: this device controls another one, or another one controls this one. */
type Mode = "control" | "allow";
/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type ConnectApi = {
  codeFilter: (text: string) => string;
  settleIcons: () => void;
  renderFound: () => void;
  renderAddress: () => void;
  renderPairForm: () => void;
  addOverlay: AppWindow;
  /** Opens Connect a device from `trigger`: on its question, or on one of its halves. A code that waits here always shows. */
  openConnect: (trigger: HTMLElement, mode?: Mode) => void;
  /** Draws what the screens share: which one shows, its title, and the buttons of the title bar. */
  renderConnect: () => void;
};

export function mountConnectDevice(ctx: DevicesContext): ConnectApi {
  const { iconButton, t, bindTip, host, list, bind, overlayRow, kindIcon, oneLine, setOpen, filtered, addButton } = ctx;


  // ---- Connect a device: who controls whom, then the screens of each answer. The window has one size per kind of screen
  // (`sizeOf`) and moves from one to the other. Nothing inside a screen changes it ----
  // ---- Control another device: choose a device on this network or type its address, then pair with its code ----
  const addWindow = document.getElementById("add-device-window")!;
  const addBody = document.getElementById("add-device-body")!;
  const addTitle = document.getElementById("add-device-title")!;
  const addBack = document.getElementById("add-device-back") as HTMLButtonElement;
  const addClose = document.getElementById("add-device-close") as HTMLButtonElement;
  let found: Found[] = [];
  let scanning = false;
  let scanError: Message | undefined;
  let scanSequence = 0;
  let selected: Chosen | undefined;
  let step: AddStep = "choose";
  /** The device came from a typed address, so going back leads to that field, with its text. */
  let typed = false;
  /** The search that repeats while the list shows, so a pairing window that opens later is found. */
  let rescanTimer: number | undefined;
  const rescanEvery = 3000;
  let pairBusy = false;
  let pairLocked = false;
  let pairErrorKey: Message | undefined;
  /** Changes when the window closes or goes back, so the answer of an old pairing does not touch the new screen. */
  let addAttempt = 0;

  const rescan = iconButton(t("addSearchAgain"), "refresh-cw", "outlined");
  bindTip(rescan, "addSearchAgain");
  const foundNote = note();
  const foundRows = h("div", { class: "device-rows" });
  const foundSignature = (device: Found): string => JSON.stringify([host.language(), device.name, device.host, device.port]);
  const foundList = list<Found>(foundRows, foundSignature, foundRow);
  const addressField = (textField({ attributes: { type: "text", autocomplete: "off", autocapitalize: "off", spellcheck: "false", inputmode: "url" } }) as HTMLInputElement);
  bind(addressField, "addAddressPlaceholder", "placeholder");
  bind(addressField, "addAddressLabel", "aria-label");
  const addressNext = iconButton(t("continue"), "arrow-right", "confirm");
  bindTip(addressNext, "continue");
  addressNext.button.type = "submit";
  const addressError = note(true);
  const addressForm = h("form", { class: "pair-form", novalidate: true },
    settingRowOf({ icon: "network", label: addressField, plain: true, control: h("div", { class: "device-end" }, addressNext.root) }),
    addressError.root,
    bind(h("p", { class: "setting-note pair-hint" }), "addAddressHint"));
  const addressRow = settingRowOf({
    as: "button", icon: "network", label: bind(h("span"), "addEnterAddress"), note: bind(h("span", { class: "setting-note" }), "addAddressHint"), control: icon("chevron-right"), class: "step-row",
  });
  addressRow.addEventListener("click", () => {
    showStep("address");
    focusShown(addressField);
  });
  const chooseStep = h("div", { class: "pair-step" },
    h("div", { class: "device-subhead" }, bind(h("h3"), "addFound"), rescan.root),
    foundNote.root, foundRows, addressRow);
  const addressStep = h("div", { class: "pair-step" }, addressForm);

  const summaryName = h("strong");
  const summaryWhere = h("span", { class: "setting-note" });
  const accountField = (textField({ class: "pair-field", attributes: { type: "text", autocomplete: "username", autocapitalize: "off", spellcheck: "false", maxlength: "32" } }) as HTMLInputElement);
  const accountInfo = infoTip();
  // The account that an open pairing window announced is shown as text, with a lock, and cannot be changed.
  const accountFixedName = h("span", { class: "pair-account-name" });
  const accountFixed = tip({ class: "pair-account-fixed", attributes: { tabindex: "0", hidden: true } }, accountFixedName, icon("lock-keyhole"));
  bind(accountFixed, "addAccountShown", "data-tip");
  bind(accountInfo, "addAccountHelp", "data-tip");
  bind(accountInfo, "addAccountHelp", "aria-label");
  bind(accountField, "addAccountPlaceholder", "placeholder");
  bind(accountField, "addAccount", "aria-label");
  const account = overlayRow("user-round", "addAccount", "label", accountField, accountFixed);
  account.text.append(" ", accountInfo);
  const accountError = note(true);
  const codeField = (textField({ class: "pair-code-field", attributes: { type: "text", inputmode: "numeric", autocomplete: "one-time-code", spellcheck: "false", placeholder: "000 000", "aria-describedby": "pair-code-hint" } }) as HTMLInputElement);
  const code = overlayRow("key-round", "addCode", "label", codeField);
  const pairLabel = h("span");
  const pairButton = actionButton({ type: "submit", tone: "primary", icon: "link", label: pairLabel });
  const pairError = note(true);
  pairError.root.setAttribute("aria-live", "polite");
  // Who opens the connection decides which of the two needs remote access, so the step says it where it is this one.
  const keepHint = h("p", { class: "setting-note pair-hint", hidden: true });
  const pairStep = h("form", { class: "pair-step pair-form", novalidate: true },
    h("div", { class: "device-row" }, icon("monitor"), h("div", { class: "device-row-text" }, summaryName, summaryWhere)),
    account.root, accountError.root, code.root, keepHint,
    bind(h("p", { class: "setting-note pair-hint", id: "pair-code-hint" }), "addCodeHint"),
    pairError.root,
    h("div", { class: "guide-actions" }, pairButton));
  // The end of a pairing that worked: the two devices connect, and the window stays with what the person can do next.
  const addDone = actionButton({ tone: "primary", icon: "check", label: bind(h("span"), "pairDone") });
  // A system that no device can control has no other direction to offer.
  const mutual = desktop.system.can.controlled ? mutualSection(ctx, { accessMissing: () => ctx.accessMissing(), showCode: () => openConnect(addButton, "allow") }) : undefined;
  const addResult = resultPanel({ visual: connectVisual(), actions: [addDone], next: mutual?.root });
  const doneStep = h("div", { class: "pair-step pair-result" }, addResult.root);
  // Windows can come without its SSH client. Nothing here works without it, so it goes first, with what it is and what Windows asks.
  const clientLabel = h("span");
  const clientInstall = actionButton({ tone: "primary", icon: "download", label: clientLabel });
  const clientError = note(true);
  const clientStep = h("div", { class: "pair-step pair-result" }, emptyState({
    icon: "square-terminal", title: bind(h("h2"), "sshClientTitle"), text: bind(h("p", { class: "setting-note" }), "sshClientWhy"),
    action: clientInstall, more: [bind(h("p", { class: "setting-note" }), "sshClientNext"), clientError.root],
  }));
  let installing = false;
  let clientErrorKey: Message | undefined;
  // A device that dials opens its link to this one, so this one must take connections. The step says so before the code,
  // with the button that turns remote access on. A system without an SSH server cannot control such a device.
  const { remoteLogin } = desktop.system.can;
  const accessTitle = h("h2");
  const accessWhy = h("p", { class: "setting-note" });
  const accessLabel = h("span");
  const accessEnable = actionButton({ tone: "primary", icon: "shield-check", label: accessLabel });
  const accessStep = h("div", { class: "pair-step pair-result" }, emptyState({
    icon: remoteLogin ? "shield-check" : "monitor", title: accessTitle, text: accessWhy, action: remoteLogin ? accessEnable : undefined,
  }));
  // The window first asks for the result, not for who shows the code. Each answer leads to its own screens.
  let mode: Mode | undefined;
  const { controlled } = desktop.system.can;
  /**
   * The picture of an answer: the device that is controlled, with the pointer of who controls it. The other one shows a
   * window that the person here moves; this one shows its code while the pointer of the other comes in.
   */
  const picture = (controlledHere: boolean): HTMLElement => h("span", { class: "answer-picture", "data-shape": controlledHere ? "laptop" : "monitor", "aria-hidden": "true" },
    h("span", { class: "answer-screen" }, controlledHere ? h("span", { class: "answer-code" }, "482 913") : h("span", { class: "answer-window" }, h("i"), h("i"), h("i"))),
    h("span", { class: "answer-foot" }),
    h("span", { class: "answer-pointer" }, icon("mouse-pointer-2"), bind(h("span"), controlledHere ? "answerOther" : "answerYou")));
  const answer = (value: Mode, label: Message, words: Message): HTMLElement => {
    const button = h("button", { type: "button", class: "connect-answer", "data-mode": value },
      picture(value === "allow"),
      bind(h("strong"), label), bind(h("span", { class: "setting-note" }), words));
    button.addEventListener("click", () => {
      showMode(value);
      focusShown(addBack);
    });
    return button;
  };
  const controlAnswer = answer("control", "modeControl", "modeControlNote");
  const startStep = h("div", { class: "connect-start" },
    h("div", { class: "connect-answers" }, controlAnswer, answer("allow", "modeAllow", "modeAllowNote")),
    bind(h("p", { class: "setting-note" }), "modeBothNote"));
  const controlHalf = h("div", { class: "connect-half" }, clientStep, chooseStep, addressStep, accessStep, pairStep, doneStep);
  addBody.append(startStep, controlHalf);

  /** Shows the screens of one answer, or the question again. Leaving an answer ends what it was doing: a search, or a code that waited. */
  function showMode(next: Mode | undefined): void {
    const before = mode;
    mode = next;
    if (before === "control") stopSearch();
    if (before === "allow") ctx.stopAllow();
    if (next === "allow") ctx.startAllow();
    if (next === "control") startControl();
    renderConnect();
  }

  const stepTitles: Record<AddStep, Message> = {
    client: "modeControl", choose: "modeControl", address: "addEnterAddress", access: "modeControl", pair: "addCodeTitle", done: "addDevice",
  };
  /** How big the window is: just the question, a list, or the code beside every permission. */
  const sizeOf = (shown: Mode | undefined): string =>
    shown === undefined ? "question"
      : shown === "allow" ? (ctx.allowStage() === "setup" || ctx.allowStage() === "open" ? "code" : "list")
        : step === "address" || step === "pair" ? "form" : "list";
  function renderConnect(): void {
    mutual?.render();
    const allowing = mode === "allow";
    addWindow.dataset.size = sizeOf(mode);
    only([startStep, controlHalf, ctx.allowBody], [mode === undefined ? startStep : allowing ? ctx.allowBody : controlHalf]);
    const title = mode === undefined ? "addDevice" : allowing ? (ctx.allowStage() === "done" ? "addDevice" : "modeAllow") : stepTitles[step];
    addTitle.dataset.text = title;
    fadeText(addTitle, t(title));
    // A result has nothing before it, and a system that nobody controls has no question to go back to.
    const first = step === "choose" || step === "client";
    setHidden(addBack, mode === undefined || (allowing ? ctx.allowStage() === "done" : step === "done" || (first && !controlled)));
    // While a code waits, the close button says that it also ends the pairing.
    const closeKey = allowing && ctx.allowStage() === "open" ? "pairClosePairing" : "close";
    if (addClose.dataset.label !== closeKey) addClose.dataset.label = closeKey;
    setAttribute(addClose, "aria-label", t(closeKey));
  }

  function renderAccess(): void {
    const name = selected?.name ?? "";
    setText(accessTitle, fill(t(remoteLogin ? "addDialsTitle" : "addDialsUnsupported"), { name }));
    setText(accessWhy, fill(t(remoteLogin ? "addDialsWhy" : "addDialsUnsupportedWhy"), { name }));
    fadeText(accessLabel, t(ctx.enabling ? "remoteAccessEnabling" : "remoteAccessEnable"));
    accessEnable.disabled = ctx.enabling;
    accessEnable.setAttribute("aria-busy", String(ctx.enabling));
  }
  accessEnable.addEventListener("click", () => {
    const target = selected;
    const attempt = addAttempt;
    void ctx.enableAccess(accessEnable).then(() => {
      if (attempt !== addAttempt || step !== "access" || !target) return;
      if (ctx.accessMissing()) renderAccess();
      else choose(target);
    });
    renderAccess();
  });

  function renderClient(): void {
    fadeText(clientLabel, t(installing ? "sshClientInstalling" : "sshClientInstall"));
    clientInstall.disabled = installing;
    clientInstall.setAttribute("aria-busy", String(installing));
    clientError.set(clientErrorKey ? t(clientErrorKey) : "");
  }

  async function installClient(): Promise<void> {
    installing = true;
    clientErrorKey = undefined;
    renderClient();
    try {
      await desktop.installSshClient();
      await ctx.refresh();
    } catch (error) {
      // A cancelled prompt is the person's own choice, so it shows nothing.
      if (error !== "adminCanceled") clientErrorKey = "sshClientInstallFailed";
    }
    installing = false;
    renderClient();
    if (step !== "client" || clientErrorKey || ctx.overview?.thisDevice.sshClient === false) return;
    showStep("choose");
    if (!addOverlay.isOpen()) return;
    focusShown(addressRow);
    void scan();
  }
  clientInstall.addEventListener("click", () => { void installClient(); });

  const addAccountValid = (text: string): boolean => /^[A-Za-z0-9_][A-Za-z0-9_.-]{0,31}$/.test(text);
  const accountFilter = (text: string): string => text.replace(/[^A-Za-z0-9_.-]/g, "").slice(0, 32);
  const addressFilter = (text: string): string => text.replace(/[^A-Za-z0-9.:\-[\]%]/g, "").slice(0, 80);
  const digitsOf = (text: string): string => text.replace(/\D/g, "").slice(0, 6);
  /** The code in two groups of three, as the other device shows it. */
  const codeFilter = (text: string): string => {
    const digits = digitsOf(text);
    return digits.length > 3 ? `${digits.slice(0, 3)} ${digits.slice(3)}` : digits;
  };

  function foundRow(device: Found): Row<Found> {
    let latest = device;
    const where = device.port === 22 ? device.host : `${device.host}:${device.port}`;
    // The badge fades in and out beside the chevron when the device opens or closes its pairing window,
    // so the row keeps its element and its height.
    const open = h("span", { class: "setting-note found-pairing", "aria-hidden": "true" }, icon("radio"), t("addPairingOpen"));
    const root = h("button", { type: "button", class: "device-row found-row" },
      kindIcon("desktop"),
      h("div", { class: "device-row-text" }, oneLine(h("strong", {}, device.name)), h("span", { class: "setting-note" }, where)),
      open,
      icon("chevron-right"));
    root.addEventListener("click", () => choose({
      name: latest.name, host: latest.host, port: latest.port, pairing: latest.pairing,
    }));
    return {
      root,
      update(next) {
        latest = next;
        const announced = next.pairing !== null;
        open.toggleAttribute("data-open", announced);
        open.setAttribute("aria-hidden", String(!announced));
        root.toggleAttribute("data-pairing", announced);
      },
    };
  }

  function settleIcons(): void {
    if (ctx.built) {
      ctx.built = false;
      host.refreshIcons();
    }
  }

  function renderFound(): void {
    rescan.disable(scanning ? t("addSearching") : undefined, t("addSearchAgain"));
    rescan.button.toggleAttribute("aria-busy", scanning);
    // Every device can be chosen: one whose code did not reach this network still shows it on its screen. The ones that
    // announce it go first.
    const pairing = found.filter(device => device.pairing !== null);
    foundList.sync([...pairing, ...found.filter(device => device.pairing === null)]);
    const text = scanning && !found.length ? t("addSearching")
      : scanError ? t(scanError) : !found.length ? t("addNoneFound") : pairing.length ? "" : t("addNonePairing");
    foundNote.set(text);
    settleIcons();
  }


  /** Searches the network. A quiet search is the repeat of the list: it shows no progress, and it keeps the list when it fails. */
  async function scan(quiet = false): Promise<void> {
    window.clearTimeout(rescanTimer);
    const current = ++scanSequence;
    // macOS may ask to find devices on the network at the first search, so the first one says what for.
    if (!quiet && desktop.system.name === "macos" && !wasExplained("localNetwork")) {
      if (!(await askKnown("localNetwork", t, rescan.button))) {
        if (current !== scanSequence) return;
        found = [];
        scanError = "discoverySkipped";
        renderFound();
        return;
      }
      rememberExplained("localNetwork");
      if (current !== scanSequence) return;
    }
    if (!quiet) {
      scanning = true;
      renderFound();
    }
    try {
      const result = await desktop.discoverDevices();
      if (current !== scanSequence) return;
      found = result.map(device => ({ ...device, id: `${device.host}:${device.port}` }));
      scanError = undefined;
    } catch {
      if (current !== scanSequence) return;
      if (!quiet) {
        found = [];
        scanError = "discoveryFailed";
      }
    }
    scanning = false;
    renderFound();
    // Repeat while the list shows, so a window that opens after this one is found.
    rescanTimer = window.setTimeout(() => {
      if (addOverlay.isOpen() && step === "choose") void scan(true);
    }, rescanEvery);
  }

  /** A name or an address, with an optional port. The app checks it again before it connects. */
  function parseAddress(text: string): { host: string; port: number | null } | "invalid" | undefined {
    const value = text.trim();
    if (!value) return undefined;
    const port = (digits: string): number | undefined =>
      /^\d{1,5}$/.test(digits) && Number(digits) >= 1 && Number(digits) <= 65535 ? Number(digits) : undefined;
    const v6 = (address: string): boolean =>
      /^[0-9A-Fa-f:.]{2,45}(%[A-Za-z0-9]{1,15})?$/.test(address) && address.split(":").length > 2;
    if (value.startsWith("[")) {
      const end = value.indexOf("]");
      if (end < 0 || !v6(value.slice(1, end))) return "invalid";
      const rest = value.slice(end + 1);
      if (!rest) return { host: value.slice(1, end), port: null };
      const number = rest.startsWith(":") ? port(rest.slice(1)) : undefined;
      return number === undefined ? "invalid" : { host: value.slice(1, end), port: number };
    }
    const colons = value.split(":").length - 1;
    if (colons > 1) return v6(value) ? { host: value, port: null } : "invalid";
    const [name, digits] = value.split(":");
    const number = colons === 1 ? port(digits) : null;
    if (number === undefined) return "invalid";
    const labels = name.split(".");
    const ipv4 = /^\d{1,3}(\.\d{1,3}){3}$/.test(name) && labels.every(label => Number(label) <= 255);
    const dns = name.length <= 253 && !/^\d+$/.test(labels[labels.length - 1]) &&
      labels.every(label => /^[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?$/.test(label));
    return ipv4 || dns ? { host: name, port: number } : "invalid";
  }

  function renderAddress(): void {
    const parsed = parseAddress(addressField.value);
    const bad = parsed === "invalid";
    addressField.toggleAttribute("aria-invalid", bad);
    addressError.set(bad ? t("addressInvalid") : "");
    addressNext.disable(parsed === undefined || bad ? t(bad ? "addressInvalid" : "continue") : undefined, t("continue"));
  }

  function renderPairForm(): void {
    const user = accountField.value;
    const bad = user !== "" && !addAccountValid(user);
    accountField.toggleAttribute("aria-invalid", bad);
    accountError.set(bad ? t("addAccountInvalid") : "");
    pairError.set(pairErrorKey ? t(pairErrorKey) : "");
    fadeText(pairLabel, t(pairBusy ? "addPairing" : "addPair"));
    const dials = selected?.pairing?.dials === true;
    const ready = (dials || addAccountValid(user)) && digitsOf(codeField.value).length === 6 && !pairBusy && !pairLocked;
    if (pairButton.disabled !== !ready) pairButton.disabled = !ready;
    pairButton.setAttribute("aria-busy", String(pairBusy));
    for (const field of [accountField, codeField]) field.readOnly = pairBusy;
    const fixed = selected?.pairing?.account;
    if (fixed !== undefined) {
      setText(accountFixedName, fixed);
      setAttribute(accountFixed, "aria-label", `${t("addAccount")}: ${fixed}. ${t("addAccountShown")}`);
    }
    only([accountField, accountFixed], fixed !== undefined ? [accountFixed] : [accountField]);
    setHidden(accountInfo, fixed !== undefined);
    setHidden(account.root, dials);
    setHidden(keepHint, !dials);
    if (dials) setText(keepHint, fill(t("addDialsKeep"), { name: selected?.name ?? "" }));
    setText(summaryName, selected?.name ?? "");
    setText(summaryWhere, selected ? (selected.port === 22 ? selected.host : `${selected.host}:${selected.port}`) : "");
  }

  function showStep(next: AddStep): void {
    step = next;
    const shown = { client: clientStep, choose: chooseStep, address: addressStep, access: accessStep, pair: pairStep, done: doneStep }[next];
    only([clientStep, chooseStep, addressStep, accessStep, pairStep, doneStep], [shown]);
    renderPairForm();
    renderAccess();
    renderConnect();
  }

  function choose(device: Chosen): void {
    // An answer of the search that is still running must not change the list under this step.
    scanSequence += 1;
    scanning = false;
    window.clearTimeout(rescanTimer);
    selected = device;
    pairLocked = false;
    pairErrorKey = undefined;
    codeField.value = "";
    // The account of an open pairing window fills the field. Without one, the field is empty and the user types it.
    const dials = device.pairing?.dials === true;
    accountField.value = dials ? "" : device.pairing?.account ?? "";
    if (dials && (!remoteLogin || ctx.accessMissing())) {
      showStep("access");
      focusShown(remoteLogin ? accessEnable : addBack);
      return;
    }
    showStep("pair");
    focusShown(accountField.value || dials ? codeField : accountField);
  }

  function goBack(): void {
    if (mode === "allow" || step === "choose" || step === "client") {
      showMode(undefined);
      focusShown(controlAnswer);
      return;
    }
    const again = typed && step !== "address";
    typed = false;
    addAttempt += 1;
    pairBusy = false;
    selected = undefined;
    codeField.value = "";
    pairErrorKey = undefined;
    accountField.value = "";
    showStep(again ? "address" : "choose");
    focusShown(again ? addressField : addressRow);
    if (!again) void scan(true);
  }

  addDone.addEventListener("click", () => addOverlay.close());
  /** Ends the search and an attempt that waits, and clears what was typed. */
  function stopSearch(): void {
    mutual?.clear();
    scanSequence += 1;
    window.clearTimeout(rescanTimer);
    scanning = false;
    addAttempt += 1;
    pairBusy = false;
    selected = undefined;
    addressField.value = "";
    accountField.value = "";
    codeField.value = "";
    pairErrorKey = undefined;
    typed = false;
  }

  const addOverlay = mountWindow(addWindow, addClose, { onClose: () => {
    // A successful pairing opened the detail and hid the old trigger.
    if (mode === "control" && step === "done") ctx.detailHost.querySelector<HTMLElement>(".device-pane[data-open] h1")?.focus();
    stopSearch();
    ctx.stopAllow();
    mode = undefined;
  } });

  /** Shows the first step of the half that controls another device, and searches. */
  function startControl(): void {
    found = [];
    scanError = undefined;
    const missing = ctx.overview?.thisDevice.sshClient === false;
    showStep(missing ? "client" : "choose");
    renderAddress();
    renderClient();
    if (!missing && addOverlay.isOpen()) void scan();
  }

  function openConnect(trigger: HTMLElement, wanted?: Mode): void {
    const next = !controlled ? "control" : ctx.overview?.thisDevice.pairing.open === true ? "allow" : wanted;
    if (!addOverlay.isOpen()) {
      if (!ctx.allowBody.isConnected) addBody.append(ctx.allowBody);
      // The first screen shows at once, so it never fades from the one the window closed on.
      for (const [node, on] of [[startStep, next === undefined], [controlHalf, next === "control"], [ctx.allowBody, next === "allow"]] as const) hideNow(node, !on);
      addWindow.dataset.size = sizeOf(next);
      addOverlay.open(trigger, addClose);
    }
    showMode(next);
    if (next === undefined) focusShown(controlAnswer);
    if (next === "control") focusShown(step === "client" ? clientInstall : addressRow);
  }

  async function submitPair(): Promise<void> {
    if (!selected || pairBusy) return;
    const target = selected;
    const attempt = addAttempt;
    pairBusy = true;
    pairErrorKey = undefined;
    renderPairForm();
    try {
      const device = await desktop.pairDevice(accountField.value, target.host, target.port === 22 ? null : target.port, digitsOf(codeField.value),
        target.pairing?.dials ? target.pairing.id : undefined);
      // The new device opens its row when it appears.
      setOpen(`r:${device.id}`, true);
      pairBusy = false;
      if (attempt === addAttempt) {
        showStep("done");
        addResult.show(fill(t("pairPaired"), { name: device.name }), true);
        mutual?.show(device);
        focusShown(addDone);
      }
      await ctx.refresh();
      return;
    } catch (error) {
      pairBusy = false;
      if (attempt !== addAttempt) return;
      pairErrorKey = typeof error === "string" && Object.prototype.hasOwnProperty.call(pairErrors, error) ? pairErrors[error] : "pairGeneric";
      // A device that dials has nothing to reach from here: it did not find this one, or its window closed.
      if (target.pairing?.dials && pairErrorKey === "pairTimeout") pairErrorKey = "pairDialsTimeout";
      // A device that cannot prove who it is ends the attempt here. Going back is the way to start again.
      pairLocked = typeof error === "string" && stopErrors.has(error);
      renderPairForm();
      if (error === "wrongCode") {
        // A new code, typed or pasted over the selected one, pairs again by itself.
        codeDigits = 0;
        codeField.focus();
        codeField.select();
      }
    }
  }

  addBack.addEventListener("click", goBack);
  rescan.button.addEventListener("click", () => { void scan(); });
  addressForm.addEventListener("submit", event => {
    event.preventDefault();
    const parsed = parseAddress(addressField.value);
    if (!parsed || parsed === "invalid") return;
    typed = true;
    choose({ name: parsed.host, host: parsed.host, port: parsed.port ?? 22, pairing: null });
  });
  pairStep.addEventListener("submit", event => {
    event.preventDefault();
    void submitPair();
  });
  filtered(addressField, addressFilter, renderAddress);
  filtered(accountField, accountFilter, () => { pairLocked = false; renderPairForm(); });
  // The sixth digit pairs at once: the code is the only thing left to decide. Pair stays for a code that was pasted early.
  let codeDigits = 0;
  filtered(codeField, codeFilter, () => {
    pairLocked = false;
    renderPairForm();
    const typed = digitsOf(codeField.value).length;
    const completed = typed === 6 && codeDigits < 6;
    codeDigits = typed;
    if (completed && !pairButton.disabled) void submitPair();
  });

  addButton.setAttribute("aria-haspopup", "dialog");
  addButton.addEventListener("click", () => openConnect(addButton));
  ctx.track(() => {
    ctx.setTip(addButton.parentElement!, t("addDeviceTip"));
    setAttribute(addButton, "aria-label", t("addDevice"));
  }, false);
  return { codeFilter, settleIcons, renderFound, renderAddress, renderPairForm, addOverlay, openConnect, renderConnect };
}
