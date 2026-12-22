import { desktop } from "../bridge/desktop";
import type { ActivityAccessibility } from "../bridge/desktop-types";
import type { Message } from "../i18n/messages";
import { h, icon, labels, setText } from "../ui/dom";
import { setHidden } from "../ui/motion";
import { rememberExplained, wasExplained } from "../ui/permission";
import { actionButton, infoTip, permissionState, setPermissionState } from "../ui/ui";
import { describe, groupOf, permissionIds, type PermissionAction, type PermissionGroup, type PermissionId, type Reads } from "./permission-state";

export type PermissionsHost = {
  translate(key: Message): string;
  /** A window that controls another device lists only Accessibility: the other permissions are asked at that device. */
  remote: boolean;
  accessibility(): ActivityAccessibility | undefined;
  accessibilityOpening(): boolean;
  /** Explains Accessibility and asks for it, as the places that need it do. */
  openAccessibility(): void;
  /** Leads to the place where something is set up, such as `devices:access`. */
  openRoute(route: string): void;
  /** The mode of the notifications, to tell a permission that waits for the person from one that is not needed yet. */
  notificationMode(): Reads["notificationMode"];
  fail(message: Message): void;
  errorMessage(error: unknown, fallback: Message): Message;
};

const glyphs: Record<PermissionId, string> = {
  microphone: "mic", systemAudio: "audio-lines", screenRecording: "monitor", accessibility: "accessibility",
  localNetwork: "wifi", remoteAccess: "laptop-minimal", screenSharing: "monitor-up", files: "folder-open", notifications: "bell",
};
const titles: Record<PermissionId, Message> = {
  microphone: "permRowMicrophone", systemAudio: "permRowSystemAudio", screenRecording: "permRowScreen", accessibility: "permRowAccessibility",
  localNetwork: "permRowLocalNetwork", remoteAccess: "permRowRemote", screenSharing: "permRowScreenSharing", files: "permRowFiles", notifications: "permRowNotifications",
};
const whys: Record<PermissionId, Message> = {
  microphone: "permRowMicrophoneWhy", systemAudio: "permRowSystemAudioWhy", screenRecording: "permRowScreenWhy", accessibility: "permRowAccessibilityWhy",
  localNetwork: "permRowLocalNetworkWhy", remoteAccess: "permRowRemoteWhy", screenSharing: "permRowScreenSharingWhy", files: "permRowFilesWhy", notifications: "permRowNotificationsWhy",
};
const groupTitles: Record<PermissionGroup, Message> = {
  meetings: "permGroupMeetings", activity: "permGroupActivity", devices: "permGroupDevices", general: "permGroupGeneral",
};
const actionWords: Record<PermissionAction, { glyph: string; words: Message }> = {
  allow: { glyph: "lock-keyhole-open", words: "permissionAllow" },
  settings: { glyph: "external-link", words: "permissionOpenSettings" },
  setup: { glyph: "arrow-right", words: "permissionSetUp" },
};

/**
 * The tab "Permissions and privacy": one row for each thing macOS lets the person decide, in groups by what it is for.
 * A row says what it lets Lazy Worker do, what it is now (only when macOS lets the app read that without asking), and
 * its one action. Drawing a row never asks macOS anything: a prompt comes only from the button of a row, after its window.
 */
