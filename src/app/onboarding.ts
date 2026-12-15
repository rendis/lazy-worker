import { desktop, type ActivityAccessibility, type MeetingsSettings } from "../bridge/desktop";
import { speechModels } from "../bridge/meeting-asr";
import type { Message } from "../i18n/messages";
import { h, setCollapse } from "../ui/dom";
import { messages } from "../i18n/messages";
import { setTone, textLink } from "../ui/ui";
import { fadeText, hideNow, inTiming, outTiming, setHidden, still, swap } from "../ui/motion";

// The first-run setup. Each control drives the control of the same setting in Settings,
// so a choice made here is saved through the same path.

export function mountOnboarding({ translate, meetings, accessibility, openAccessibility, onClose }: {
  translate: (message: Message) => string;
  /** The Meetings settings, saved through the same path as in Meetings. */
  meetings: { settings(): MeetingsSettings };
  accessibility: () => ActivityAccessibility | undefined;
  openAccessibility: () => void;
  onClose: () => void;
}) {
  const root = document.getElementById("onboarding")!;
  const workspace = root.closest<HTMLElement>(".workspace")!;
  const steps = [...root.querySelectorAll<HTMLElement>("[data-step]")];
  const back = root.querySelector<HTMLButtonElement>("#onboarding-back")!;
  const next = root.querySelector<HTMLButtonElement>("#onboarding-next")!;
  const nextLabel = next.querySelector("span")!;
  const skip = textLink({ label: h("span", { "data-text": "onboardingSkip" }, messages.en.onboardingSkip), attributes: { id: "onboarding-skip" } });
  root.querySelector("#onboarding-skip")!.replaceWith(skip);
  const progress = root.querySelector<HTMLElement>("#onboarding-progress")!;
  const mirrors = [...root.querySelectorAll<HTMLInputElement>("[data-mirror]")];
  const covered = () => [...workspace.children].filter(child => child !== root && !child.classList.contains("notification-stack"));
  const permission = root.querySelector<HTMLButtonElement>("#onboarding-permission")!;
  const permissionState = root.querySelector<HTMLElement>("#onboarding-permission-state")!;
  const guide = root.querySelector<HTMLElement>("#onboarding-permission-guide")!;
  // The Keychain step: the reads that waited since the launch run on its button, or when the guide closes.
  const keychain = root.querySelector<HTMLButtonElement>("#onboarding-keychain")!;
  const keychainState = root.querySelector<HTMLElement>("#onboarding-keychain-state")!;
  let keychainAllowed = false;
  function allowKeychain(): void {
    if (keychainAllowed) return;
    keychainAllowed = true;
    keychain.disabled = true;
    keychainState.textContent = translate("onboardingKeychainAllowed");
    keychainState.toggleAttribute("data-granted", true);
    renderLead();
    void desktop.allowKeychain().catch(() => {});
  }
  keychain.addEventListener("click", allowKeychain);
  // What Meetings needs to record downloads by itself from the launch (the speech model, the voices, the search model);
  // the last step says how far it is. It never holds the guide, and it asks nothing: the models are chosen in Meetings.
  const meetingsRow = root.querySelector<HTMLElement>("#onboarding-meetings");
  const meetingsNote = root.querySelector<HTMLElement>("#onboarding-meetings-note");
  async function readMeetings(): Promise<void> {
    if (!meetingsRow || !meetingsNote) return;
    const state = await desktop.getMeetingsState().catch(() => undefined);
    if (!state?.supported) return;
    const required = [...speechModels(meetings.settings()).map(kind => state.models[kind]), state.models.voices, state.models.embedding];
    const [done, all] = [required.reduce((sum, model) => sum + (model.status === "ready" ? model.bytes : model.done), 0), required.reduce((sum, model) => sum + model.bytes, 0)];
    meetingsNote.textContent = required.every(model => model.status === "ready") ? translate("onboardingMeetingsReady")
      : translate("onboardingMeetingsNote").replace("{percent}", String(all ? Math.floor((done / all) * 100) : 0));
    setHidden(meetingsRow, false);
  }
  const meetingsWatch = window.setInterval(() => {
    if (root.hidden) return;
    if (steps[index]?.dataset.step === "ready") void readMeetings();
  }, 1000);
  let index = 0;
  let closing = false;
  let watch: number | undefined;

  function missingPermission(): boolean {
    const state = accessibility();
    return state === "required" || state === "unavailable";
  }

  function setGuide(open: boolean): void {
    setCollapse(guide, open);
  }

  /** Follows what the app learns while the setup is open, such as a granted permission. */
  function sync(): void {
    const state = accessibility();
    if (!missingPermission()) setGuide(false);
    permissionState.textContent = translate(state === "granted" ? "accessibilityGranted"
      : state === "unsupported" ? "onboardingPermissionPreview" : "onboardingPermissionMissing");
    permissionState.toggleAttribute("data-granted", state === "granted");
    permission.disabled = state === "granted" || state === "unsupported" || state === undefined;
    // While the permission is missing, this button is the next thing to do, so it stands out.
    permission.classList.toggle("primary", missingPermission());
    permission.toggleAttribute("data-attention", missingPermission());
    for (const mirror of mirrors) {
      if (mirror.dataset.mirrorWhen === "leave") continue;
      const setting = target(mirror);
      mirror.disabled = setting.disabled;
      if (mirror.checked !== setting.checked) mirror.checked = setting.checked;
    }
  }

  const dots = () => progress.replaceChildren(...steps.map(() => document.createElement("span")));
  dots();

  function target(mirror: HTMLInputElement): HTMLInputElement {
    return document.getElementById(mirror.dataset.mirror!) as HTMLInputElement;
  }

  function push(mirror: HTMLInputElement): void {
    const setting = target(mirror);
    if (setting.checked === mirror.checked) return;
    setting.checked = mirror.checked;
    setting.dispatchEvent(new Event("change"));
  }

  /** A deferred control changes the system, so it applies when the user leaves its step. */
  function leave(step: HTMLElement): void {
    for (const mirror of mirrors) {
      if (mirror.dataset.mirrorWhen === "leave" && step.contains(mirror)) push(mirror);
    }
  }

  function render(): void {
    const last = index === steps.length - 1;
    fadeText(nextLabel, translate(last ? "onboardingFinish" : "continue"));
    // Back and Skip keep their place and fade, so the footer never moves.
    back.toggleAttribute("data-gone", index === 0);
    skip.toggleAttribute("data-gone", last);
    back.inert = index === 0;
    skip.inert = last;
    progress.setAttribute("aria-label",
      translate("onboardingProgress").replace("{n}", String(index + 1)).replace("{total}", String(steps.length)));
    [...progress.children].forEach((dot, position) => dot.toggleAttribute("data-current", position === index));
    sync();
  }

  /** One filled button: on the Keychain step, Allow leads until it is pressed, and Continue waits outlined. */
  function renderLead(): void {
    const waiting = steps[index].dataset.step === "keychain" && !keychainAllowed;
    setTone(keychain, waiting ? "primary" : "secondary");
    setTone(next, waiting ? "secondary" : "primary");
  }

  function show(position: number): void {
    root.dataset.direction = position < index ? "back" : "forward";
    index = position;
    root.dataset.step = steps[index].dataset.step;
    renderLead();
    // The step that leaves fades out first, then the new one comes in.
    swap([steps[index]], steps.filter((_, at) => at !== index), () => {
      if (index === position && !closing) steps[position].querySelector<HTMLElement>("h1")?.focus({ preventScroll: true });
    });
    render();
  }

  async function close(): Promise<void> {
    if (closing || root.hidden) return;
    closing = true;
    // Resize during the exit so Home first appears at its final width.
    const zoom = desktop.maximizeAfterSetup();
    const out = still(root) ? null : root.animate([{ opacity: 1 }, { opacity: 0 }], { ...outTiming, fill: "forwards" });
    if (out) await Promise.race([out.finished.catch(() => {}), new Promise(resolve => window.setTimeout(resolve, outTiming.duration + 60))]);
    await zoom;
    out?.cancel();
    closed();
    if (out) workspace.animate([{ opacity: 0 }, { opacity: 1 }], inTiming);
  }

  function closed(): void {
    // The guide already faded out in `close`; a second fade would show it again for a moment.
    hideNow(root, true);
    delete workspace.dataset.onboarding;
    delete document.documentElement.dataset.onboarding;
    covered().forEach(element => { (element as HTMLElement).inert = false; });
    window.clearInterval(watch);
    window.clearInterval(meetingsWatch);
    // A guide that closes before its Keychain step lets the waiting reads go on now.
    allowKeychain();
    onClose();
  }

  for (const mirror of mirrors) {
    if (mirror.dataset.mirrorWhen === "leave") continue;
    mirror.addEventListener("change", () => {
      // Without the permission the option cannot turn on. The guide says why and shows what to do.
      if (mirror.dataset.mirror === "hide-while-sharing" && mirror.checked && missingPermission()) {
        mirror.checked = false;
        setGuide(true);
        return;
      }
      push(mirror);
    });
  }
  back.addEventListener("click", () => show(index - 1));
  next.addEventListener("click", () => {
    leave(steps[index]);
    if (index === steps.length - 1) close();
    else show(index + 1);
  });
  skip.addEventListener("click", close);
  permission.addEventListener("click", () => {
    setGuide(true);
    openAccessibility();
  });

  return {
    render,
    isOpen: () => !root.hidden,
    open(): void {
      closing = false;
      // A new profile must not create a login item when someone just skips the guide.
      for (const mirror of mirrors) mirror.checked = target(mirror).checked;
      watch = window.setInterval(sync, 500);
      workspace.dataset.onboarding = "";
      // The title bar sits outside the workspace. Its bell waits until the setup is done.
      document.documentElement.dataset.onboarding = "";
      covered().forEach(element => { (element as HTMLElement).inert = true; });
      setHidden(root, false);
      show(0);
    },
  };
}
