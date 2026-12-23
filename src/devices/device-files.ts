import { desktop } from "../bridge/desktop";
import type { FilesMode, FilesScope, PrivacyCheck, PrivacyTouch } from "../bridge/files";
import type { FilesConfig } from "./device-sensitive";
import type { Language, Message } from "../i18n/messages";
import { collapse, fill, h, icon, labels, setText } from "../ui/dom";
import { fadeText, focusShown, only, setHidden } from "../ui/motion";
import { askKnown } from "../ui/permission";
import { mountWindow } from "../ui/windows";
import { actionButton, iconButton, infoTip, notice, segments } from "../ui/ui";

// The window that asks which files another device may use on this one. How long comes from the Files row that opened it.
// Only the person at this device sees it. The device name comes from the other device, and the folder names from the
// system, so they are only ever set as text.

type Host = {
  translate(key: Message): string;
  language(): Language;
  refreshIcons(): void;
  /** Shows the notice of a failed change. `error` is the code that the app sent, when it sent one. */
  fail(error: unknown): void;
  /** Called when the files of a device changed, so the lists read it again. */
  changed(): void;
  /** The home folder of this device, as the app reads it, or `null` when it is not known. */
  home(): string | null;
};

/** The most folders that can be shared. The app checks it again. */
const MAX_FOLDERS = 16;
/** The folder that is offered first. The app creates it when it is chosen and does not exist yet. */
const SUGGESTED = "~/Lazy Worker";
const scopes: { id: FilesScope; label: Message; icon: string }[] = [
  { id: "folders", label: "filesScopeFolders", icon: "folder" },
  { id: "home", label: "filesScopeHome", icon: "house" },
  { id: "disk", label: "filesScopeDisk", icon: "hard-drive" },
];
/** The places that macOS asks about, by the path that the app sends. Any other path shows as it is. */
const places: Record<string, Message> = {
  "~/Desktop": "filesPlaceDesktop",
  "~/Documents": "filesPlaceDocuments",
  "~/Downloads": "filesPlaceDownloads",
  "~/Library/Mobile Documents": "filesPlaceICloud",
};
const touches: Record<PrivacyTouch, { icon: string; label: Message }> = {
  readable: { icon: "circle-check", label: "filesTouchReadable" },
  denied: { icon: "circle-x", label: "filesTouchDenied" },
  pending: { icon: "clock", label: "filesTouchPending" },
  failed: { icon: "triangle-alert", label: "filesTouchFailed" },
};
/** How long a save may take before the window says that macOS may ask questions. A quick save never shows it. */
const PROGRESS_DELAY = 400;
const modes: { id: FilesMode; label: Message; icon: string }[] = [
  { id: "read", label: "filesModeRead", icon: "eye" },
  { id: "readWrite", label: "filesModeWrite", icon: "pencil" },
];