export function mountPermissions(
  host: PermissionsHost, column: HTMLElement,
  /** `only` lists just those permissions (the first run asks for the ones a person is likely to need now), and `headings: false` draws them as one list with no sections. */
  options: { only?: readonly PermissionId[]; headings?: boolean } = {},
) {
  const { bind, retranslate } = labels(host.translate);
  let reads: Reads = { shows: desktop.showsPermissions };
  let busy: PermissionId | undefined;

  type Built = { id: PermissionId; root: HTMLElement; state: HTMLElement; buttons: Partial<Record<PermissionAction, HTMLButtonElement>> };
  const rows: Built[] = [];
  /** The section of each group, which folds as every section of Settings does (`settings.ts`), and the line that says what it holds. */
  const groups = new Map<PermissionGroup, { root: HTMLElement; summary: HTMLElement }>();

  function build(id: PermissionId): Built {
    const state = permissionState({ attributes: { "data-permission-state": id } });
    const buttons: Built["buttons"] = {};
    const wanted: PermissionAction[] = id === "microphone" || id === "systemAudio" || id === "screenRecording" || id === "accessibility" || id === "notifications" ? ["allow", "settings"]
      : id === "remoteAccess" || id === "screenSharing" ? ["setup"] : ["settings"];
    for (const action of wanted) {
      const { glyph, words } = actionWords[action];
      const button = actionButton({ icon: glyph, label: bind(h("span"), words), class: "permission-row-action", attributes: { "data-permission-action": `${id}:${action}`, hidden: true } });
      button.addEventListener("click", () => void run(id, action));
      buttons[action] = button;
    }
    const title = h("p", { class: "settings-title" }, icon(glyphs[id]), bind(h("span"), titles[id]),
      id === "accessibility" ? infoTip({ textKey: "accessibilityHelpEnable" }) : undefined);
    const text = h("div", { class: "settings-text" }, title, bind(h("p", { class: "settings-switch-description" }), whys[id]));
    const end = h("div", { class: "permission-row-end" }, state, ...Object.values(buttons));
    const root = h("div", { class: "settings-row permission-row", "data-permission-row": id, hidden: true }, text, end);
    return { id, root, state, buttons };
  }

  for (const group of ["meetings", "activity", "devices", "general"] as const) {
    const ids = permissionIds.filter(id => groupOf[id] === group && (!host.remote || id === "accessibility") && (!options.only || options.only.includes(id)));
    if (!ids.length) continue;
    const built = ids.map(build);
    rows.push(...built);
    const roots = built.map(row => row.root);
    if (options.headings === false) {
      column.append(...roots);
      continue;
    }
    const summary = h("p");
    const root = h("section", { class: "settings-section", "data-permission-group": group, hidden: true },
      h("div", { class: "settings-section-head" }, h("h2", {}, bind(h("span"), groupTitles[group])), summary),
      h("div", { class: "collapse", id: `settings-permissions-${group}`, inert: true }, h("div", {}, ...roots)));
    groups.set(group, { root, summary });
    column.append(root);
  }

  function current(): Reads {
    return { ...reads, accessibility: host.accessibility(), notificationMode: host.notificationMode() };
  }

  function render(): void {
    const now = current();
    const listed = new Map<PermissionGroup, string[]>();
    let pending: PermissionGroup | undefined;
    for (const row of rows) {
      const shown = describe(row.id, now);
      setHidden(row.root, !shown.visible);
      const group = groupOf[row.id];
      if (shown.visible) listed.set(group, [...listed.get(group) ?? [], host.translate(titles[row.id])]);
      // The permission that lights the dot of the tab lights its section too.
      if (row.id === "accessibility" && shown.state?.kind === "missing") pending = group;
      setHidden(row.state, !shown.state);
      if (shown.state) setPermissionState(row.state, shown.state.kind, host.translate(shown.state.words));
      for (const [action, button] of Object.entries(row.buttons) as [PermissionAction, HTMLButtonElement][]) {
        setHidden(button, shown.action !== action);
        button.disabled = busy !== undefined || (row.id === "accessibility" && host.accessibilityOpening());
      }
    }
    // A group with no row is not shown.
    for (const [group, { root, summary }] of groups) {
      setHidden(root, !listed.has(group));
      summary.toggleAttribute("data-pending", group === pending);
      setText(summary, group === pending ? host.translate("accessibilityPending") : (listed.get(group) ?? []).join(", "));
    }
  }

  /** Reads what macOS lets an app read without asking. It never opens a prompt. */
  async function refresh(): Promise<void> {
    if (!desktop.showsPermissions) return;
    const next: Reads = { shows: true, systemAudioAsked: wasExplained("systemAudio") };
    if (!host.remote) {
      const [meetings, mirror, notifications, devices, screen] = await Promise.allSettled([
        desktop.getMeetingsState(), desktop.getAppMirrorStatus(), desktop.getNotificationPermission(), desktop.getDevices(), desktop.getScreenSharing(),
      ]);
      if (meetings.status === "fulfilled") next.meetings = meetings.value;
      if (mirror.status === "fulfilled") next.mirror = mirror.value;
      if (notifications.status === "fulfilled") next.notifications = notifications.value;
      if (devices.status === "fulfilled") {
        next.remoteLogin = devices.value.thisDevice.remoteAccess.remoteLogin;
        next.remoteUserAllowed = devices.value.thisDevice.remoteAccess.userAllowed;
      }
      if (screen.status === "fulfilled") next.screen = screen.value;
    }
    reads = next;
    render();
  }

  async function run(id: PermissionId, action: PermissionAction): Promise<void> {
    if (busy) return;
    busy = id;
    render();
    try {
      await act(id, action);
    } catch (error) {
      host.fail(host.errorMessage(error, "permissionFailed"));
    } finally {
      busy = undefined;
      await refresh();
    }
  }

  /**
   * What one button does. The row already says what the permission is for, so Allow lets macOS ask at once: a window
   * that repeated the row would only stand between the press and the answer. Places without such a row (the strip of
   * Meetings, a tool that needs it) still explain first with `askKnown`.
   */
  async function act(id: PermissionId, action: PermissionAction): Promise<void> {
    if (action === "setup") return host.openRoute("devices:access");
    switch (id) {
      case "microphone":
        if (action === "settings") return desktop.openMeetingPrivacySettings("microphone");
        await desktop.askMeetingMicrophone();
        return;
      case "systemAudio":
        if (action === "settings") return desktop.openMeetingAudioSettings();
        // Remembered before the ask: the row then says it was asked, and a recording does not explain it again.
        rememberExplained("systemAudio");
        return desktop.askMeetingSystemAudio();
      case "screenRecording":
        // The mirror helper asks for the screen the same way the recording does; where it cannot, the pane is the way.
        if (reads.mirror?.supported) await desktop.requestAppMirrorAccess("screenRecording");
        else await desktop.openMeetingPrivacySettings("screenRecording");
        return;
      case "accessibility":
        return host.openAccessibility();
      case "localNetwork":
        return desktop.openLocalNetworkSettings();
      case "files":
        return desktop.openFullDiskAccess();
      case "notifications":
        if (action === "settings") return desktop.openNotificationSettings();
        return desktop.requestNotificationPermission();
      case "remoteAccess":
      case "screenSharing":
        return;
    }
  }

  return {
    render,
    refresh,
    /** The button of a row for one action, which a window of another device blocks. */
    button: (id: PermissionId, action: PermissionAction): HTMLButtonElement | undefined => rows.find(row => row.id === id)?.buttons[action],
    /** The words of the rows follow the language. */
    retranslate(): void {
      retranslate();
      render();
    },
  };
}
