import { desktop } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { mountPermissions, type PermissionsHost } from "../settings/permissions";
import type { PermissionId } from "../settings/permission-state";
import { setText } from "../ui/dom";
import { hideNow, inTiming, only, outTiming, setHidden, still } from "../ui/motion";

// The first run, in three steps. The first is one screen: language, appearance, whether Lazy Worker opens at login, whether
// it tells you when a meeting starts, and the shortcut of the Quick launcher (the same field as Settings, which flags a
// shortcut another app holds and records a new one). Each control drives the control of the same setting in Settings, so a choice made here is saved through the
// same path. The second shows how Keep awake works when it is turned on, with the usual setup chosen (no limit, awake on
// the charger, and with the lid closed on the charger): each choice drives the same choice in Awake when the setup
// closes, so the lid asks for the administrator password there, after its own explanation. The third shows the permissions a person is likely to need, the same rows as Settings › Permissions and
// privacy: nothing is asked by itself, each button explains first (`askKnown`) and then lets macOS ask, and Continue is
// always there. Everything else is explained where it is first needed: the keychain (`keychain.ts`), the tools (Home).

/** The permissions the second step lists: what most people use, with the one that macOS cannot report (system audio) explained. */
const LISTED: readonly PermissionId[] = ["microphone", "systemAudio", "screenRecording", "accessibility", "notifications"];
/** How often the rows read what macOS lets an app read, while the step shows, so an Allow in System Settings is seen. */
const READ_EVERY = 1500;

