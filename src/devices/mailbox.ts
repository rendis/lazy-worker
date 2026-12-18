import { desktop, type MailboxCheck, type MailboxConversation, type MailboxItem, type MailboxParty } from "../bridge/desktop";
import { formatBytes } from "../bridge/files";
import { messages, type Language, type Message } from "../i18n/messages";
import { age, formatCountdown, type AgeUnit } from "../ui/time";
import { mountWindow } from "../ui/windows";
import { fill, h } from "../ui/dom";
import { moreMenu } from "../ui/menus";
import { actionButton, confirmInline, iconButton, textLink, tip } from "../ui/ui";
import { only, setHidden, swap } from "../ui/motion";
import { splitLinks } from "./links";

const ageMessages: Record<Exclude<AgeUnit, "seconds">, Message> = {
  minutes: "minutesAgo", hours: "hoursAgo", days: "daysAgo",
};
/** How often an open conversation is read while something moves, and while nothing does, in milliseconds. */
const busyPoll = 700;
const idlePoll = 5000;
/** How often an open window asks its device for what waits for this one, and reads whether the device answers. */
const devicePoll = 10000;
/** How long the confirmation of a copied text shows, in milliseconds. */
const copiedFor = 1400;

function isMessage(key: string): key is Message {
  return Object.prototype.hasOwnProperty.call(messages.en, key);
}

function sameParty(a: MailboxParty, b: MailboxParty): boolean {
  return "device" in a ? "device" in b && a.device === b.device : "peer" in b && a.peer === b.peer;
}

function moving(item: MailboxItem): boolean {
  return ["compressing", "queued", "sending", "arriving", "pickingUp"].includes(item.status);
}

/** The error words of a check that did not reach the device, in plain words. Any other word is a connection problem. */
const reasonMessages: Record<string, Message> = {
  sshUnreachable: "mailboxReasonNetwork", sshRefused: "deviceRemoteOffTip", remoteUnavailable: "mailboxReasonNetwork", sshFailed: "mailboxReasonNetwork",
  sshTimeout: "mailboxReasonTimeout", remoteTimeout: "mailboxReasonTimeout",
  sshDenied: "mailboxReasonKey", sshHostKeyChanged: "mailboxReasonKey", sshHostKeyUnknown: "mailboxReasonKey", notPaired: "mailboxReasonKey",
  appNotRunning: "mailboxReasonNotRunning", busy: "mailboxReasonBusy", badRequest: "mailboxReasonVersion",
};

/**
 * Why the mailbox with a device that this one controls cannot be used now, in plain words, with when that was checked.
 * Nothing while the device allows it. The device row shows the same text as the tip of its mailbox button.
 */
export function mailboxBlocked(
  granted: boolean | null, check: MailboxCheck | null, name: string, translate: (message: Message) => string, language: Language,
): { text: string; checked: string } | undefined {
  const checked = check ? fill(translate("mailboxChecked"), { age: ageText(check.at, translate, language) }) : "";
  if (check?.outcome === "unreachable") {
    const reason = translate(reasonMessages[check.reason ?? ""] ?? "mailboxReasonOther");
    return { text: fill(translate("mailboxUnreachableNote"), { name, reason }), checked };
  }
  if (granted === true) return undefined;
  if (granted === false) return { text: fill(translate("mailboxOffNote"), { name }), checked };
  return { text: fill(translate("mailboxNotCheckedNote"), { name }), checked };
}

function ageText(at: number, translate: (message: Message) => string, _language: Language): string {
  const { value, unit } = age(Date.now() / 1000 - at);
  return unit === "seconds" ? translate("justNow") : fill(translate(ageMessages[unit]), { n: value });
}

