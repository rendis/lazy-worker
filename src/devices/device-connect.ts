import { type DiscoveredDevice, desktop } from "../bridge/desktop";
import { type Message } from "../i18n/messages";
import { note, h, disclosure, icon, collapse, setCollapse, fill, setText, setAttribute } from "../ui/dom";
import { fadeText, focusShown, only, setHidden } from "../ui/motion";
import { textField, settingRow as settingRowOf, infoTip, tip, actionButton, emptyState } from "../ui/ui";
import { askKnown, rememberExplained, wasExplained } from "../ui/permission";
import { mountWindow } from "../ui/windows";
import { resultPanel, connectVisual } from "../ui/success";
import type { AppWindow } from "../ui/windows";
import type { DevicesContext } from "./device-context";
import { type Row } from "./device-context";

/** The codes that a failed pairing can end with, in plain words. Any other code shows the generic text. */
const pairErrors: Record<string, Message> = {
  wrongCode: "pairWrongCode", pairingCodeInvalid: "pairCodeShort", pairingClosed: "pairClosedThere", pairingBusy: "pairBusy",
  pairingHostMismatch: "pairHostMismatch", pairingFailed: "pairFailed", pairingSaveFailed: "pairSaveFailed", pairingSelf: "pairSelf",
  sshUnreachable: "pairUnreachable", sshRefused: "pairRemoteOff", sshDenied: "pairDenied", sshTimeout: "pairTimeout", pairingTimeout: "pairTimeout",
  sshHostKeyChanged: "pairHostKeyChanged", sshHostKeyUnknown: "pairHostKeyUnknown", destinationInvalid: "addressInvalid",
  secretStoreFailed: "secretStoreFailed",
};
/** After these the window does not let the user press Pair again until the user goes back or changes a field. */
const stopErrors = new Set(["pairingHostMismatch", "sshHostKeyChanged"]);
type Found = DiscoveredDevice & { id: string };
type Chosen = { name: string; host: string; port: number; pairing: DiscoveredDevice["pairing"] };
type AddStep = "client" | "choose" | "access" | "pair" | "done";
/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type ConnectApi = {
  codeFilter: (text: string) => string;
  settleIcons: () => void;
  renderFound: () => void;
  renderAddress: () => void;
  renderPairForm: () => void;
  addOverlay: AppWindow;
  /** Opens Connect a device, from `trigger`. */
  openAdd: (trigger: HTMLElement) => void;
};

