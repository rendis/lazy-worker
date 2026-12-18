import { desktop } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { hideNow, inTiming, outTiming, setHidden, still } from "../ui/motion";

// The first run, on one screen: language, appearance and whether Lazy Worker opens at login. Each control drives the
// control of the same setting in Settings, so a choice made here is saved through the same path. Everything else is
// explained where it is first needed: the keychain (`keychain.ts`), the permissions (`askKnown`), the tools (Home).

export function mountOnboarding({ translate, launcherShortcut, detection, onClose }: {
  translate: (message: Message) => string;
  /** "Tell me when a meeting starts": whether this device can, and whether it is on now. Off, detection stays off. */
  detection: { supported: () => boolean; on: () => boolean };
  /** The launcher shortcut as the person reads it, or an empty string when none is set. */
  launcherShortcut: () => string;
  /** `detect` is the answer of the switch: only when it is on does detection start. */
  onClose: (setup: { detect: boolean }) => void;
}) {
  const root = document.getElementById("onboarding")!;
  const workspace = root.closest<HTMLElement>(".workspace")!;
  const start = root.querySelector<HTMLButtonElement>("#onboarding-next")!;
  const mirrors = [...root.querySelectorAll<HTMLInputElement>("[data-mirror]")];
  const line = root.querySelector<HTMLElement>("#onboarding-launcher-line")!;
  const detectRow = root.querySelector<HTMLElement>("#onboarding-detect-row")!;
  const detect = root.querySelector<HTMLInputElement>("input[data-onboarding-detect]")!;
  const covered = () => [...workspace.children].filter(child => child !== root && !child.classList.contains("notification-stack"));
  let closing = false;

  const target = (mirror: HTMLInputElement) => document.getElementById(mirror.dataset.mirror!) as HTMLInputElement;

  /** Says which shortcut opens the Quick launcher, in the language shown. */
  function render(): void {
    const shortcut = launcherShortcut();
    line.textContent = translate("onboardingLauncherLine").replace("{shortcut}", shortcut);
    setHidden(line, shortcut === "");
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
    onClose({ detect: detecting });
    if (out) workspace.animate([{ opacity: 0 }, { opacity: 1 }], inTiming);
  }

  start.addEventListener("click", () => void close());

  return {
    render,
    isOpen: () => !root.hidden,
    open(): void {
      closing = false;
      // A new profile must not create a login item when someone just leaves: the switch starts as the setting is.
      for (const mirror of mirrors) {
        mirror.checked = target(mirror).checked;
        // The login item exists only in the app. Without it the row is not offered, as in Settings.
        setHidden(mirror.closest<HTMLElement>(".setting-row")!, !desktop.macApp);
      }
      // Only a device that can follow meetings offers the switch; it starts as detection is now (on for a new profile).
      detect.checked = detection.on();
      setHidden(detectRow, !detection.supported());
      workspace.dataset.onboarding = "";
      // The title bar sits outside the workspace. Its bell waits until the setup is done.
      document.documentElement.dataset.onboarding = "";
      covered().forEach(element => { (element as HTMLElement).inert = true; });
      setHidden(root, false);
      render();
      root.querySelector<HTMLElement>("h1")?.focus({ preventScroll: true });
    },
  };
}
