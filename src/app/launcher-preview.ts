// What the Quick launcher shows and does in the browser preview, where there is no app behind it.
import type { LauncherSnapshot } from "../bridge/desktop";
import { system } from "../bridge/system";
import type { Message } from "../i18n/messages";
import type { LauncherExec } from "./launcher-engine";

export function previewSnapshot(): LauncherSnapshot {
  return {
    look: "glass",
    refreshing: false,
    statuses: {
      caffeinate: { mode: "manual", supported: true, secondsLeft: null, elapsedSeconds: 940, error: null },
      activity: { mode: "off", supported: true, secondsLeft: null, elapsedSeconds: null, error: null },
      proxy: { mode: "off", supported: true, secondsLeft: null, elapsedSeconds: null, error: null },
      meetings: { mode: system.can.meetings ? "manual" : "off", supported: system.can.meetings, secondsLeft: null, elapsedSeconds: 300, error: null },
    },
    quickStart: {
      activity: true,
      caffeinate: true,
      proxy: false,
      canStartSelected: true,
      canStopSelected: true,
    },
    meetings: {
      supported: system.can.meetings,
      floatingHidden: false,
      vaultUnlocked: true,
    },
    proxyApps: [
      { id: "claude-app", name: "Claude App", icon: "sparkles", custom: false, quickStart: false, route: { kind: "devicePlan", device: "mac-mini" } },
      { id: "claude-code", name: "Claude Code", icon: "sparkles", custom: false, quickStart: true, route: { kind: "provider", server: "p-anthropic" } },
      { id: "codex-app", name: "Codex App", icon: "terminal", custom: false, quickStart: false, route: { kind: "plan" } },
      { id: "codex-code", name: "Codex Code", icon: "terminal", custom: false, quickStart: false, route: { kind: "plan" } },
    ],
    proxyInstalls: {
      claudeCode: true,
      claudeApp: true,
      codexCode: true,
      codexApp: true,
      claudeAppRunning: false,
      codexAppRunning: false,
      claudeAppRouted: false,
      codexAppRouted: false,
      claudeAppManaged: false,
      codexAppManaged: false,
    },
    providers: [
      { id: "p-anthropic", name: "Anthropic", template: "anthropic", icon: "claude", on: true, hasKey: true },
      { id: "p-openrouter", name: "OpenRouter", template: "openrouter", icon: "openrouter", on: false, hasKey: true },
    ],
    localActions: [
      { id: "a-docker", name: "Clean Docker", description: "Prune stopped containers" },
    ],
    devices: [
      {
        id: "mac-mini",
        name: "Mac Mini",
        kind: "desktop",
        online: true,
        pinnedApps: ["com.microsoft.teams2", "com.tinyspeck.slackmacgap"],
        loading: false,
        capabilities: ["applications", "useApplications", "actions", "screen", "passThrough", "providers"],
        shellActive: true,
        apps: [
          { bundleId: "com.microsoft.teams2", name: "Microsoft Teams", version: "24.1", open: true, badge: "3" },
          { bundleId: "com.tinyspeck.slackmacgap", name: "Slack", version: "4.38", open: true },
          { bundleId: "com.apple.Safari", name: "Safari", version: "18.0", open: false },
          { bundleId: "com.anthropic.claudefordesktop", name: "Claude", version: "1.2", open: false },
        ],
        actions: [{ id: "ra-staging", name: "Restart Staging", description: "Docker compose up -d" }],
        passThroughOn: true,
        remotePower: true,
        providers: [],
      },
      {
        id: "macbook-work",
        name: "MacBook Trabajo",
        kind: "laptop",
        online: true,
        pinnedApps: ["com.microsoft.teams2"],
        loading: false,
        capabilities: ["applications", "useApplications", "screen"],
        shellActive: false,
        apps: [
          { bundleId: "com.microsoft.teams2", name: "Microsoft Teams", version: "24.1", open: false },
          { bundleId: "com.linear", name: "Linear", version: "1.26", open: true },
          { bundleId: "dev.warp.Warp-Stable", name: "Warp", version: "0.2026", open: true, terminal: true },
        ],
        actions: [],
        remotePower: false,
        providers: [],
      },
    ],
    mirrors: [],
  };
}

/** Does what the action would do to the sample, and says it. */
export function executePreview(snapshot: LauncherSnapshot, exec: LauncherExec, t: (key: Message) => string): string {
  switch (exec.kind) {
    case "setTool": {
      const s = snapshot.statuses[exec.tool];
      s.mode = exec.active ? "manual" : "off";
      return `${exec.name}: ${exec.active ? t("manual") : t("off")}`;
    }
    case "startCaffeinateFor": {
      Object.assign(snapshot.statuses.caffeinate, { mode: "manual", secondsLeft: exec.seconds, elapsedSeconds: 0 });
      return `${exec.name}: ${t("manual")}`;
    }
    case "startSelected":
      snapshot.statuses.caffeinate.mode = "manual";
      snapshot.statuses.activity.mode = "manual";
      snapshot.quickStart.canStartSelected = false;
      snapshot.quickStart.canStopSelected = true;
      return t("launcherDone");
    case "startWhiteboardScreen":
    case "openWhiteboardBoard":
    case "newWhiteboardBoard":
      return t("launcherDone");
    case "stopSelected":
      snapshot.statuses.caffeinate.mode = "off";
      snapshot.statuses.activity.mode = "off";
      snapshot.quickStart.canStartSelected = true;
      snapshot.quickStart.canStopSelected = false;
      return t("launcherDone");
    case "setProvider": {
      const p = snapshot.providers.find(item => item.id === exec.id);
      if (p) p.on = exec.active;
      return `${exec.name}: ${exec.active ? t("manual") : t("off")}`;
    }
    case "setRemotePassThrough": {
      const d = snapshot.devices.find(item => item.id === exec.deviceId);
      if (d) d.passThroughOn = exec.active;
      return `${exec.deviceName}: ${exec.active ? t("manual") : t("off")}`;
    }
    case "copyAiCommand":
      return t("launcherCopied").replace("{name}", exec.name);
    case "useApp": {
      const device = snapshot.devices.find(item => item.id === exec.deviceId);
      if (!device?.shellActive && device?.apps.find(app => app.bundleId === exec.bundleId)?.terminal) throw "appMirrorNeedsShell";
      snapshot.mirrors.push({ deviceId: exec.deviceId, bundleId: exec.bundleId });
      return t("launcherOpeningOn").replace("{app}", exec.appName).replace("{device}", exec.deviceName);
    }
    case "endMirror":
      snapshot.mirrors = snapshot.mirrors.filter(m => !(m.deviceId === exec.deviceId && m.bundleId === exec.bundleId));
      return t("launcherClosedMirror").replace("{app}", exec.appName);
    case "openRemoteApp":
      return t("launcherOpeningOn").replace("{app}", exec.appName).replace("{device}", exec.deviceName);
    case "quitRemoteApp": {
      const dev = snapshot.devices.find(d => d.id === exec.deviceId);
      const app = dev?.apps.find(a => a.bundleId === exec.bundleId);
      if (app) app.open = false;
      return t("launcherQuitSent").replace("{app}", exec.appName);
    }
    case "launchAiApp":
      return t("launcherOpening").replace("{name}", exec.name);
    case "runAction":
      return t("launcherRunningAction").replace("{name}", exec.name);
    default:
      return t("launcherDone");
  }
}
