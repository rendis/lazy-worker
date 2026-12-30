import { desktop, type MailboxWith } from "../bridge/desktop";
import { unfold } from "../ui/dom";
import { spotlight } from "../ui/motion";
import type { GuideStep } from "./guide";
import { tools, type ToolId } from "./modules";

export type RouterHost = {
  remote: boolean;
  openView(id: ToolId): void;
  openMailbox(conversation: MailboxWith, name: string, online: boolean | null): void;
  showDevicesAccess(): void;
  showDevice(id: string): void;
  /** Opens the page of a device on what it may do here, lit at Files or Terminal when given. */
  showPermissions(peer: string, focus?: "files" | "shell"): void;
  showMeetingsDownloads(): void;
  showMeetingsSummaries(): void;
  showMeetingsPrivacy(): void;
  showMeetingsModels(role: "format" | "summary" | "slides"): void;
  selectSettings(tab: "general" | "notifications" | "permissions" | "about"): void;
  /** Opens Help, at an article when given. */
  openHelp(id?: string): void;
  openReport(): void;
};

/** Opens notification routes, sidebar places, and guide steps from the outside in. */
export function createRouter(host: RouterHost) {
  /** Opens a view by the name of its section in the page: a tool's view, or a place of the sidebar. */
  function openPlace(view: string): void {
    if (tools.some(tool => tool.id === view)) host.openView(view as ToolId);
    else document.querySelector<HTMLButtonElement>(`.sidebar [data-view="${view}"]`)?.click();
  }

  /** Waits for view transitions / async device lists, scrolls the match into view, and spotlights it. */
  function revealAndSpotlight(find: () => HTMLElement | null, delay = 360, attempts = 8): void {
    const check = (left: number): void => {
      const target = find();
      if (target && !target.closest("[hidden]")) {
        spotlight(target);
        return;
      }
      if (left > 1) window.setTimeout(() => check(left - 1), 160);
    };
    window.setTimeout(() => check(attempts), delay);
  }

  /** Opens a place of the panel that a notification or Quick launcher names. Only known routes pass. */
  function openRoute(route: string): void {
    // Deep-link routes from Quick launcher ("Open in app"): navigate to exact view + tab and spotlight the item.
    const toolMatch = /^tool:([a-z-]+)$/.exec(route);
    if (toolMatch && !host.remote) {
      const id = toolMatch[1];
      if (id === "quick-start") {
        document.querySelector<HTMLButtonElement>('.sidebar [data-view="tools"]')?.click();
        revealAndSpotlight(() =>
          document.querySelector<HTMLElement>('[data-module-view="tools"] .home-tools')
          ?? document.querySelector<HTMLElement>('[data-module-view="tools"]'));
        return;
      }
      if (id === "caffeinate" || id === "activity") {
        host.openView(id);
        revealAndSpotlight(() => document.querySelector<HTMLElement>(`[data-tool-card="${id}"]`));
        return;
      }
      if (id === "proxy") {
        host.openView("proxy");
        window.setTimeout(() => {
          document.querySelector<HTMLButtonElement>('[data-module-view="proxy"] [data-tab="server"]')?.click();
          revealAndSpotlight(() =>
            document.getElementById("proxy-passthrough-card")
            ?? document.querySelector<HTMLElement>("#proxy-server-cards .tool-row"), 180);
        }, 280);
        return;
      }
      if (id === "meetings") {
        host.openView("meetings");
        revealAndSpotlight(() =>
          document.querySelector<HTMLElement>('[data-module-view="meetings"] .tool-pills')
          ?? document.querySelector<HTMLElement>('[data-module-view="meetings"] .view-header'));
        return;
      }
      if (id === "whiteboard") {
        document.querySelector<HTMLButtonElement>('.sidebar [data-view="whiteboard"]')?.click();
        revealAndSpotlight(() =>
          document.querySelector<HTMLElement>('[data-module-view="whiteboard"] .wb-toolbar-extra'));
        return;
      }
    }

    const aiEnforceMatch = /^proxy:enforce:([A-Za-z0-9._-]+)$/.exec(route);
    if (aiEnforceMatch && !host.remote) {
      const appId = aiEnforceMatch[1];
      host.openView("proxy");
      window.setTimeout(() => {
        document.querySelector<HTMLButtonElement>('[data-module-view="proxy"] [data-tab="client"]')?.click();
        revealAndSpotlight(() => {
          const escaped = CSS.escape(appId);
          const chip = document.querySelector<HTMLElement>(`#proxy-apps [data-enforce-chip="${escaped}"]`);
          if (chip && !chip.closest("[hidden]")) return chip;
          const hit = document.querySelector<HTMLElement>(`#proxy-apps .tool-row [data-app="${escaped}"]`);
          return hit?.closest<HTMLElement>(".tool-row") ?? null;
        }, 220);
      }, 280);
      return;
    }

    const aiMatch = /^ai:([A-Za-z0-9._-]+)$/.exec(route);
    if (aiMatch && !host.remote) {
      const appId = aiMatch[1];
      host.openView("proxy");
      window.setTimeout(() => {
        document.querySelector<HTMLButtonElement>('[data-module-view="proxy"] [data-tab="client"]')?.click();
        window.setTimeout(() => {
          const escaped = CSS.escape(appId);
          const rowHit = document.querySelector<HTMLElement>(`#proxy-apps .tool-row [data-app="${escaped}"]`);
          const card = rowHit?.closest<HTMLElement>(".proxy-provider-card");
          revealAndSpotlight(() => {
            const hit = document.querySelector<HTMLElement>(`#proxy-apps .tool-row [data-app="${escaped}"]`);
            return hit?.closest<HTMLElement>(".tool-row") ?? card ?? null;
          }, 220);
        }, 120);
      }, 280);
      return;
    }

    const providerMatch = /^provider:([A-Za-z0-9._-]+)$/.exec(route);
    if (providerMatch && !host.remote) {
      const providerId = providerMatch[1];
      host.openView("proxy");
      window.setTimeout(() => {
        document.querySelector<HTMLButtonElement>('[data-module-view="proxy"] [data-tab="providers"]')?.click();
        revealAndSpotlight(() => {
          const hit = document.querySelector<HTMLElement>(`#proxy-provider-rows [data-provider="${CSS.escape(providerId)}"]`);
          return hit?.closest<HTMLElement>(".tool-row, .proxy-card, .card") ?? hit;
        }, 180);
      }, 280);
      return;
    }

    const localActionMatch = /^action:local:([A-Za-z0-9._-]+)$/.exec(route);
    if (localActionMatch && !host.remote) {
      const actionId = localActionMatch[1];
      document.querySelector<HTMLButtonElement>('.sidebar [data-view="devices"]')?.click();
      host.showDevice("this");
      window.setTimeout(() => {
        document.querySelector<HTMLButtonElement>('.device-pane[data-open] [data-tab="actions"]')?.click();
        revealAndSpotlight(() =>
          document.querySelector<HTMLElement>(`.device-pane[data-open] [data-action-id="${CSS.escape(actionId)}"]`), 180);
      }, 280);
      return;
    }

    const remoteAppMatch = /^remote-app:([^:]+):([^:]+)$/.exec(route);
    if (remoteAppMatch && !host.remote) {
      const [, deviceId, bundleId] = remoteAppMatch;
      document.querySelector<HTMLButtonElement>('.sidebar [data-view="devices"]')?.click();
      host.showDevice(deviceId);
      window.setTimeout(() => {
        document.querySelector<HTMLButtonElement>('.device-pane[data-open] [data-tab="apps"]')?.click();
        revealAndSpotlight(() =>
          document.querySelector<HTMLElement>(`.device-pane[data-open] [data-bundle-id="${CSS.escape(bundleId)}"]`), 200, 12);
      }, 280);
      return;
    }

    const remoteActionMatch = /^remote-action:([^:]+):([^:]+)$/.exec(route);
    if (remoteActionMatch && !host.remote) {
      const [, deviceId, actionId] = remoteActionMatch;
      document.querySelector<HTMLButtonElement>('.sidebar [data-view="devices"]')?.click();
      host.showDevice(deviceId);
      window.setTimeout(() => {
        document.querySelector<HTMLButtonElement>('.device-pane[data-open] [data-tab="actions"]')?.click();
        revealAndSpotlight(() =>
          document.querySelector<HTMLElement>(`.device-pane[data-open] [data-action-id="${CSS.escape(actionId)}"]`), 200, 12);
      }, 280);
      return;
    }

    const deviceMatch = /^device:([A-Za-z0-9._-]+)$/.exec(route);
    if (deviceMatch && !host.remote) {
      const deviceId = deviceMatch[1];
      document.querySelector<HTMLButtonElement>('.sidebar [data-view="devices"]')?.click();
      host.showDevice(deviceId);
      revealAndSpotlight(() =>
        document.querySelector<HTMLElement>(".device-pane[data-open] .device-head")
        ?? document.querySelector<HTMLElement>(".device-pane[data-open]"));
      return;
    }

    // `permissions:<id>:<files|shell>` opens what a device that controls this one may do here, at that permission.
    const permissionsMatch = /^permissions:([A-Za-z0-9._-]+)(?::(files|shell))?$/.exec(route);
    if (permissionsMatch && !host.remote) {
      document.querySelector<HTMLButtonElement>('.sidebar [data-view="devices"]')?.click();
      host.showPermissions(permissionsMatch[1], permissionsMatch[2] as "files" | "shell" | undefined);
      return;
    }

    // `mailbox:device:<id>` and `mailbox:peer:<id>` open the one conversation with that device in Devices.
    const box = /^mailbox:(?:device|peer):([0-9a-f]{32})$/.exec(route);
    if (box && !host.remote) {
      document.querySelector<HTMLButtonElement>('.sidebar [data-view="devices"]')?.click();
      void desktop.getDevices().then(overview => {
        const id = box[1];
        const device = overview.devices.find(entry => entry.id === id);
        const peer = overview.thisDevice.controllers.find(entry => entry.id === id);
        const named = device ?? peer;
        if (named) host.openMailbox({ id, device: device !== undefined, peer: peer?.permissions.mailbox === true }, named.name, device ? device.online === true : null);
      }).catch(() => {});
      return;
    }
    // `help` opens Help where the person left it; `help:<id>` opens that article (Quick launcher finds articles by title).
    const helpMatch = /^help(?::([a-z-]+))?$/.exec(route);
    if (helpMatch) {
      host.openHelp(helpMatch[1]);
      return;
    }
    // `report` opens the window that reports a problem or an idea, over the view that is open.
    if (route === "report" && !host.remote) {
      host.openReport();
      return;
    }
    // `launcher` opens the global floating quick launcher directly.
    if (route === "launcher" && !host.remote) {
      void desktop.openLauncher().catch(() => {});
      return;
    }
    // `devices:access` opens this device on Access, where remote access is turned on or protected.
    if (route === "devices:access" && !host.remote) {
      document.querySelector<HTMLButtonElement>('.sidebar [data-view="devices"]')?.click();
      host.showDevicesAccess();
      return;
    }
    // `meetings:downloads` opens Meetings on its table of jobs, where the downloads run and can be paused or canceled.
    if (route === "meetings:downloads" && !host.remote) {
      host.openView("meetings");
      window.setTimeout(() => host.showMeetingsDownloads(), 320);
      return;
    }
    // `meetings:summaries` opens the settings of Meetings on the summaries: who writes them and what happens when a plan has little left.
    if (route === "meetings:summaries" && !host.remote) {
      host.openView("meetings");
      window.setTimeout(() => host.showMeetingsSummaries(), 320);
      return;
    }
    // `meetings:privacy` opens the settings of Meetings on who can open them.
    if (route === "meetings:privacy" && !host.remote) {
      host.openView("meetings");
      window.setTimeout(() => host.showMeetingsPrivacy(), 320);
      return;
    }
    // `meetings:models-<job>` opens the AI models page on that job, where its model is chosen.
    const models = /^meetings:models-(format|summary|slides)$/.exec(route);
    if (models && !host.remote) {
      host.openView("meetings");
      window.setTimeout(() => host.showMeetingsModels(models[1] as "format" | "summary" | "slides"), 320);
      return;
    }
    // `settings:permissions` opens Settings on Permissions and privacy, where every macOS permission is listed.
    if (route === "settings:permissions" && !host.remote) {
      host.selectSettings("permissions");
      document.querySelector<HTMLButtonElement>('.sidebar [data-view="settings"]')?.click();
      return;
    }
    if (!/^[a-z]+$/.test(route)) return;
    // Only an update sends people to Settings, and its section is under About.
    if (route === "settings") host.selectSettings("about");
    // A notification of Meetings leads to its library, where Grabar is, also from its settings.
    document.querySelector<HTMLButtonElement>(`.sidebar [data-view="${route}"]`)?.click();
    // The update lights its row once the view and the tab are in, so the eye finds Restart to update.
    if (route === "settings") {
      window.setTimeout(() => {
        const row = document.getElementById("settings-update-restart")!.closest<HTMLElement>(".settings-row")!;
        unfold(row);
        spotlight(row);
      }, 420);
    }
  }

  /** Opens the place of a step of the guide, presses what leads further in, and lights what the step names. */
  function followGuide(step: Omit<GuideStep, "text">): void {
    if (step.route) return openRoute(step.route);
    openPlace(step.view);
    window.setTimeout(() => {
      if (step.press) document.querySelector<HTMLElement>(step.press)?.click();
      const target = step.spot;
      if (!target) return;
      const spots = document.querySelectorAll<HTMLElement>(target);
      window.setTimeout(() => {
        spots.forEach(unfold);
        spotlight(...spots);
      }, step.press ? 320 : 0);
    }, 420);
  }

  return { openPlace, openRoute, followGuide };
}