export function mountConnectDevice(ctx: DevicesContext): ConnectApi {
  const { iconButton, t, bindTip, host, list, bind, overlayRow, kindIcon, oneLine, setOpen, filtered, addButton } = ctx;


  // ---- Add device: choose a device on this network or type its address, then pair with its code ----
  const addWindow = document.getElementById("add-device-window")!;
  const addBody = document.getElementById("add-device-body")!;
  const addBack = document.getElementById("add-device-back") as HTMLButtonElement;
  const addClose = document.getElementById("add-device-close") as HTMLButtonElement;
  let found: Found[] = [];
  let scanning = false;
  let scanError: Message | undefined;
  let scanSequence = 0;
  let selected: Chosen | undefined;
  let step: AddStep = "choose";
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
  // A device without an open pairing window is only an SSH server on the network. It waits behind a count,
  // so the list shows first the devices that want to pair.
  let showOthers = false;
  const otherRows = h("div", { class: "device-rows found-others-rows" });
  const otherList = list<Found>(otherRows, foundSignature, otherRow);
  const othersLabel = h("span");
  const others = disclosure({
    label: [icon("eye-off"), othersLabel], class: "device-row found-row found-others", chevron: "end",
    onChange: open => {
      showOthers = open;
      renderFound();
    },
  }, otherRows);
  const othersToggleRow = collapse(others.trigger).root;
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
  const chooseStep = h("div", { class: "pair-step" },
    h("div", { class: "device-subhead" }, bind(h("h3"), "addFound"), rescan.root),
    foundNote.root, foundRows, othersToggleRow, others.root,
    h("div", { class: "device-subhead" }, bind(h("h3"), "addEnterAddress")), addressForm);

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
  const addOpen = actionButton({ tone: "primary", icon: "arrow-right", label: h("span") });
  const addReverse = actionButton({ icon: "lock-keyhole-open", label: bind(h("span"), "pairReverse") });
  const addDone = actionButton({ icon: "check", label: bind(h("span"), "pairDone") });
  const addReverseTitle = h("strong");
  const addReverseNote = h("span", { class: "setting-note" });
  // A system that no device can control has no other direction to offer.
  const addResult = resultPanel({
    visual: connectVisual(), actions: [addOpen, addDone],
    next: desktop.system.can.controlled ? { icon: "arrow-left-right", title: addReverseTitle, text: addReverseNote, action: addReverse } : undefined,
  });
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
  addBody.append(clientStep, chooseStep, accessStep, pairStep, doneStep);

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
    focusShown(addressField);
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

  /** A device without an open pairing window cannot pair, so its row only says that it is there. */
  function otherRow(device: Found): Row<Found> {
    const where = device.port === 22 ? device.host : `${device.host}:${device.port}`;
    const root = h("div", { class: "device-row found-info" },
      kindIcon("desktop"),
      h("div", { class: "device-row-text" }, oneLine(h("strong", {}, device.name)), h("span", { class: "setting-note" }, where)));
    return { root, update() {} };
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
    const pairing = found.filter(device => device.pairing !== null);
    const rest = found.filter(device => device.pairing === null);
    foundList.sync(pairing);
    otherList.sync(rest);
    if (!rest.length) showOthers = false;
    setCollapse(othersToggleRow, rest.length > 0);
    others.set(showOthers);
    const othersText = showOthers ? t("addOthersHide")
      : rest.length === 1 ? t("addOthersOne") : fill(t("addOthersMany"), { count: String(rest.length) });
    // With nothing behind it the row closes, and it keeps its last words while it does.
    if (rest.length > 0 && othersLabel.textContent !== othersText) fadeText(othersLabel, othersText);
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
    const shown = { client: clientStep, choose: chooseStep, access: accessStep, pair: pairStep, done: doneStep }[next];
    only([clientStep, chooseStep, accessStep, pairStep, doneStep], [shown]);
    setHidden(addBack, next !== "pair" && next !== "access");
    renderPairForm();
    renderAccess();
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
    addAttempt += 1;
    pairBusy = false;
    selected = undefined;
    codeField.value = "";
    pairErrorKey = undefined;
    accountField.value = "";
    showStep("choose");
    focusShown(addressField);
    void scan(true);
  }

  addDone.addEventListener("click", () => addOverlay.close());
  // The device is already selected under this window, so opening it is closing the window on it.
  addOpen.addEventListener("click", () => addOverlay.close());
  // The other direction is the ordinary way in: Allow control here shows a code, and that device enters it in Connect a device.
  // Nothing is granted by this button, and each device decides at its own window.
  addReverse.addEventListener("click", () => {
    addOverlay.close(false);
    ctx.allowButton.click();
  });
  const addOverlay = mountWindow(addWindow, addClose, { onClose: () => {
    // A successful pairing opened the detail and hid the old trigger.
    if (step === "done") ctx.detailHost.querySelector<HTMLElement>(".device-pane[data-open] h1")?.focus();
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
    showStep("choose");
    renderAddress();
  } });

  function openAdd(trigger: HTMLElement): void {
    found = [];
    showOthers = false;
    scanError = undefined;
    const missing = ctx.overview?.thisDevice.sshClient === false;
    showStep(missing ? "client" : "choose");
    renderAddress();
    renderClient();
    addOverlay.open(trigger, missing ? clientInstall : addressField);
    if (!missing) void scan();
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
        setText(addOpen.querySelector("span")!, fill(t("pairOpenDevice"), { name: device.name }));
        setText(addReverseTitle, fill(t("pairReverseHereTitle"), { name: device.name }));
        setText(addReverseNote, fill(t("pairReverseHere"), { name: device.name }));
        focusShown(addOpen);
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
    if (parsed && parsed !== "invalid") choose({ name: parsed.host, host: parsed.host, port: parsed.port ?? 22, pairing: null });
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
  addButton.addEventListener("click", () => openAdd(addButton));
  return { codeFilter, settleIcons, renderFound, renderAddress, renderPairForm, addOverlay, openAdd };
}
