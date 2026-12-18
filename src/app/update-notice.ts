import { desktop, type UpdateProgress, type UpdateStatus } from "../bridge/desktop";
import { progressBar } from "../ui/ui";
import type { Message } from "../i18n/messages";
import { age, type AgeUnit } from "../ui/time";
import { setHidden, swap } from "../ui/motion";

// A panel that gets focus checks again when the last answer is older than this.
const STALE_SECONDS = 15 * 60;
/** The version whose notice the person set aside with Later: that one stays quiet across launches, a newer one shows. */
const LATER = "update-later";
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

  // While it installs, a bar under each description shows how far the download is, then moves on its own while the
  // package installs. Every button of the update is off until the app restarts or the install fails.
  const bars = [description, settingsDescription].map(node => {
    const bar = progressBar({ label: translate("updateProgress"), class: "update-progress" });
    // In Settings the words share one place with the time of the last check, so the bar goes under that line.
    (node.closest(".settings-update-line") ?? node).after(bar.root);
    setHidden(bar.root, true);
    return bar;
  });
  let progress: UpdateProgress | null = null;

  let version: string | null = null;
  /** The waiting version is older than the running beta: Stable was chosen, and this is the way back. */
  let back = false;
  let deferred: string | null = localStorage.getItem(LATER);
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
    // While it downloads, the words say how far it is; once the package is here, that it installs and restarts.
    const downloading = installing && progress !== null && !progress.installing;
    const percent = downloading && progress!.total ? `${Math.floor(100 * progress!.downloaded / progress!.total)}%` : "";
    const phase = installing ? (downloading ? translate("updateDownloading").replace("{percent}", "").trim() : translate("updateInstalling")) : "";
    const status = installing ? (downloading ? translate("updateDownloading").replace("{percent}", percent).trim() : translate("updateInstalling"))
      : failed ? translate("updateFailed")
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
      if (button.disabled !== installing) button.disabled = installing;
    }
    for (const bar of bars) {
      setHidden(bar.root, !installing);
      bar.set(downloading && progress!.total ? progress!.downloaded / progress!.total : null);
    }
    // The announcement says each phase once, not every percent.
    const spoken = installing ? phase : open || failed ? status : "";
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
    progress = null;
    render();
    try {
      await beforeRestart();
      await desktop.restartToUpdate();
    } catch (error) {
      installing = false;
      progress = null;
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
    if (version) localStorage.setItem(LATER, version);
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
      await desktop.onUpdateProgress(next => {
        if (!installing) return;
        progress = next;
        render();
      }).catch(() => {});
      await desktop.onAvailableUpdate(() => { void refresh(); }).catch(() => {});
      await refresh();
    },
  };
}
