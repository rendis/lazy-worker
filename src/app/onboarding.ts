import { desktop, type ActivityAccessibility, type MeetingsSettings } from "../bridge/desktop";
import { speechModels } from "../bridge/meeting-asr";
import type { Message } from "../i18n/messages";
import { h, icon, setCollapse } from "../ui/dom";
import { messages } from "../i18n/messages";
import { actionButton, setTone, textLink } from "../ui/ui";
import { fadeText, hideNow, inTiming, outTiming, setHidden, still, swap } from "../ui/motion";

// The first-run setup. Each control drives the control of the same setting in Settings,
// so a choice made here is saved through the same path.

/** Where the setup leads when it closes: the tour, Help, or the guide at one tool. */
export type SetupExit = { to: "tour" } | { to: "help" } | { to: "guide"; tool: string };

/** The last step lists every tool in one line, each leading to its tab of the guide. */
const readyTools: readonly { id: string; icon: string; name: Message; line: Message }[] = [
  { id: "meetings", icon: "audio-lines", name: "meetings", line: "onboardingReadyMeetings" },
  { id: "devices", icon: "monitor-smartphone", name: "devices", line: "onboardingReadyDevices" },
  { id: "proxy", icon: "bot-message-square", name: "ai", line: "onboardingReadyAi" },
  { id: "awake", icon: "activity", name: "awake", line: "onboardingReadyAwake" },
  { id: "launcher", icon: "search", name: "launcherTitle", line: "onboardingReadyLauncher" },
];

export function mountOnboarding({ translate, meetings, accessibility, openAccessibility, onClose }: {
  translate: (message: Message) => string;
  /** The Meetings settings, saved through the same path as in Meetings. */
  meetings: { settings(): MeetingsSettings };
  accessibility: () => ActivityAccessibility | undefined;
  openAccessibility: () => void;
  onClose: (exit: SetupExit) => void;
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
  // The last step: one row for each tool, each leading to its tab of the guide, then Help and the tour.
  const english = (key: Message): string => messages.en[key];
  root.querySelector("#onboarding-tools")!.replaceChildren(...readyTools.map(tool => h("li", { class: "onboarding-tool" },
    h("span", { class: "onboarding-tool-icon", "aria-hidden": "true" }, icon(tool.icon)),
    h("span", { class: "onboarding-tool-words" },
      h("strong", { "data-text": tool.name }, english(tool.name)),
      h("span", { "data-text": tool.line }, english(tool.line))),
    textLink({
      label: [h("span", { "data-text": "onboardingReadySee" }, english("onboardingReadySee")), icon("arrow-right")],
      class: "onboarding-tool-see",
      attributes: { "data-see-tool": tool.id, "aria-label": english("onboardingReadySeeTool").replace("{tool}", english(tool.name)) },
      onClick: () => void close({ to: "guide", tool: tool.id }),
    }))));
  const seeLabels = () => {
    for (const link of root.querySelectorAll<HTMLElement>("[data-see-tool]")) {
      const tool = readyTools.find(entry => entry.id === link.dataset.seeTool)!;
      link.setAttribute("aria-label", translate("onboardingReadySeeTool").replace("{tool}", translate(tool.name)));
    }
  };
  root.querySelector("#onboarding-ready-actions")!.replaceChildren(
    actionButton({ icon: "book-open", tone: "secondary", label: h("span", { "data-text": "onboardingOpenHelp" }, english("onboardingOpenHelp")), onClick: () => void close({ to: "help" }) }),
    actionButton({ icon: "play", tone: "primary", label: h("span", { "data-text": "onboardingTakeTour" }, english("onboardingTakeTour")), onClick: () => void close({ to: "tour" }) }),
  );

  // What Meetings needs to record downloads by itself from the launch (the speech model, the voices, the search model);
  // a small chip of the last step says how far it is. It never holds the guide, and it asks nothing: the models are
  // chosen in Meetings.
  const meetingsRow = root.querySelector<HTMLElement>("#onboarding-meetings");
  const meetingsWords = h("span");
  meetingsRow?.replaceChildren(icon("loader-circle"), meetingsWords);
  async function readMeetings(): Promise<void> {
    if (!meetingsRow) return;
    const state = await desktop.getMeetingsState().catch(() => undefined);
    if (!state?.supported) return;
    const required = [...speechModels(meetings.settings()).map(kind => state.models[kind]), state.models.voices, state.models.embedding];
    const [done, all] = [required.reduce((sum, model) => sum + (model.status === "ready" ? model.bytes : model.done), 0), required.reduce((sum, model) => sum + model.bytes, 0)];
    const ready = required.every(model => model.status === "ready");
    if (ready !== meetingsRow.hasAttribute("data-ready")) {
      meetingsRow.toggleAttribute("data-ready", ready);
      meetingsRow.replaceChildren(icon(ready ? "check" : "loader-circle"), meetingsWords);
    }
    fadeText(meetingsWords, ready ? translate("onboardingMeetingsReady")
      : translate("onboardingMeetingsPreparing").replace("{percent}", String(all ? Math.floor((done / all) * 100) : 0)));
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
      // Hiding while sharing cannot be on without the permission: it shows Off and says what it needs.
      if (mirror.dataset.mirror === "hide-while-sharing") {
        const granted = state === "granted";
        if (!granted) mirror.checked = false;
        const note = mirror.closest(".setting-row")?.querySelector<HTMLElement>(".setting-note");
        const key: Message = granted ? "onboardingSharingNote" : "onboardingSharingNeeds";
        if (note && note.dataset.text !== key) {
          note.dataset.text = key;
          note.textContent = translate(key);
        }
      }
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
    fadeText(nextLabel, translate("continue"));
    // Back, Skip and Continue keep their place and fade, so the footer never moves. The last step leads on with its own
    // buttons: Help and the tour.
    back.toggleAttribute("data-gone", index === 0);
    skip.toggleAttribute("data-gone", last);
    next.toggleAttribute("data-gone", last);
    back.inert = index === 0;
    skip.inert = last;
    next.inert = last;
    seeLabels();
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

  async function close(exit: SetupExit = { to: "tour" }): Promise<void> {
    if (closing || root.hidden) return;
    closing = true;
    // Resize during the exit so Home first appears at its final width.
    const zoom = desktop.maximizeAfterSetup();
    const out = still(root) ? null : root.animate([{ opacity: 1 }, { opacity: 0 }], { ...outTiming, fill: "forwards" });
    if (out) await Promise.race([out.finished.catch(() => {}), new Promise(resolve => window.setTimeout(resolve, outTiming.duration + 60))]);
    await zoom;
    out?.cancel();
    closed(exit);
    if (out) workspace.animate([{ opacity: 0 }, { opacity: 1 }], inTiming);
  }

  function closed(exit: SetupExit): void {
    // The guide already faded out in `close`; a second fade would show it again for a moment.
    hideNow(root, true);
    delete workspace.dataset.onboarding;
    delete document.documentElement.dataset.onboarding;
    covered().forEach(element => { (element as HTMLElement).inert = false; });
    window.clearInterval(watch);
    window.clearInterval(meetingsWatch);
    // A guide that closes before its Keychain step lets the waiting reads go on now.
    allowKeychain();
    onClose(exit);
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
    if (index === steps.length - 1) void close();
    else show(index + 1);
  });
  skip.addEventListener("click", () => void close());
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
