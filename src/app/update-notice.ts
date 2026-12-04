import { desktop, type UpdateStatus } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { age, type AgeUnit } from "../ui/time";
import { setHidden, swap } from "../ui/motion";

// A panel that gets focus checks again when the last answer is older than this.
const STALE_SECONDS = 15 * 60;
const ageMessages: Record<Exclude<AgeUnit, "seconds">, Message> = {
  minutes: "minutesAgo", hours: "hoursAgo", days: "daysAgo",
};

export function mountUpdateNotice({ translate, setNoticeOpen, beforeRestart, moveFocus, held, showWaiting }: {
  translate: (message: Message) => string;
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
  /** The words of a restart button, which say "go back" while the waiting version is the older stable one. */
  const restartWords = [restart, settingsRestart].map(button => button.querySelector<HTMLElement>("[data-text]")!);

  let version: string | null = null;
  /** The waiting version is older than the running beta: Stable was chosen, and this is the way back. */
  let back = false;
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
    // The arrows turn while it looks.
    checkButton.toggleAttribute("aria-busy", checking);
  }

  function render(): void {
    const open = version !== null && version !== deferred && !held();
    const status = installing ? translate("updateInstalling") : failed ? translate("updateFailed")
      : version ? translate(back ? "updateBack" : "updateAvailable").replace("{version}", version) : "";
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
    const restartKey: Message = back ? "restartToGoBack" : "restartToUpdate";
    for (const node of restartWords) {
      if (node.dataset.text !== restartKey) {
        node.dataset.text = restartKey;
        node.textContent = translate(restartKey);
      }
    }
    renderCheck();
  }

  function take(status: UpdateStatus): void {
    if (status.checked !== checked) checkFailed = false;
    checked = status.checked;
    if (status.version === version && status.back === back) return;
    version = status.version;
    back = status.back;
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
    async start() {
      render();
      await desktop.onAvailableUpdate(() => { void refresh(); }).catch(() => {});
      await refresh();
    },
  };
}