export function mountFilesGrantWindow(host: Host) {
  const t = host.translate;
  const { bind, track, retranslate } = labels(t);

  /** The info icon of an option: a few plain words, shown on hover or keyboard focus. */
  function info(key: Message): HTMLElement {
    const node = infoTip();
    const apply = (): void => {
      node.setAttribute("data-tip", t(key));
      node.setAttribute("aria-label", t(key));
    };
    track(apply);
    return node;
  }

  /** A choice that shows each option with an icon beside its word. */
  function choice<T extends string>(items: { id: T; label: Message; icon: string }[], label: Message, onPick: (id: T) => void) {
    const group = segments({
      name: "files", class: "files-choice", icons: true,
      choices: items.map(({ id, label: key, icon: name }) => ({ value: id, label: bind(h("span"), key), icon: name })),
    });
    const buttons = items.map(({ id }, index) => {
      const button = group.querySelectorAll<HTMLButtonElement>("button[data-files]")[index];
      button.addEventListener("click", () => onPick(id));
      return { id, button };
    });
    bind(group, label, "aria-label");
    return {
      group,
      select(selected: T): void {
        for (const { id, button } of buttons) button.setAttribute("aria-pressed", String(id === selected));
      },
    };
  }

  const shell = document.getElementById("files-grant-window")!;
  const title = document.getElementById("files-grant-title")!;
  const body = document.getElementById("files-grant-body") as HTMLFormElement;
  const close = document.getElementById("files-grant-close") as HTMLButtonElement;

  let device: { id?: string; name: string } | undefined;
  let scope: FilesScope = "folders";
  let mode: FilesMode = "read";
  /** How long the grant lasts, in minutes, or `null` for no limit. The Files row chose it. */
  let minutes: number | null = 60;
  /** Where the choice goes: a grant now, or back to the pairing window, which grants it once the device has paired. */
  let deliver: ((config: FilesConfig) => void) | undefined;
  let chooseOnly = false;
  let folders: string[] = [SUGGESTED];
  let saving = false;
  let picking = false;
  /** `form` asks, `wait` is macOS asking its questions, and `result` says which places can be read. */
  let step: "form" | "wait" | "result" = "form";
  let checks: PrivacyCheck[] = [];
  /** The scope that was saved, so the result step knows whether to recommend Full Disk Access. */
  let saved: FilesScope = "folders";
  /** Ends the answer of an earlier save when the window closed or opened again. */
  let session = 0;

  // Where: the folders that the person picks, or the whole disk.
  const scopeChoice = choice(scopes, "filesScope", id => {
    scope = id;
    render();
  });
  const scopeRow = h("div", { class: "shell-duration-row" },
    h("span", { class: "setting-label" }, icon("folder-key"), bind(h("span"), "filesScope"), info("filesScopeHelp")), scopeChoice.group);

  const list = h("ul", { class: "files-folders" });
  const add = h("button", { type: "button", class: "files-add" }, icon("plus"), bind(h("span"), "filesAddFolder"));
  const foldersNote = h("p", { class: "setting-note files-note", "data-warning": true });
  const foldersNoteBox = collapse(foldersNote);
  const suggestedNote = bind(h("p", { class: "setting-note files-note" }), "filesSuggestedNote");
  const foldersBox = collapse(
    h("div", { class: "files-folders-box" }, list, add),
    foldersNoteBox.root, suggestedNote);

  // The home folder and the whole disk open a lot, so each says plainly what it reaches.
  // The first sentence says what is shared, in bold. The warning is stronger than a note: it has its own tint and an alert icon.
  const warningLead = h("strong");
  const warningRest = h("span");
  const warning = notice({
    text: h("span", { class: "files-warning-text" }, warningLead, warningRest), tone: "warning", role: "alert", class: "files-disk-warning",
  });
  // The exact folder that the home choice shares, as the device reads it.
  const homePath = h("code", { class: "files-home-path-text" });
  const homeNote = h("p", { class: "setting-note files-note files-home-path" }, icon("house"), bind(h("span"), "filesHomePath"), homePath);
  const homeBox = collapse(homeNote);
  const hidden = bind(h("p", { class: "setting-note files-note" }), "filesAlwaysHidden");
  const wideBox = collapse(warning, hidden);

  // Permission: read only, or read and write.
  const modeChoice = choice(modes, "filesMode", id => {
    mode = id;
    render();
  });
  const modeRow = h("div", { class: "shell-duration-row" },
    h("span", { class: "setting-label" }, icon("shield-check"), bind(h("span"), "filesMode"), info("filesModeHelp")), modeChoice.group);
  const allows = h("p", { class: "shell-warning files-allows" });
  const allowsBox = collapse(allows);

  const logNote = bind(h("p", { class: "setting-note shell-log-note" }), "filesLogNote");
  const ahead = bind(h("p", { class: "setting-note shell-log-note" }), "filesPrivacyAhead");
  setHidden(ahead, !desktop.showsPermissions);
  const allow = actionButton({ type: "submit", tone: "primary", icon: "folder-key", label: bind(h("span"), "filesAllow") });
  const formStep = h("div", { class: "files-step" }, scopeRow, foldersBox.root, homeBox.root, wideBox.root, modeRow, allowsBox.root, logNote, ahead,
    h("div", { class: "action-footer" }, h("span", { class: "action-spacer" }), allow));

  // After the grant is saved, macOS asks about the protected folders. The person is at this device, so the questions come now.
  const progress = h("p", { class: "files-progress" }, icon("loader-circle"), bind(h("span"), "filesPrivacyAsk"));
  const progressBox = collapse(progress);
  const privacyList = h("ul", { class: "files-privacy-list" });
  const privacySummary = h("p", { class: "setting-note files-note" });
  const fdaNote = bind(h("p", { class: "setting-note files-note" }), "filesFullDiskTip");
  const fdaButton = actionButton({ tone: "primary", class: "files-fda", icon: "shield-check", label: bind(h("span"), "filesFullDiskOpen") });
  const fdaBox = collapse(fdaNote, h("div", { class: "files-fda-row" }, fdaButton));
  const done = actionButton({ tone: "primary", icon: "check", label: bind(h("span"), "filesDone") });
  const privacyStep = h("div", { class: "files-step", hidden: true }, progressBox.root, privacyList, privacySummary, fdaBox.root,
    h("div", { class: "action-footer" }, h("span", { class: "action-spacer" }), done));
  body.append(formStep, privacyStep);

  function renderFolders(): void {
    const rows = folders.map(folder => {
      const removeControl = iconButton({ icon: "circle-minus", label: fill(t("filesRemoveFolder"), { folder }) });
      removeControl.button.addEventListener("click", () => {
        folders = folders.filter(item => item !== folder);
        render();
        add.focus();
      });
      const row = h("li", { class: "files-folder" },
        icon("folder"), h("span", { class: "files-folder-path" }, folder),
        removeControl.root);
      return row;
    });
    // Rows change only when the folders do, so the list does not rebuild on each clock tick.
    const signature = JSON.stringify([folders, host.language()]);
    if (list.dataset.signature !== signature) {
      list.dataset.signature = signature;
      list.replaceChildren(...rows);
      host.refreshIcons();
    }
  }

  function render(): void {
    if (!device) return;
    scopeChoice.select(scope);
    modeChoice.select(mode);
    foldersBox.set(scope === "folders");
    wideBox.set(scope !== "folders");
    renderFolders();
    const out = folders.length === 0 && scope === "folders";
    // The last text stays while the note closes.
    if (out) setText(foldersNote, t("filesFoldersNone"));
    foldersNoteBox.set(out);
    add.disabled = folders.length >= MAX_FOLDERS || picking;
    const writing = mode === "readWrite";
    const warningText = t(scope === "home" ? (writing ? "filesHomeWarning" : "filesHomeWarningRead")
      : (writing ? "filesDiskWarning" : "filesDiskWarningRead"));
    // The first sentence is bold, and the rest follows it.
    const stop = warningText.search(/[.。]\s/);
    const lead = stop < 0 ? warningText : warningText.slice(0, stop + 1);
    const rest = stop < 0 ? "" : ` ${warningText.slice(stop + 1).trim()}`;
    fadeText(warningLead, lead);
    fadeText(warningRest, rest);
    const home = host.home();
    if (home !== null) setText(homePath, home);
    homeBox.set(scope === "home" && home !== null);
    allowsBox.set(scope === "folders");
    // The name opens the sentence: a device not paired yet is "the new device", so its first letter is raised.
    const allowsText = fill(t(mode === "readWrite" ? "filesNoteFoldersWrite" : "filesNoteFoldersRead"), { name: device.name });
    fadeText(allows, allowsText.charAt(0).toLocaleUpperCase() + allowsText.slice(1));
    const ready = !saving && !out;
    if (allow.disabled !== !ready) allow.disabled = !ready;
    setText(title, step === "form" ? fill(t("filesGrantTitle"), { name: device.name }) : t("filesPrivacyTitle"));
    renderPrivacy();
  }

  /** The step after saving: the questions of macOS while they are asked, then what each place answered. */
  function renderPrivacy(): void {
    only([formStep, privacyStep], step === "form" ? [formStep] : [privacyStep]);
    progressBox.set(step === "wait");
    const wide = saved !== "folders";
    fdaBox.set(wide && step !== "form");
    const closed = checks.filter(check => check.touch !== "readable").length;
    // The last text stays while the line closes.
    if (step === "result") fadeText(privacySummary, closed === 0 ? t("filesPrivacyAllOk") : fill(t("filesPrivacyClosed"), { count: closed, total: checks.length }));
    privacySummary.toggleAttribute("data-warning", step === "result" && closed > 0);
    const signature = JSON.stringify([checks, host.language()]);
    if (privacyList.dataset.signature !== signature) {
      privacyList.dataset.signature = signature;
      privacyList.replaceChildren(...checks.map(check => {
        const look = touches[check.touch];
        const known = places[check.path];
        return h("li", { class: "files-privacy-row", "data-touch": check.touch },
          icon(look.icon),
          h("span", { class: "files-privacy-place" }, known ? t(known) : check.path),
          h("span", { class: "files-privacy-path" }, known ? check.path : ""),
          h("span", { class: "files-privacy-state" }, t(look.label)));
      }));
      host.refreshIcons();
    }
  }

  const dialog = mountWindow(shell, close, { onClose: () => {
    const chose = deliver;
    deliver = undefined;
    if (chose && !finished) onCancel?.();
    onCancel = undefined;
    device = undefined;
    saving = false;
    session += 1;
  } });

  /** Set once the person shared, so closing the window after it is no cancel. */
  let finished = false;
  let onCancel: (() => void) | undefined;

  /**
   * Opens the window for `next`, starting from `initial` or the safe choice. With `next.id` the window grants for
   * `options.minutes` and then calls `onDone`; without it (a device that is still pairing) it only hands the choice to
   * `onDone`. `onCancel` runs when it closes without a choice.
   */
  function open(next: { id?: string; name: string }, from: HTMLElement, options: {
    minutes: number | null; initial?: FilesConfig; onDone: (config: FilesConfig) => void; onCancel?: () => void;
  }): void {
    device = next;
    saving = false;
    finished = false;
    explained = false;
    session += 1;
    step = "form";
    checks = [];
    scope = options.initial?.scope ?? "folders";
    mode = options.initial?.mode ?? "read";
    folders = options.initial?.scope === "folders" ? [...options.initial.folders] : [SUGGESTED];
    minutes = options.minutes;
    deliver = options.onDone;
    onCancel = options.onCancel;
    chooseOnly = next.id === undefined;
    delete list.dataset.signature;
    delete privacyList.dataset.signature;
    render();
    // The window always opens at its top, whatever the last one showed.
    body.scrollTop = 0;
    dialog.open(from);
    host.refreshIcons();
    allow.focus({ preventScroll: true });
  }

  /** The window said what the folders are for, so the next press of Allow saves. */
  let explained = false;
  add.addEventListener("click", () => {
    if (picking) return;
    picking = true;
    render();
    void desktop.pickFolder().then(folder => {
      if (folder !== null && !folders.includes(folder) && folders.length < MAX_FOLDERS) folders = [...folders, folder];
    }, (error: unknown) => host.fail(error)).finally(() => {
      picking = false;
      render();
    });
  });
  body.addEventListener("submit", event => {
    event.preventDefault();
    if (!device || saving || step !== "form") return;
    const config: FilesConfig = { scope, folders: scope === "folders" ? [...folders] : [], mode };
    if (chooseOnly || !device.id) {
      finished = true;
      deliver?.(config);
      dialog.close(false);
      return;
    }
    // A grant over the home folder or the disk makes macOS ask about each protected folder, so the window says so first.
    if (desktop.showsPermissions && scope !== "folders" && !explained) {
      void askKnown("files", t, allow).then(go => {
        if (!go) return;
        explained = true;
        body.requestSubmit();
      });
      return;
    }
    explained = false;
    saving = true;
    render();
    const mine = ++session;
    const chosenScope = scope;
    const send = deliver;
    // Saving the grant also reads the protected places, which holds the answer while macOS asks its questions.
    const slow = window.setTimeout(() => {
      if (mine !== session || !desktop.showsPermissions) return;
      saved = chosenScope;
      step = "wait";
      render();
      body.scrollTop = 0;
    }, PROGRESS_DELAY);
    void desktop.grantFiles(device.id, chosenScope, config.folders, mode, minutes).then(granted => {
      window.clearTimeout(slow);
      finished = true;
      send?.(config);
      host.changed();
      if (mine !== session) return;
      saving = false;
      if (granted.privacy.length === 0) {
        dialog.close(false);
        return;
      }
      saved = chosenScope;
      checks = granted.privacy;
      step = "result";
      render();
      body.scrollTop = 0;
      focusShown(done);
    }, (error: unknown) => {
      window.clearTimeout(slow);
      if (mine !== session) return;
      saving = false;
      step = "form";
      render();
      host.fail(error);
    });
  });
  done.addEventListener("click", () => dialog.close());
  fdaButton.addEventListener("click", () => { void desktop.openFullDiskAccess().catch((error: unknown) => host.fail(error)); });

  return {
    open,
    closeAll(): void {
      dialog.close(false);
    },
    /** Puts the words of the window in the language of the interface. */
    retranslate(): void {
      retranslate();
      render();
    },
  };
}