export function mountOnboarding({ translate, detection, permissions, onClose }: {
  translate: (message: Message) => string;
  /** "Tell me when a meeting starts" and "Record it by itself": whether this device can, and whether each is on now. */
  detection: { supported: () => boolean; on: () => boolean; records: () => boolean };
  /** What the permission rows need from the app, and a read of what the app keeps about them (Accessibility). */
  permissions: { host: PermissionsHost; read: () => Promise<void> };
  /** `detect` is the answer of the switch: only when it is on does detection start. `record`: a detected meeting is recorded by itself. */
  /** `awake`: Keep awake turns on now and at every launch (the switch of its step). */
  onClose: (setup: { detect: boolean; record?: boolean; awake: boolean }) => void;
}) {
  const root = document.getElementById("onboarding")!;
  const workspace = root.closest<HTMLElement>(".workspace")!;
  const start = root.querySelector<HTMLButtonElement>("#onboarding-next")!;
  const startWords = start.querySelector<HTMLElement>("[data-text]")!;
  const back = root.querySelector<HTMLButtonElement>("#onboarding-back")!;
  const setup = root.querySelector<HTMLElement>("#onboarding-setup")!;
  const permissionsStep = root.querySelector<HTMLElement>("#onboarding-permissions-step")!;
  const awakeStep = root.querySelector<HTMLElement>("#onboarding-awake-step")!;
  const lidRow = root.querySelector<HTMLElement>("#onboarding-lid-row")!;
  const betaLine = root.querySelector<HTMLElement>("#onboarding-beta")!;
  /** Whether this build is a beta: then the first step says it gets the test versions. */
  let beta = false;
  const awakeOn = root.querySelector<HTMLInputElement>("input[data-onboarding-awake-on]")!;
  const awakeScreen = root.querySelector<HTMLInputElement>("input[data-onboarding-awake-screen]")!;
  const later = root.querySelector<HTMLElement>("#onboarding-permissions-later")!;
  const mirrors = [...root.querySelectorAll<HTMLInputElement>("[data-mirror]")];
  const detectRow = root.querySelector<HTMLElement>("#onboarding-detect-row")!;
  const detect = root.querySelector<HTMLInputElement>("input[data-onboarding-detect]")!;
  const recordRow = root.querySelector<HTMLElement>("#onboarding-record-row")!;
  const record = root.querySelector<HTMLInputElement>("input[data-onboarding-record]")!;
  /** There is nothing to record by itself while no meeting is detected. */
  const showRecord = () => setHidden(recordRow, detectRow.hidden || !detect.checked);
  detect.addEventListener("change", showRecord);
  // The window that explains a permission opens over this screen, so it is neither covered nor made inert.
  const covered = () => [...workspace.children].filter(child => child !== root && !child.classList.contains("notification-stack") && child.id !== "permission-window");
  let closing = false;
  type Step = "setup" | "awake" | "permissions";
  let step: Step = "setup";
  const stepOf: Record<Step, HTMLElement> = { setup, awake: awakeStep, permissions: permissionsStep };
  const titleOf: Record<Step, string> = { setup: "#onboarding-title", awake: "#onboarding-awake-title", permissions: "#onboarding-permissions-title" };
  /** The steps this device shows, in order: the permissions only where macOS has them to show. */
  const steps = (): Step[] => rows ? ["setup", "awake", "permissions"] : ["setup", "awake"];
  /** The choice of the step of Keep awake for one setting (`run`, `power`, `lid`). */
  const awakeChoice = (name: string) => root.querySelector<HTMLInputElement>(`[data-onboarding-awake="${name}"] input:checked`)?.value;

  const target = (mirror: HTMLInputElement) => document.getElementById(mirror.dataset.mirror!) as HTMLInputElement;

  // The rows of the permissions: the same builder as Settings, so a row says and does the same in both places.
  const rows = desktop.showsPermissions
    ? mountPermissions(permissions.host, root.querySelector<HTMLElement>("#onboarding-permission-column")!, { only: LISTED, headings: false })
    : undefined;
  let reading: number | undefined;

  /** Says which button leads on, in the language shown. The shortcut field is drawn by Settings. */
  function render(): void {
    // Every step but the last leads on (Continue); the last one starts (Start).
    const order = steps();
    const words: Message = order[order.length - 1] === step ? "onboardingStart" : "continue";
    startWords.dataset.text = words;
    setText(startWords, translate(words));
    rows?.retranslate();
  }

  /** Reads what macOS lets an app read without asking, so a permission allowed meanwhile shows as allowed. */
  async function read(): Promise<void> {
    if (!rows || step !== "permissions") return;
    await permissions.read().catch(() => {});
    await rows.refresh().catch(() => {});
  }

  /**
   * Where the setup is, kept in this webview so the restart macOS asks for after some permissions (Screen Recording)
   * comes back to the same step with the same choices. The native side keeps the first run open until the setup
   * closes (`SETUP_PENDING`); this keeps the place. It is removed when the setup closes.
   */
  const PROGRESS = "lazy-worker-setup-progress";
  type Progress = { step: Step; mirrors: Record<string, boolean>; detect: boolean; record?: boolean; awakeOn?: boolean; awakeScreen?: boolean; awake: Record<string, string> };
  function keep(): void {
    const progress: Progress = {
      step,
      mirrors: Object.fromEntries(mirrors.map(mirror => [mirror.dataset.mirror!, mirror.checked])),
      detect: detect.checked,
      record: record.checked,
      awakeOn: awakeOn.checked,
      awakeScreen: awakeScreen.checked,
      awake: Object.fromEntries(["run", "power", "lid"].flatMap(name => { const value = awakeChoice(name); return value ? [[name, value]] : []; })),
    };
    try { localStorage.setItem(PROGRESS, JSON.stringify(progress)); } catch { /* A full or blocked store only loses the place. */ }
  }
  function kept(): Progress | undefined {
    try {
      const progress = JSON.parse(localStorage.getItem(PROGRESS) ?? "null") as Progress | null;
      return progress && ["setup", "awake", "permissions"].includes(progress.step) ? progress : undefined;
    } catch { return undefined; }
  }
  root.addEventListener("change", () => { if (!root.hidden && !closing) keep(); });

  function go(next: Step): void {
    if (next === step) return;
    step = next;
    keep();
    only([setup, awakeStep, permissionsStep], [stepOf[next]]);
    render();
    setHidden(back, next === "setup");
    window.clearInterval(reading);
    if (next === "permissions") {
      void read();
      reading = window.setInterval(() => void read(), READ_EVERY);
    }
    setHidden(later, next !== "permissions");
    setHidden(betaLine, !beta || next !== "setup");
    root.querySelector<HTMLElement>(titleOf[next])?.focus({ preventScroll: true });
  }

  function push(mirror: HTMLInputElement): void {
    const setting = target(mirror);
    if (setting.checked === mirror.checked) return;
    setting.checked = mirror.checked;
    setting.dispatchEvent(new Event("change"));
  }

  async function close(): Promise<void> {
    if (closing || root.hidden) return;
    closing = true;
    window.clearInterval(reading);
    const detecting = !detectRow.hidden && detect.checked;
    // A login item is made only when the person presses Start, so skipping the screen changes nothing on the device.
    for (const mirror of mirrors) push(mirror);
    // Resize during the exit so Home first appears at its final width.
    const zoom = desktop.maximizeAfterSetup();
    const out = still(root) ? null : root.animate([{ opacity: 1 }, { opacity: 0 }], { ...outTiming, fill: "forwards" });
    if (out) await Promise.race([out.finished.catch(() => {}), new Promise(resolve => window.setTimeout(resolve, outTiming.duration + 60))]);
    await zoom;
    out?.cancel();
    // The screen already faded out above; a second fade would show it again for a moment.
    hideNow(root, true);
    delete workspace.dataset.onboarding;
    delete document.documentElement.dataset.onboarding;
    covered().forEach(element => { (element as HTMLElement).inert = false; });
    // The choices reach Awake before the switch turns it on, so it starts as they say.
    applyAwake();
    onClose({ detect: detecting, record: detecting ? record.checked : undefined, awake: awakeOn.checked });
    try { localStorage.removeItem(PROGRESS); } catch { /* Nothing kept. */ }
    if (out) workspace.animate([{ opacity: 0 }, { opacity: 1 }], inTiming);
  }

  /**
   * Sets Keep awake as the step chose, by pressing the same choices in Awake: the lid then explains and asks for the
   * administrator password there, as it does when the person picks it in Awake. A choice that is already set is left.
   */
  function applyAwake(): void {
    const press = (selector: string) => {
      const input = document.querySelector<HTMLInputElement>(selector);
      if (input && !input.checked) input.click();
    };
    const run = awakeChoice("run"), power = awakeChoice("power"), lid = awakeChoice("lid");
    if (run) press(`#caffeinate-run-mode-${run}`);
    if (power) press(`#caffeinate-form input[name="caffeinate-power"][value="${power}"]`);
    // Off is the usual setup, and Awake may already hold it on for a person who ran the setup again.
    const screen = document.querySelector<HTMLInputElement>('#caffeinate-form [data-caffeinate-option="d"]');
    if (screen && screen.checked !== awakeScreen.checked) screen.click();
    if (lid && !lidRow.hidden) press(`#caffeinate-lid input[value="${lid}"]`);
  }

  start.addEventListener("click", () => {
    const order = steps();
    const next = order[order.indexOf(step) + 1];
    if (next) go(next);
    else void close();
  });
  back.addEventListener("click", () => {
    const order = steps();
    go(order[Math.max(0, order.indexOf(step) - 1)]);
  });
  // The person allowed something in System Settings and comes back: the rows read again, which never asks anything.
  window.addEventListener("focus", () => void read());

  return {
    render,
    isOpen: () => !root.hidden,
    open(): void {
      closing = false;
      step = "setup";
      hideNow(setup, false);
      hideNow(permissionsStep, true);
      hideNow(awakeStep, true);
      hideNow(back, true);
      hideNow(later, true);
      // A new profile must not create a login item when someone just leaves: the switch starts as the setting is.
      for (const mirror of mirrors) {
        mirror.checked = target(mirror).checked;
        // The login item exists only in the app. Without it the row is not offered, as in Settings.
        setHidden(mirror.closest<HTMLElement>(".setting-row")!, !desktop.showsLoginItem);
      }
      // Only a device that can follow meetings offers the switch; it starts as detection is now (on for a new profile).
      detect.checked = detection.on();
      setHidden(detectRow, !detection.supported());
      record.checked = detection.records();
      showRecord();
      awakeOn.checked = true;
      awakeScreen.checked = false;
      // The lid row shows only on a device with a lid that macOS lets the app keep awake.
      setHidden(lidRow, true);
      void desktop.getLidStatus().then(status => setHidden(lidRow, !status.supported)).catch(() => {});
      // A beta starts on the Beta channel: one line in the footer of the first step says so, and where to change it.
      beta = false;
      hideNow(betaLine, true);
      void desktop.getVersion().then(version => {
        beta = version.includes("-");
        if (!setup.hidden) setHidden(betaLine, !beta);
      }).catch(() => {});
      workspace.dataset.onboarding = "";
      // The title bar sits outside the workspace. Its bell waits until the setup is done.
      document.documentElement.dataset.onboarding = "";
      covered().forEach(element => { (element as HTMLElement).inert = true; });
      setHidden(root, false);
      render();
      // After a restart in the middle of the setup, it comes back where it was, with the choices made so far.
      const progress = kept();
      if (progress) {
        for (const mirror of mirrors) {
          const checked = progress.mirrors[mirror.dataset.mirror!];
          if (checked !== undefined) mirror.checked = checked;
        }
        if (!detectRow.hidden) detect.checked = progress.detect;
        if (progress.record !== undefined) record.checked = progress.record;
        showRecord();
        if (progress.awakeOn !== undefined) awakeOn.checked = progress.awakeOn;
        if (progress.awakeScreen !== undefined) awakeScreen.checked = progress.awakeScreen;
        for (const [name, value] of Object.entries(progress.awake)) {
          const input = root.querySelector<HTMLInputElement>(`[data-onboarding-awake="${name}"] input[value="${value}"]`);
          if (input && !input.checked) input.click();
        }
        if (steps().includes(progress.step)) go(progress.step);
      }
      if (step === "setup") root.querySelector<HTMLElement>("h1")?.focus({ preventScroll: true });
    },
  };
}
