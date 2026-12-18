import type { ActivityAccessibility, AppMirrorStatus, MeetingsState, NotificationMode, NotificationPermission, ScreenSharing } from "../bridge/desktop-types";
import type { Message } from "../i18n/messages";
import type { PermissionStateKind } from "../ui/ui";

/** The permissions that Settings lists, in the order of their groups. */
export const permissionIds = [
  "microphone", "systemAudio", "screenRecording",
  "accessibility",
  "localNetwork", "remoteAccess", "screenSharing", "files",
  "notifications",
] as const;
export type PermissionId = (typeof permissionIds)[number];
export type PermissionGroup = "meetings" | "activity" | "devices" | "general";

/** What one row does: ask (after the explanation), open the place in System Settings, or lead to where the device is set up. */
export type PermissionAction = "allow" | "settings" | "setup";

/** What the app can read about the permissions without asking macOS anything. A read that is not here yet or failed is `undefined`. */
export type Reads = {
  meetings?: MeetingsState;
  mirror?: AppMirrorStatus;
  notifications?: NotificationPermission;
  remoteLogin?: "off" | "on";
  remoteUserAllowed?: boolean | null;
  screen?: ScreenSharing;
  accessibility?: ActivityAccessibility;
  /** Whether macOS already asked for system audio on this device (from its row, or the first recording that listened). */
  systemAudioAsked?: boolean;
  /** The mode of the notifications that the person chose. */
  notificationMode?: NotificationMode;
  /** Whether this window is on macOS, or the preview that shows its states. */
  shows: boolean;
};

export type Shown = {
  /** False when this device cannot use it at all, so the row is not there. */
  visible: boolean;
  /** `undefined` when the state cannot be read without asking macOS: the row then only explains. */
  state?: { kind: PermissionStateKind; words: Message };
  action?: PermissionAction;
};

export const groupOf: Record<PermissionId, PermissionGroup> = {
  microphone: "meetings", systemAudio: "meetings", screenRecording: "meetings",
  accessibility: "activity",
  localNetwork: "devices", remoteAccess: "devices", screenSharing: "devices", files: "devices",
  notifications: "general",
};

const allowed = { kind: "allowed", words: "permissionAllowed" } as const;
const missing = { kind: "missing", words: "permissionMissingState" } as const;
const idle = { kind: "idle", words: "permissionNotYet" } as const;
const asked = { kind: "idle", words: "permissionAsked" } as const;

/** Says what a row shows now. Pure: it only reads `reads`, so a row never asks macOS by being drawn. */
export function describe(id: PermissionId, reads: Reads): Shown {
  const meetingsOn = reads.meetings ? reads.meetings.supported : true;
  switch (id) {
    case "microphone": {
      const mic = reads.meetings?.microphone;
      if (!reads.shows || !meetingsOn) return { visible: false };
      return mic === undefined ? { visible: true }
        : mic === "allowed" ? { visible: true, state: allowed }
        : { visible: true, state: missing, action: mic === "notAsked" ? "allow" : "settings" };
    }
    case "systemAudio":
      // macOS reports nothing about this permission and asks when a capture first listens. Until then the row asks
      // (after its explanation); once asked, it says so and leads to the place, never claiming allowed or missing.
      return reads.systemAudioAsked
        ? { visible: reads.shows && meetingsOn, state: asked, action: "settings" }
        : { visible: reads.shows && meetingsOn, action: "allow" };
    case "screenRecording": {
      const on = reads.meetings?.screenRecording ?? reads.mirror?.screenRecording;
      if (!reads.shows || !(meetingsOn || reads.mirror?.supported)) return { visible: false };
      return on === undefined ? { visible: true } : on ? { visible: true, state: allowed } : { visible: true, state: missing, action: "allow" };
    }
    case "accessibility": {
      const state = reads.accessibility;
      if (!reads.shows || state === "unsupported") return { visible: false };
      return state === undefined ? { visible: true }
        : state === "granted" ? { visible: true, state: allowed }
        : { visible: true, state: missing, action: "allow" };
    }
    case "localNetwork":
      return { visible: reads.shows, action: "settings" };
    case "remoteAccess": {
      if (reads.remoteLogin === undefined) return { visible: reads.shows };
      const on = reads.remoteLogin === "on" && reads.remoteUserAllowed !== false;
      return { visible: reads.shows, state: on ? allowed : idle, action: on ? undefined : "setup" };
    }
    case "screenSharing": {
      if (!reads.screen) return { visible: reads.shows };
      const on = reads.screen.on && reads.screen.userAllowed !== false;
      return { visible: reads.shows, state: on ? allowed : idle, action: on ? undefined : "setup" };
    }
    case "files":
      return { visible: reads.shows, action: "settings" };
    case "notifications": {
      const state = reads.notifications;
      if (!reads.shows || state === "unknown") return { visible: reads.shows };
      if (state === undefined) return { visible: true };
      if (state === "authorized") return { visible: true, state: allowed };
      if (state === "denied") return { visible: true, state: missing, action: "settings" };
      return { visible: true, state: reads.notificationMode === "system" ? missing : idle, action: "allow" };
    }
  }
}