type Action = { root: HTMLElement; button: HTMLButtonElement };
type ActionKey = "copy" | "open" | "reveal" | "retry" | "cancel" | "remove";
/** The order in which a row offers its actions: the first is shown, and the rest go to its More menu when there are more than two. */
const actionOrder: ActionKey[] = ["cancel", "retry", "copy", "open", "reveal", "remove"];
const actionLabels: Record<ActionKey, Message> = {
  copy: "mailboxCopy", open: "mailboxOpenFile", reveal: "mailboxReveal", retry: "mailboxRetry", cancel: "mailboxCancelItem", remove: "mailboxRemoveItem",
};
const actionGlyphs: Record<ActionKey, string> = {
  copy: "copy", open: "square-arrow-out-up-right", reveal: "folder-open", retry: "rotate-ccw", cancel: "x", remove: "trash-2",
};
type Row = {
  root: HTMLLIElement;
  bubble: HTMLElement;
  text: HTMLElement;
  file: HTMLElement;
  fileIcon: HTMLElement;
  fileName: HTMLElement;
  fileSize: HTMLElement;
  bar: HTMLElement;
  fill: HTMLElement;
  status: HTMLElement;
  actions: Record<ActionKey, Action>;
  /** The actions that the row's More menu holds now. */
  overflow: ActionKey[];
  more: ReturnType<typeof moreMenu>;
  item: MailboxItem;
  iconName: string;
};

