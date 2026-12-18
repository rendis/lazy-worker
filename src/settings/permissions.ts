import { desktop } from "../bridge/desktop";
import type { ActivityAccessibility } from "../bridge/desktop-types";
import type { Message } from "../i18n/messages";
import { h, icon, labels } from "../ui/dom";
import { setHidden } from "../ui/motion";
import { askKnown } from "../ui/permission";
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
export function mountPermissions(host: PermissionsHost, column: HTMLElement, presentation: HTMLElement) {
  const { bind, retranslate } = labels(host.translate);
  let reads: Reads = { shows: desktop.showsPermissions };
  let busy: PermissionId | undefined;

  type Built = { id: PermissionId; root: HTMLElement; state: HTMLElement; buttons: Partial<Record<PermissionAction, HTMLButtonElement>> };
  const rows: Built[] = [];
  const headings = new Map<PermissionGroup, HTMLElement>();

  function build(id: PermissionId): Built {
    const state = permissionState({ attributes: { "data-permission-state": id } });
    const buttons: Built["buttons"] = {};
    const wanted: PermissionAction[] = id === "microphone" || id === "screenRecording" || id === "accessibility" || id === "notifications" ? ["allow", "settings"]
      : id === "remoteAccess" || id === "screenSharing" ? ["setup"] : ["settings"];
    for (const action of wanted) {
      const { glyph, words } = actionWords[action];
      const button = actionButton({ icon: glyph, label: bind(h("span"), words), class: "permission-row-action", attributes: { "data-permission-action": `${id}:${action}`, hidden: true } });
      button.addEventListener("click", () => void run(id, action, button));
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
    const ids = permissionIds.filter(id => groupOf[id] === group && (!host.remote || id === "accessibility"));
    if (!ids.length) continue;
    const heading = bind(h("h2", { "data-permission-group": group, hidden: true }), groupTitles[group]);
    headings.set(group, heading);
    column.append(heading);
    for (const id of ids) {
      const row = build(id);
      rows.push(row);
      column.append(row.root);
      // The switch that hides Lazy Worker while sharing belongs to Accessibility, so it follows that row.
      if (id === "accessibility") column.append(presentation);
    }
  }

  function current(): Reads {
    return { ...reads, accessibility: host.accessibility(), notificationMode: host.notificationMode() };
  }

  function render(): void {
    const now = current();
    const visible = new Set<PermissionGroup>();
    for (const row of rows) {
      const shown = describe(row.id, now);
      setHidden(row.root, !shown.visible);
      if (shown.visible) visible.add(groupOf[row.id]);
      setHidden(row.state, !shown.state);
      if (shown.state) setPermissionState(row.state, shown.state.kind, host.translate(shown.state.words));
      for (const [action, button] of Object.entries(row.buttons) as [PermissionAction, HTMLButtonElement][]) {
        setHidden(button, shown.action !== action);
        button.disabled = busy !== undefined || (row.id === "accessibility" && host.accessibilityOpening());
      }
    }
    // The group of the switch stays while Accessibility is there, and a group with no row is not shown.
    for (const [group, heading] of headings) setHidden(heading, !visible.has(group));
  }

  /** Reads what macOS lets an app read without asking. It never opens a prompt. */
  async function refresh(): Promise<void> {
    if (!desktop.showsPermissions) return;
    const next: Reads = { shows: true };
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

  async function run(id: PermissionId, action: PermissionAction, from: HTMLElement): Promise<void> {
    if (busy) return;
    busy = id;
    render();
    try {
      await act(id, action, from);
    } catch (error) {
      host.fail(host.errorMessage(error, "permissionFailed"));
    } finally {
      busy = undefined;
      await refresh();
    }
  }

  /** What one button does. Each ask is explained first, and closing the explanation asks nothing. */
  async function act(id: PermissionId, action: PermissionAction, from: HTMLElement): Promise<void> {
    if (action === "setup") return host.openRoute("devices:access");
    switch (id) {
      case "microphone":
        if (action === "settings") return desktop.openMeetingPrivacySettings("microphone");
        if (await askKnown("microphone", host.translate, from)) await desktop.askMeetingMicrophone();
        return;
      case "systemAudio":
        return desktop.openMeetingAudioSettings();
      case "screenRecording":
        if (!(await askKnown("screenRecording", host.translate, from))) return;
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
        if (await askKnown("notifications", host.translate, from)) await desktop.requestNotificationPermission();
        return;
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
