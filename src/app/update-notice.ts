import { desktop, type UpdateStatus } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { age, type AgeUnit } from "../ui/time";
import { durations, setHidden, swap, fadeText } from "../ui/motion";
import { confirmInline } from "../ui/ui";
import { h } from "../ui/dom";

// A panel that gets focus checks again when the last answer is older than this.
const STALE_SECONDS = 15 * 60;
const ageMessages: Record<Exclude<AgeUnit, "seconds">, Message> = {
  minutes: "minutesAgo", hours: "hoursAgo", days: "daysAgo",
};

export function mountUpdateNotice({ translate, setNoticeOpen, beforeRestart, moveFocus, held, showWaiting, chooseStable }: {
  translate: (message: Message) => string;
  /** Shows Stable as the chosen channel, which going back to the stable version sets natively. */
  chooseStable: () => void;
  /** True while the notice must wait, such as during the setup guide. */
  held: () => boolean;
  setNoticeOpen: (notice: HTMLElement, open: boolean) => void;
  beforeRestart: () => Promise<void>;
  moveFocus: () => void;
  /** Marks the place of the Settings section, which shows while an update waits. */
  showWaiting: (waiting: boolean) => void;
}) {
  const notice = document.getElementById("update-notice")!;
  const checkLine = document.getElementById("update-check-line")!;
  const description = document.getElementById("update-description")!;
  const settingsDescription = document.getElementById("settings-update-description")!;
  const announcement = document.getElementById("update-announcement")!;
  const restart = document.querySelector<HTMLButtonElement>("#update-restart")!;
  const settingsRestart = document.querySelector<HTMLButtonElement>("#settings-update-restart")!;
  const later = document.querySelector<HTMLButtonElement>("#update-later")!;
  const checkButton = document.querySelector<HTMLButtonElement>("#update-check")!;
  const checkStatus = document.getElementById("update-check-status")!;
  const returnRow = document.getElementById("return-stable-row")!;
  const returnNote = document.getElementById("return-stable-note")!;
  const returnAction = document.getElementById("return-stable-action")!;
  const returnButton = document.querySelector<HTMLButtonElement>("#return-stable")!;
  /** A swap shows the new part after the old one faded out, so the focus waits for it. */
  const focusAfterSwap = (target: HTMLElement): void => {
    window.setTimeout(() => target.focus({ preventScroll: true }), durations.fadeOut + 20);
  };
  const returnAsk = confirmInline({
    // Words by key, so a change of language reaches them.
    question: h("span", { "data-text": "returnToStableConfirm" }, translate("returnToStableConfirm")),
    yes: h("span", { "data-text": "returnToStableYes" }, translate("returnToStableYes")),
    hidden: true,
    onYes: () => { void goBack(); },
    // While it installs, nothing cancels it: the question stays with both answers off, and Escape does nothing.
    onNo: () => {
      if (returning) return;
      swap([returnButton], [returnAsk.root]);
      focusAfterSwap(returnButton);
    },
  });
  returnAction.append(returnAsk.root);
  let returning = false;
  let runningBeta = false;

  let version: string | null = null;
  let deferred: string | null = null;
  let installing = false;
  let failed = false;
  let checked: number | null = null;
  let checking = false;
  let checkFailed = false;
  let refreshRevision = 0;

  function sinceCheck(): number {
    return checked === null ? 0 : Date.now() / 1000 - checked;
  }

  function renderCheck(): void {
    let status = "";
    if (checking) status = translate("updateChecking");
    else if (checkFailed) status = translate("updateCheckFailed");
    else if (checked !== null) {
      const { value, unit } = age(sinceCheck());
      const elapsed = unit === "seconds" ? translate("justNow") : translate(ageMessages[unit]).replace("{n}", String(value));
      const when = translate("updateChecked").replace("{age}", elapsed);
      status = version ? when : `${translate("upToDate")} · ${when}`;
    }
    if (checkStatus.textContent !== status) checkStatus.textContent = status;
    checkButton.setAttribute("aria-disabled", String(checking || installing));
  }

  function render(): void {
    const open = version !== null && version !== deferred && !held();
    const status = installing ? translate("updateInstalling") : failed ? translate("updateFailed")
      : version ? translate("updateAvailable").replace("{version}", version) : "";
    if ((!open && notice.contains(document.activeElement)) || (!version && document.activeElement === settingsRestart)) {
      moveFocus();
    }
    setNoticeOpen(notice, open);
    // The section opens and closes over a short time, like every other part of the panel.
    // The Updates row offers one action: Restart to update while a version waits, else Check for updates.
    const waiting = version !== null;
    const check = desktop.showUpdateCheck && !waiting ? [checkButton] : [];
    swap(waiting ? [settingsRestart, settingsDescription] : [...check, checkLine],
      waiting ? [checkButton, checkLine] : [settingsRestart, settingsDescription]);
    if (!desktop.showUpdateCheck) setHidden(checkButton, true);
    showWaiting(version !== null);
    for (const node of [description, settingsDescription]) node.textContent = status;
    for (const button of [restart, settingsRestart, later]) {
      button.setAttribute("aria-disabled", String(installing));
    }
    const spoken = open || installing || failed ? status : "";
    if (announcement.textContent !== spoken) announcement.textContent = spoken;
    // A stable version that waits is the way back already, through Restart to update, so the row goes.
    const stableWaits = version !== null && !version.includes("-");
    setHidden(returnRow, !desktop.macApp || !runningBeta || (stableWaits && !returning));
    renderCheck();
  }

  function take(status: UpdateStatus): void {
    if (status.checked !== checked) checkFailed = false;
    checked = status.checked;
    if (status.version === version) return;
    version = status.version;
    failed = false;
  }

  async function check(): Promise<void> {
    if (checking || installing) return;
    checking = true;
    checkFailed = false;
    render();
    ++refreshRevision;
    try {
      take(await desktop.checkForUpdate());
    } catch {
      checkFailed = true;
    }
    checking = false;
    render();
  }

  async function refresh(): Promise<void> {
    if (!desktop.macApp) return;
    const revision = ++refreshRevision;
    const status = await desktop.getUpdateStatus().catch(() => undefined);
    if (revision !== refreshRevision || status === undefined) return;
    take(status);
    render();
    if (sinceCheck() > STALE_SECONDS) void check();
  }

  /** Installs the newest stable release over the beta that runs. The app restarts when it worked. */
  async function goBack(): Promise<void> {
    if (returning || installing) return;
    returning = true;
    installing = true;
    for (const button of [returnAsk.yes, returnAsk.no]) button.setAttribute("aria-disabled", "true");
    returnRow.setAttribute("aria-busy", "true");
    fadeText(returnNote, translate("updateInstalling"));
    render();
    // The app sets Stable first, whatever happens next, so the choice shows it at once.
    chooseStable();
    try {
      await beforeRestart();
      await desktop.returnToStable();
    } catch (error) {
      returning = false;
      installing = false;
      for (const button of [returnAsk.yes, returnAsk.no]) button.removeAttribute("aria-disabled");
      returnRow.removeAttribute("aria-busy");
      swap([returnButton], [returnAsk.root]);
      focusAfterSwap(returnButton);
      const known: Message[] = ["updateNotBeta", "updateNoStable", "updateCheckFailed"];
      fadeText(returnNote, translate(known.includes(error as Message) ? error as Message : "updateFailed"));
      render();
    }
  }

  async function apply(): Promise<void> {
    if (installing || version === null) return;
    installing = true;
    failed = false;
    render();
    try {
      await beforeRestart();
      await desktop.restartToUpdate();
    } catch (error) {
      installing = false;
      if (error === "updateChanged") await refresh();
      else failed = true;
      render();
    }
  }

  returnButton.addEventListener("click", () => {
    if (installing) return;
    // A new try starts from the plain note, not from the last failure.
    fadeText(returnNote, translate("returnToStableNote"));
    swap([returnAsk.root], [returnButton]);
    focusAfterSwap(returnAsk.no);
  });
  restart.addEventListener("click", apply);
  settingsRestart.addEventListener("click", apply);
  checkButton.addEventListener("click", () => { void check(); });
  setInterval(renderCheck, 30_000);
  later.addEventListener("click", () => {
    if (installing) return;
    deferred = version;
    failed = false;
    render();
  });

  return {
    render,
    refresh,
    /** Looks for an update now, as Check for updates does. */
    check,
    /** `version` is the running one: a beta (`1.1.0-beta.1`) shows the way back to the stable version. */
    async start(version?: string) {
      runningBeta = version?.includes("-") === true;
      render();
      await desktop.onAvailableUpdate(() => { void refresh(); }).catch(() => {});
      await refresh();
    },
  };
}