/** The mailbox window with one device. Every text and name that a device sent is set as text only. */
export function mountMailbox({ translate, language, refreshIcons, onChange, openRoute }: {
  translate: (message: Message) => string;
  language: () => Language;
  refreshIcons: () => void;
  /** A conversation changed, so badges can read the summary again. */
  onChange: () => void;
  /** Goes to a place of the app by its route. */
  openRoute: (route: string) => void;
}) {
  const overlay = document.getElementById("mailbox-window")!;
  const title = document.getElementById("mailbox-title")!;
  const state = document.getElementById("mailbox-state")!;
  const close = document.getElementById("mailbox-close") as HTMLButtonElement;
  const body = document.getElementById("mailbox-body")!;
  const note = document.getElementById("mailbox-note")!;
  const noteText = document.getElementById("mailbox-note-text")!;
  const noteChecked = document.getElementById("mailbox-checked")!;
  const checkNow = textLink({ label: h("span", { "data-text": "mailboxCheckNow" }, messages.en.mailboxCheckNow) });
  document.getElementById("mailbox-check-now")!.replaceWith(checkNow);
  const list = document.getElementById("mailbox-list")!;
  const empty = document.getElementById("mailbox-empty")!;
  const drop = document.getElementById("mailbox-drop")!;
  const dropText = document.getElementById("mailbox-drop-text")!;
  const input = document.getElementById("mailbox-input") as HTMLTextAreaElement;
  const send = document.getElementById("mailbox-send") as HTMLButtonElement;
  const secretToggle = document.getElementById("mailbox-secret") as HTMLButtonElement;
  const error = document.getElementById("mailbox-error")!;
  const idle = document.getElementById("mailbox-footer-idle")!;
  const confirm = document.getElementById("mailbox-footer-confirm")!;
  const folderText = document.getElementById("mailbox-folder-text")!;
  // Files and a folder are one button with two choices, so the composer holds the secret switch and Send beside it.
  const attach = moreMenu({
    label: translate("mailboxAttach"), class: "outlined", icon: "paperclip", fail: code => showError(code),
    choices: () => [
      { glyph: "paperclip", label: translate("mailboxFiles"), run: () => void desktop.pickFiles().then(sendPaths).catch(code => showError(code)) },
      { glyph: "folder-up", label: translate("mailboxFolder"), run: () => void desktop.pickFolder().then(path => path && sendPaths([path])).catch(code => showError(code)) },
    ],
  });
  document.getElementById("mailbox-attach")!.replaceWith(attach.root);
  const changeFolder = actionButton({ icon: "folder-open", label: h("span", { "data-text": "mailboxChangeFolder" }, messages.en.mailboxChangeFolder) });
  document.getElementById("mailbox-change-folder")!.replaceWith(changeFolder);
  const clear = actionButton({ icon: "list-x", label: h("span", { "data-text": "mailboxClear" }, messages.en.mailboxClear), onClick: () => showConfirm(true) });
  document.getElementById("mailbox-clear")!.replaceWith(clear);
  const ask = confirmInline({
    question: h("span", { "data-text": "mailboxClearConfirm" }, messages.en.mailboxClearConfirm),
    detail: h("span", { "data-text": "mailboxClearDetail" }, messages.en.mailboxClearDetail),
    yes: h("span", { "data-text": "mailboxClearYes" }, messages.en.mailboxClearYes), yesIcon: "list-x",
    onNo: () => showConfirm(false),
    onYes: () => {
      showConfirm(false);
      if (party) run(desktop.mailboxClear(party));
    },
  });
  confirm.append(ask.root);
  const rows = new Map<string, Row>();
  let party: MailboxParty | undefined;
  let name = "";
  let online: boolean | null = null;
  let conversation: MailboxConversation | undefined;
  let revision = 0;
  let timer: number | undefined;
  let liveTimer: number | undefined;
  let trigger: HTMLElement | undefined;
  let renderedLanguage: Language | undefined;

  const locale = () => (language() === "es" ? "es" : "en");
  const size = (bytes: number) => formatBytes(bytes, locale());

  function elapsed(at: number): string {
    const { value, unit } = age(Date.now() / 1000 - at);
    return unit === "seconds" ? translate("justNow") : fill(translate(ageMessages[unit]), { n: value });
  }

  function action(label: Message, iconName: string, run: (row: Row) => void, row: () => Row): Action {
    const { button } = iconButton({ icon: iconName, label: translate(label), class: "mailbox-action", tip: false, attributes: { "data-label": label } });
    const root = tip({ text: translate(label), attributes: { "data-tip-label": label } }, button);
    button.addEventListener("click", () => run(row()));
    return { root, button };
  }

  function showError(code: unknown): void {
    const key = typeof code === "string" && isMessage(code) ? code : "remoteChangeFailed";
    error.textContent = translate(key);
    setHidden(error, false);
  }

  function run(work: Promise<void>): void {
    setHidden(error, true);
    work.then(() => refresh()).catch(code => showError(code));
  }

  /** Sets a message as text nodes, with its web links as links that open in the browser through the app. */
  function renderText(node: HTMLElement, text: string): void {
    node.replaceChildren(...splitLinks(text).map(({ text: part, url }) => {
      if (!url) return document.createTextNode(part);
      const link = document.createElement("a");
      link.className = "mailbox-link";
      link.href = url;
      link.rel = "noopener noreferrer";
      link.title = url;
      link.textContent = part;
      link.addEventListener("click", event => {
        event.preventDefault();
        setHidden(error, true);
        desktop.openLink(url).catch(code => showError(code));
      });
      return link;
    }));
  }

  function build(item: MailboxItem): Row {
    const root = document.createElement("li");
    const bubble = document.createElement("div");
    bubble.className = "mailbox-bubble";
    const text = document.createElement("p");
    text.className = "mailbox-text";
    const file = document.createElement("div");
    file.className = "mailbox-file";
    const fileIcon = document.createElement("span");
    fileIcon.className = "mailbox-file-icon";
    const fileText = document.createElement("span");
    fileText.className = "mailbox-file-text";
    const fileName = document.createElement("strong");
    const fileSize = document.createElement("span");
    fileText.append(fileName, fileSize);
    file.append(fileIcon, fileText);
    const bar = document.createElement("span");
    bar.className = "mailbox-bar";
    bar.setAttribute("aria-hidden", "true");
    const fillNode = document.createElement("span");
    bar.append(fillNode);
    const status = document.createElement("span");
    status.className = "mailbox-status";
    const actionsBox = document.createElement("span");
    actionsBox.className = "mailbox-actions";
    let self: Row;
    const current = () => self;
    const target = () => party!;
    const actions = {
      copy: action("mailboxCopy", "copy", row => {
        // A secret is copied by the app from its memory. The window never holds its text.
        const copied = row.item.secret ? desktop.mailboxCopySecret(target(), row.item.id) : desktop.copyText(row.item.text ?? "");
        void copied.then(() => {
          row.actions.copy.root.dataset.tip = translate("mailboxCopied");
          window.setTimeout(() => { row.actions.copy.root.dataset.tip = translate(row.actions.copy.root.dataset.tipLabel as Message); }, copiedFor);
        }).catch(code => showError(code));
      }, current),
      open: action("mailboxOpenFile", "square-arrow-out-up-right", row => run(desktop.mailboxOpen(target(), row.item.id)), current),
      reveal: action("mailboxReveal", "folder-open", row => run(desktop.mailboxReveal(target(), row.item.id)), current),
      retry: action("mailboxRetry", "rotate-ccw", row => run(desktop.mailboxRetry(target(), row.item.id)), current),
      cancel: action("mailboxCancelItem", "x", row => run(desktop.mailboxCancel(target(), row.item.id)), current),
      remove: action("mailboxRemoveItem", "trash-2", row => run(desktop.mailboxRemove(target(), row.item.id)), current),
    };
    const more = moreMenu({
      label: translate("mailboxMore"), class: "mailbox-action", fail: code => showError(code),
      choices: () => self.overflow.map(key => ({
        glyph: actionGlyphs[key],
        label: translate(key === "copy" && self.item.secret ? "mailboxCopySecret" : actionLabels[key]),
        run: () => actions[key].button.click(),
      })),
    });
    actionsBox.append(...Object.values(actions).map(({ root: node }) => node), more.root);
    bubble.append(text, file, bar);
    const line = document.createElement("div");
    line.className = "mailbox-line";
    line.append(bubble, actionsBox);
    root.append(line, status);
    self = { root, bubble, text, file, fileIcon, fileName, fileSize, bar, fill: fillNode, status, actions, overflow: [], more, item, iconName: "" };
    return self;
  }

  function statusText(item: MailboxItem): string {
    const values = { name, age: elapsed(item.at), done: size(item.done), total: size(item.size), folder: item.place ?? "" };
    if (item.secret && item.status === "expired") return translate("mailboxSecretExpired");
    if (item.secret && item.status === "received" && item.expiresAt !== null) {
      return fill(translate("mailboxSecretLeft"), { name, left: formatCountdown(item.expiresAt - Date.now() / 1000) });
    }
    const reason = item.error && isMessage(item.error) ? ` · ${fill(translate(item.error), values)}` : "";
    switch (item.status) {
      case "compressing": return translate("mailboxCompressing");
      case "queued": return translate("mailboxQueued");
      case "sending": return item.text !== null ? translate("mailboxQueued") : fill(translate("mailboxSending"), values);
      case "delivered": return fill(translate("mailboxDelivered"), values);
      case "waiting": return fill(translate("mailboxWaiting"), values);
      case "pickingUp": return fill(translate("mailboxPickingUp"), values);
      case "arriving": return fill(translate("mailboxArriving"), values);
      case "saved": return item.missing ? translate("mailboxMissing") : fill(translate("mailboxSaved"), values);
      case "received": return fill(translate("mailboxReceived"), values);
      case "expired": return fill(translate("mailboxExpired"), values);
      case "failed": return translate(item.mine ? "mailboxFailed" : "mailboxFailedIn") + reason;
      case "stopped": return translate("mailboxStopped");
    }
  }

  function update(row: Row, item: MailboxItem): string | undefined {
    row.item = item;
    // A secret shows as a masked line with a lock, in the place of a file.
    const isText = item.text !== null && !item.secret;
    row.root.toggleAttribute("data-mine", item.mine);
    row.root.toggleAttribute("data-ghost", item.status === "arriving");
    row.root.toggleAttribute("data-failed", item.status === "failed");
    setHidden(row.text, !isText);
    setHidden(row.file, isText);
    if (isText && row.text.textContent !== item.text) renderText(row.text, item.text ?? "");
    let iconChanged: string | undefined;
    row.root.toggleAttribute("data-secret", item.secret);
    if (!isText) {
      const fileName = item.secret ? translate("mailboxSecretLabel") : item.name ?? "";
      if (row.fileName.textContent !== fileName) row.fileName.textContent = fileName;
      row.fileName.title = fileName;
      const sizeText = item.secret ? "••••••••••••"
        : item.folder ? fill(translate("mailboxFromFolder"), { size: size(item.size) }) : size(item.size);
      if (row.fileSize.textContent !== sizeText) row.fileSize.textContent = sizeText;
      const iconName = item.secret ? "lock-keyhole"
        : item.folder ? "file-archive" : /\.(png|jpe?g|gif|heic|webp)$/i.test(fileName) ? "image" : "file";
      if (row.iconName !== iconName) {
        row.iconName = iconName;
        const glyph = document.createElement("i");
        glyph.dataset.lucide = iconName;
        row.fileIcon.replaceChildren(glyph);
        iconChanged = iconName;
      }
    }
    const showBar = !isText && ["sending", "arriving", "pickingUp"].includes(item.status) && item.size > 0;
    setHidden(row.bar, !showBar);
    if (showBar) row.fill.style.transform = `scaleX(${Math.min(1, item.done / item.size)})`;
    const status = statusText(item);
    if (row.status.textContent !== status) row.status.textContent = status;
    const isDevice = party !== undefined && "device" in party;
    const ended = !moving(item);
    const secretHere = item.secret && !item.mine && item.status === "received" && item.expiresAt !== null;
    const show = {
      copy: isText || secretHere,
      open: item.status === "saved" && !item.missing,
      reveal: item.status === "saved" && !item.missing,
      retry: isDevice && (item.status === "failed" || item.status === "stopped"),
      cancel: !ended || (item.mine && item.status === "waiting"),
      remove: ended,
    };
    // Two actions show as icons. With more, the first shows and the others sit in the row's More menu.
    const available = actionOrder.filter(key => show[key]);
    const shown = available.length <= 2 ? available : available.slice(0, 1);
    row.overflow = available.filter(key => !shown.includes(key));
    for (const [key, entry] of Object.entries(row.actions) as [ActionKey, Action][]) setHidden(entry.root, !shown.includes(key));
    setHidden(row.more.root, row.overflow.length === 0);
    const copyLabel: Message = item.secret ? "mailboxCopySecret" : "mailboxCopy";
    if (row.actions.copy.root.dataset.tipLabel !== copyLabel) {
      row.actions.copy.root.dataset.tipLabel = copyLabel;
      row.actions.copy.root.dataset.tip = translate(copyLabel);
      row.actions.copy.button.setAttribute("aria-label", translate(copyLabel));
    }
    return iconChanged;
  }

  function render(): void {
    if (!conversation || !party) return;
    const languageChanged = renderedLanguage !== language();
    renderedLanguage = language();
    if (languageChanged) {
      showSecretMode();
      attach.setLabel(translate("mailboxAttach"));
      for (const row of rows.values()) {
        row.more.setLabel(translate("mailboxMore"));
        for (const entry of Object.values(row.actions)) {
          const label = entry.root.dataset.tipLabel as Message;
          entry.root.dataset.tip = translate(label);
          entry.button.setAttribute("aria-label", translate(label));
        }
      }
    }
    let added = false;
    const atBottom = body.scrollHeight - body.scrollTop - body.clientHeight < 40;
    const shown = conversation.items.map(item => {
      let row = rows.get(item.id);
      if (!row) {
        row = build(item);
        rows.set(item.id, row);
        added = true;
      }
      if (update(row, item)) added = true;
      return row.root;
    });
    for (const [id, row] of rows) {
      if (!conversation.items.some(item => item.id === id)) {
        row.root.remove();
        rows.delete(id);
      }
    }
    if (shown.length !== list.children.length || shown.some((node, index) => list.children[index] !== node)) list.replaceChildren(...shown);
    setHidden(empty, conversation.items.length > 0);
    clear.disabled = conversation.items.length === 0;
    // One explanation, from the last check: the mailbox is off there, the device was not reached, or it has not answered yet.
    const blocked = "device" in party ? mailboxBlocked(conversation.granted, conversation.check, name, translate, language()) : undefined;
    setHidden(note, !blocked);
    if (blocked) {
      if (noteText.textContent !== blocked.text) noteText.textContent = blocked.text;
      if (noteChecked.textContent !== blocked.checked) noteChecked.textContent = blocked.checked;
    }
    const notGranted = "device" in party && conversation.granted === false;
    for (const control of [input, attach.button, secretToggle, send]) control.disabled = notGranted;
    showState();
    folderText.textContent = fill(translate("mailboxSaveTo"), { folder: conversation.folder });
    folderText.title = conversation.folder;
    if (added || languageChanged) refreshIcons();
    // A new message shows, unless the person scrolled up to read.
    if (added && atBottom) body.scrollTop = body.scrollHeight;
  }

  function schedule(): void {
    window.clearTimeout(timer);
    if (!party) return;
    const busy = conversation?.items.some(moving) ?? false;
    timer = window.setTimeout(() => void refresh(), busy ? busyPoll : idlePoll);
  }

  async function refresh(): Promise<void> {
    const asked = party;
    if (!asked) return;
    const current = ++revision;
    try {
      const next = await desktop.mailboxList(asked);
      if (current !== revision || !party || !sameParty(party, asked)) return;
      conversation = next;
      render();
      // What arrives while the window is open is read.
      if (next.items.some(item => !item.read)) void desktop.mailboxMarkRead(asked).then(onChange).catch(() => {});
    } catch {
      // The window keeps what it showed. The next round reads it again.
    }
    schedule();
  }

  function showConfirm(open: boolean): void {
    only([idle, confirm], open ? [confirm] : [idle]);
    (open ? ask.no : clear).focus();
  }

  // A note from a device that controls this one may be a request. This leads to what that device may do here, the one
  // place where the person at this device changes it. The note itself grants nothing.
  const manageWords = h("span");
  const manage = actionButton({ icon: "shield", label: manageWords, class: "mailbox-manage" });
  state.after(manage);
  manage.addEventListener("click", () => {
    if (!party || !("peer" in party)) return;
    const peer = party.peer;
    setOpen(false);
    openRoute(`permissions:${peer}`);
  });

  const dialog = mountWindow(overlay, close, { onClose: () => {
    window.clearTimeout(timer);
    window.clearInterval(liveTimer);
    party = undefined;
    conversation = undefined;
    for (const row of rows.values()) row.root.remove();
    rows.clear();
    input.value = "";
    setSecretMode(false);
    onChange();
  } });

  function setOpen(open: boolean): void {
    if (!open) {
      dialog.close();
      return;
    }
    if (dialog.isOpen()) return;
    swap([idle], [confirm, error]);
    dialog.open(trigger, input);
  }

  /** Shows whether the device answers. */
  function showOnline(next: boolean | null): void {
    online = next;
    showState();
  }

  /** The header says whether the device answers and whether its mailbox is on, from what this device saw last. */
  function showState(): void {
    if (!party || !("device" in party)) {
      setHidden(state, true);
      return;
    }
    const check = conversation?.check ?? null;
    const reachable = online !== false && check?.outcome !== "unreachable";
    const granted = conversation?.granted ?? null;
    const key: Message = !reachable ? "mailboxStateUnreachable"
      : granted === true ? "mailboxStateOn" : granted === false ? "mailboxStateOff" : "mailboxStateChecking";
    setHidden(state, false);
    state.toggleAttribute("data-on", reachable && granted === true);
    const text = translate(key);
    if (state.textContent !== text) state.textContent = text;
  }

  /** While the window is open for a device that this one controls, it asks the device every 10 s and follows its state. */
  function watchDevice(watched: MailboxParty): void {
    window.clearInterval(liveTimer);
    if (!("device" in watched)) return;
    liveTimer = window.setInterval(() => {
      // Opening the same device again gives a new party object, so the watch compares by device.
      if (!party || !sameParty(party, watched)) return;
      void desktop.mailboxCheck(watched).catch(() => {}).then(() => refresh());
      void desktop.getDevices().then(overview => {
        if (!party || !sameParty(party, watched)) return;
        const device = overview.devices.find(entry => entry.id === watched.device);
        if (device) showOnline(device.online === true);
      }).catch(() => {});
    }, devicePoll);
  }

  /** Whether the next text goes as a secret. It turns off after each secret, so a plain text never goes as one by surprise, nor the reverse. */
  function setSecretMode(on: boolean): void {
    secretToggle.setAttribute("aria-pressed", String(on));
    showSecretMode();
  }

  function showSecretMode(): void {
    const on = secretToggle.getAttribute("aria-pressed") === "true";
    input.toggleAttribute("data-secret", on);
    input.placeholder = translate(on ? "mailboxWriteSecret" : "mailboxWrite");
    // A secret is not offered to spelling or text suggestions.
    input.spellcheck = !on;
    input.autocomplete = on ? "off" : "on";
  }

  function submit(): void {
    if (!party || !input.value.trim()) return;
    const text = input.value;
    const secret = secretToggle.getAttribute("aria-pressed") === "true";
    input.value = "";
    resize();
    if (secret) setSecretMode(false);
    run(desktop.mailboxSendText(party, text, secret));
  }

  function sendPaths(paths: string[]): void {
    if (party && paths.length) run(desktop.mailboxSendPaths(party, paths));
  }

  function resize(): void {
    input.style.height = "auto";
    input.style.height = `${Math.min(input.scrollHeight, 96)}px`;
  }

  checkNow.addEventListener("click", () => {
    const asked = party;
    if (!asked || !("device" in asked)) return;
    checkNow.disabled = true;
    void desktop.mailboxCheck(asked).catch(() => {}).then(() => refresh()).finally(() => { checkNow.disabled = false; });
  });
  input.addEventListener("keydown", event => {
    if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
      event.preventDefault();
      submit();
    }
  });
  input.addEventListener("input", resize);
  // WebKit lists "Files" for copied files and for a picture, and hides their paths, so the app reads its own pasteboard.
  // A secret holds text only, so there the paste stays text.
  input.addEventListener("paste", event => {
    const data = event.clipboardData;
    if (!party || !data || secretToggle.getAttribute("aria-pressed") === "true") return;
    const types = Array.from(data.types);
    const fileLike = types.includes("Files") || types.some(type => type.startsWith("image/"))
      || data.getData("text/uri-list").includes("file://");
    if (!fileLike) return;
    event.preventDefault();
    const text = data.getData("text/plain");
    setHidden(error, true);
    void desktop.mailboxPaste(party).then(pasted => {
      if (pasted.sent !== "none") return refresh();
      // Nothing to send, such as cells of a table that carry a picture of themselves: the text goes into the field.
      if (!text) return;
      input.setRangeText(text, input.selectionStart, input.selectionEnd, "end");
      resize();
    }).catch(code => showError(code));
  });
  send.addEventListener("click", submit);
  secretToggle.addEventListener("click", () => {
    setSecretMode(secretToggle.getAttribute("aria-pressed") !== "true");
    input.focus();
  });
  changeFolder.addEventListener("click", () => {
    void desktop.pickFolder().then(path => (path ? run(desktop.mailboxSetFolder(path)) : undefined)).catch(code => showError(code));
  });
  void desktop.onFileDrag(event => {
    if (!party) return;
    if (event.kind === "over") {
      drop.toggleAttribute("data-over", true);
      dropText.textContent = translate("mailboxDropHere");
    } else {
      drop.removeAttribute("data-over");
      dropText.textContent = translate("mailboxDrop");
      if (event.kind === "drop") sendPaths(event.paths);
    }
  });
  void desktop.onMailboxChanged(changed => {
    onChange();
    if (party && sameParty(changed, party)) void refresh();
  });

  return {
    /** Opens the conversation with a device. `online` is nothing for a device that controls this one. */
    open(next: MailboxParty, deviceName: string, deviceOnline: boolean | null, from?: HTMLElement): void {
      if (party && !sameParty(party, next)) setOpen(false);
      party = next;
      name = deviceName;
      online = deviceOnline;
      trigger = from;
      title.textContent = fill(translate("mailboxWith"), { name });
      manageWords.textContent = translate("mailboxManage");
      setHidden(manage, !("peer" in next));
      showOnline(deviceOnline);
      renderedLanguage = undefined;
      const current = ++revision;
      // The window opens once its rows and their icons are in place, at the newest message, so nothing shows half built.
      void desktop.mailboxList(next)
        .catch((): MailboxConversation => ({ items: [], folder: "", granted: null, check: null }))
        .then(first => {
          // A read that started meanwhile may have shown newer data already, but the window still opens and starts its watch.
          if (!party || !sameParty(party, next)) return;
          if (current === revision || !conversation) conversation = first;
          render();
          setOpen(true);
          body.scrollTop = body.scrollHeight;
          schedule();
          watchDevice(next);
          void desktop.mailboxMarkRead(next).then(onChange).catch(() => {});
          // A device that this one controls is asked at once for what waits for this one.
          if ("device" in next) void desktop.mailboxCheck(next).then(() => refresh()).catch(() => {});
        });
    },
    isOpen: () => party !== undefined,
    render,
  };
}
