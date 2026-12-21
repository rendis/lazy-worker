import { listen } from "@tauri-apps/api/event";
import type {
  CommandLine, CopiedLine, HubShare, HubShareList, LinkStreams, LostLaunch, PassThroughCheck, ProviderLogEntry,
  ProviderModelList, ProviderServer, ProviderServerState, ProviderStatus, ProviderTemplate, ProviderTest, ProxyApp,
  ProxyCopy, ProxyInstalls, ProxyLogEntry, ProxyNetwork, ProxyPeer, ProxySettings, SharedProviders,
} from "../desktop-types";
import * as preview from "../preview";
import { native, previewQuery } from "../preview/base";
import { call } from "./call";

export const aiBridge = {
  /** Calls `refresh` when a hub that controls this Mac tells it what it shares: when its link comes up, and on each change. */
  async onHubSharesChanged(refresh: () => void): Promise<void> {
    if (native) await listen("hub-shares-changed", refresh);
    else window.addEventListener("hub-shares-changed", refresh);
  },
  /** Calls `refresh` when a desktop AI app is automatically reopened or launched in the background. */
  async onProxyInstallsChanged(refresh: () => void): Promise<void> {
    if (native) await listen("proxy-installs-changed", refresh);
  },
  async saveProxyRole(role: ProxySettings["role"]): Promise<void> {
    if (native) return call("setProxyRole", { role });
    return preview.ai.saveProxyRole(role);
  },
  async saveProxyPort(port: number): Promise<void> {
    if (native) return call("setProxyPort", { port });
    return preview.ai.saveProxyPort(port);
  },
  async saveRemotePower(remotePower: boolean): Promise<void> {
    if (native) return call("setRemotePower", { allowed: remotePower });
    return preview.ai.saveRemotePower(remotePower);
  },
  async openProxyInstallPage(client: string): Promise<void> {
    if (native) return call("openProxyInstallPage", { client });
    return preview.ai.openProxyInstallPage();
  },
  async saveProxyApps(apps: ProxyApp[]): Promise<void> {
    if (native) return call("saveProxyApps", { apps });
    return preview.ai.saveProxyApps(apps);
  },
  async getProxyNetwork(): Promise<ProxyNetwork> {
    if (native) return call("getProxyNetwork");
    return preview.ai.getProxyNetwork();
  },
  async getProxyPeers(): Promise<ProxyPeer[]> {
    if (native) return call("getProxyPeers");
    return preview.ai.getProxyPeers();
  },
  async getProxyLog(): Promise<ProxyLogEntry[]> {
    if (native) return call("getProxyLog");
    return preview.ai.getProxyLog();
  },
  /**
   * Whether the network of the controlled device `id` inspects encrypted traffic: a TLS handshake through its Pass-through,
   * checked against the trust store of this Mac. Kept for the session; `again` runs it anew. A preview: `studio` is
   * verified, and `?inspected` makes its network sign with an authority of its own.
   */
  async checkPassThrough(id: string, again: boolean): Promise<PassThroughCheck> {
    if (native) return call("checkPassThrough", { device: id, again });
    return preview.ai.checkPassThrough(id);
  },
  /**
   * Saves what this Mac keeps back from the controlled device `id`. It shares the rest of what is on. Keeping
   * something back ends its connections at once.
   */
  async setHubShare(id: string, share: HubShare): Promise<void> {
    if (native) return call("setHubShare", { id, share });
    return preview.ai.setHubShare(id, share);
  },
  /**
   * What the hubs that control this Mac share with it. A preview: with `?hub-samples` the first controller shares its
   * Pass-through and two provider servers, and `?hub-off` turns its Pass-through off there.
   */
  async getHubShares(): Promise<HubShareList[]> {
    if (native) return call("getHubShares");
    return preview.ai.getHubShares();
  },
  /** The TLS check of the Pass-through that a hub shares with this Mac. The answer has the shape of `checkPassThrough`. */
  async checkHubPassThrough(hub: string, again: boolean): Promise<PassThroughCheck> {
    if (native) return call("checkHubPassThrough", { hub, again });
    return preview.ai.checkHubPassThrough(hub);
  },
  async detectProxyApps(): Promise<ProxyInstalls> {
    // A preview shows a running Claude App with `?app-running` (opened through its connection with `&app-routed`, or after
    // Close and reopen), and Codex Code installed with `?codex-code`.
    if (native) return call("detectProxyApps");
    const running = previewQuery.has("app-running") || preview.ai.reopened("claude-app");
    const routed = running && (previewQuery.has("app-routed") || previewQuery.has("app-managed") || preview.ai.reopened("claude-app"));
    const managed = routed;
    return {
      claudeCode: true, claudeApp: true, codexCode: previewQuery.has("codex-code"), codexApp: true,
      claudeAppRunning: running, codexAppRunning: false,
      claudeAppRouted: routed, codexAppRouted: false,
      claudeAppManaged: managed, codexAppManaged: false,
    };
  },
  /** Opens a proxy client. One that leaves through the Pass-through of a device needs Control there and that Pass-through on. */
  async launchProxyApp(id: string): Promise<void> {
    if (native) return call("launchProxyApp", { id });
    return preview.ai.launchProxyApp(id);
  },
  async getProviderTemplates(): Promise<ProviderTemplate[]> {
    return native ? call("getProviderTemplates") : preview.ai.previewTemplates;
  },
  /** On another device, the answer has the public fields only. */
  async getProviderServers(): Promise<ProviderServerState[]> {
    if (native) return call("getProviderServers");
    return preview.ai.getProviderServers();
  },
  async suggestProviderPort(): Promise<number | null> {
    if (native) return call("suggestProviderPort");
    return preview.ai.suggestProviderPort();
  },
  /** Answers the server as saved, with its id. It never carries a key. */
  async saveProviderServer(server: ProviderServer): Promise<ProviderServer> {
    if (native) return call("saveProviderServer", { server });
    return preview.ai.saveProviderServer(server);
  },
  /** Deletes the server with its key. */
  async deleteProviderServer(id: string): Promise<void> {
    if (native) return call("deleteProviderServer", { id });
    return preview.ai.deleteProviderServer(id);
  },
  /** Stores the key in the Keychain. No call ever answers a key. */
  async setProviderKey(id: string, key: string): Promise<void> {
    if (native) return call("setProviderKey", { id, key });
    return preview.ai.setProviderKey(id, key);
  },
  async hasProviderKey(id: string): Promise<boolean> {
    if (native) return call("hasProviderKey", { id });
    return preview.ai.hasProviderKey(id);
  },
  async deleteProviderKey(id: string): Promise<void> {
    if (native) return call("deleteProviderKey", { id });
    return preview.ai.deleteProviderKey(id);
  },
  /** With `key` when the user just typed one, else with the saved key. A preview fails with `?provider-test=<error>`. */
  async testProvider(server: ProviderServer, key: string | null): Promise<ProviderTest> {
    if (native) return call("testProvider", { server, key });
    return preview.ai.testProvider(server);
  },
  async setProviderActive(id: string, active: boolean): Promise<ProviderStatus[]> {
    if (native) return call("setProviderActive", { id, active });
    return preview.ai.setProviderActive(id, active);
  },
  async getProviderLog(): Promise<ProviderLogEntry[]> {
    if (native) return call("getProviderLog");
    return preview.ai.getProviderLog();
  },
  /**
   * Every provider server of the controlled device `id`, whether its Pass-through runs, and whether this Mac has Control there.
   * A preview: `studio` gave Control and has a Kimi server for both clients and a DeepSeek server for Claude Code only, and
   * `?providers-off` gives it none. Its Pass-through runs while its proxy tool runs. With `?route-samples`, `lab` has an
   * OpenRouter server and gave no Control, and `old` has a Kimi server.
   */
  async remoteSharedProviders(id: string): Promise<SharedProviders> {
    if (native) return call("remoteCall", { id, request: { command: "getSharedProviders" } });
    return preview.ai.remoteSharedProviders(id);
  },
  /**
   * Turns the gateway of a provider server of the controlled device `id` on or off. It needs Control there, and it may
   * wait for the person there, whose Keychain may ask first. A preview waits 5 s with `?remote-wait` and fails with
   * `?remote-power=<error>`.
   */
  async remoteSetProviderActive(id: string, server: string, active: boolean): Promise<void> {
    if (native) {
      await call("remoteCall", { id, request: { command: "setProviderActive", args: { id: server, active } } });
      return;
    }
    return preview.ai.remoteSetProviderActive(id, server, active);
  },
  /**
   * The full model list of a provider server of the controlled device `id`, as it lists them with its own key there. It
   * needs Control there and a server that is on. A preview fails with `?remote-models=<error>`.
   */
  async remoteListProviderModels(id: string, server: string): Promise<ProviderModelList> {
    if (native) return call("remoteCall", { id, request: { command: "listProviderModels", args: { id: server } } });
    return preview.ai.remoteListProviderModels(id, server);
  },
  /** The line that the route of a proxy client runs, with `•••` for a key and `<port>` for a port of each launch. */
  async previewProxyCommand(id: string): Promise<CommandLine> {
    if (native) return call("previewProxyCommand", { id });
    return preview.ai.previewProxyCommand(id);
  },
  /** Copies that line. The app writes the pasteboard itself: a line with a key goes there whole, marked concealed, and comes back masked. */
  async copyProxyCommand(id: string): Promise<CopiedLine> {
    if (native) return call("copyProxyCommand", { id });
    return preview.ai.copyProxyCommand(id);
  },
  /** A preview shows a desktop app whose port was taken with `?lost=port`, and a lost Terminal session with `?lost=key`. */
  async getLostLaunches(): Promise<LostLaunch[]> {
    if (native) return call("getLostLaunches");
    return preview.ai.getLostLaunches();
  },
  /** Quits a desktop app whose port was taken after a restart, and opens it again on a new one. */
  async reopenProxyApp(id: string): Promise<void> {
    if (native) return call("reopenProxyApp", { id });
    return preview.ai.reopenProxyApp(id);
  },
  /** A preview fills a link to near its limit with `?streams=near`, to its limit with `?streams=full`, and lists five devices with `?streams=many`. */
  async getLinkStreams(): Promise<LinkStreams> {
    if (native) return call("getLinkStreams");
    return preview.ai.getLinkStreams();
  },
  async getProxyCopies(): Promise<ProxyCopy[]> {
    if (native) return call("getProxyCopies");
    return preview.ai.getProxyCopies();
  },
  async revokeProxyCopy(id: string): Promise<void> {
    if (native) return call("revokeProxyCopy", { id });
    return preview.ai.revokeProxyCopy(id);
  },
  /** Opens a proxy client's Code form, or a command of the user's own, with the provider server of its route. */
  async launchWithProvider(id: string, model: string | null): Promise<void> {
    if (native) return call("launchWithProvider", { id, model });
    return preview.ai.launchWithProvider(id);
  },
};
