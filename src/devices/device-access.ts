import { desktop } from "../bridge/desktop";
import guideImage13 from "../assets/guide/remote-login-13.png";
import { type Message } from "../i18n/messages";
import { setText, h } from "../ui/dom";
import { enterNode } from "../ui/motion";
import { mountWindow } from "../ui/windows";
import type { AppWindow } from "../ui/windows";
import type { DevicesContext } from "./device-context";
import { askKnown, askPermission } from "../ui/permission";

/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type AccessApi = {
  disableAccess: () => Promise<void>;
  enableAccess: (trigger: HTMLElement) => Promise<void>;
  openSharing: () => Promise<void>;
  enableScreen: (trigger: HTMLElement) => Promise<void>;
  disableScreen: () => Promise<void>;
  openScreenSettings: () => Promise<void>;
  syncGuide: () => void;
  guide: AppWindow;
  readLocalScreen: () => Promise<void>;
};

export function mountDeviceAccess(ctx: DevicesContext): AccessApi {
  const { t, host, allowButton } = ctx;


  const guideWindow = document.getElementById("remote-guide-window")!;
  const guideTitle = document.getElementById("remote-guide-title")!;
  const guideBody = document.getElementById("remote-guide-body")!;
  const guideClose = document.getElementById("remote-guide-close") as HTMLButtonElement;
  const guideOpen = document.getElementById("remote-guide-open") as HTMLButtonElement;
  /** Which service the guide window explains. */
  let guideKind: "login" | "screen" = "login";

  let guideSignature = "";
  /** True while the service of the guide still needs the user in Sharing. */
  function guideNeeded(): boolean {
    if (guideKind === "screen") return ctx.localScreen !== undefined && (!ctx.localScreen.on || ctx.localScreen.userAllowed === false);
    const access = ctx.overview?.thisDevice.remoteAccess;
    return access !== undefined && (access.remoteLogin === "off" || access.userAllowed === false);
  }

  /** Keeps an open guide true to the state, and closes it when the service is ready. */
  function syncGuide(): void {
    if (!guide.isOpen()) return;
    if (guideNeeded()) renderGuide();
    else guide.close(false);
  }

  /** The steps for the user to do in Sharing, when Lazy Worker could not turn a service on by itself. */
  function renderGuide(): void {
    let steps: Message[];
    let picture = false;
    let title: Message = "remoteGuideTitle";
    if (guideKind === "screen") {
      if (!ctx.localScreen) return;
      title = "screenGuideTitle";
      steps = ["screenGuideOpen"];
      if (!ctx.localScreen.on) steps.push("screenGuideSwitch");
      steps.push("screenGuideUser");
    } else {
      const access = ctx.overview?.thisDevice.remoteAccess;
      if (!access) return;
      const off = access.remoteLogin === "off";
      picture = off && access.macosMajor !== null && access.macosMajor >= 13;
      steps = ["remoteGuideOpen"];
      if (off) steps.push(access.macosMajor !== null && access.macosMajor <= 12 ? "remoteGuideTick" : "remoteGuideSwitch");
      steps.push("remoteGuideUser");
    }
    setText(guideTitle, t(title));
    const signature = JSON.stringify([host.language(), guideKind, steps, picture]);
    if (signature === guideSignature) return;
    guideSignature = signature;
    guideBody.replaceChildren(h("div", {},
      h("ol", { class: "guide-steps" }, ...steps.map(step => h("li", {}, t(step)))),
      picture && h("img", {
        class: "guide-image", src: guideImage13, alt: t("remoteGuideImageAlt"), width: "470", height: "406",
      })));
    if (guideBody.firstElementChild && guide.isOpen()) enterNode(guideBody.firstElementChild as HTMLElement);
  }

  const guide = mountWindow(guideWindow, guideClose);
  function openGuide(trigger: HTMLElement | undefined, kind: "login" | "screen" = "login"): void {
    guideKind = kind;
    renderGuide();
    guide.open(trigger, guideOpen);
  }
  guideOpen.addEventListener("click", () => { void (guideKind === "screen" ? openScreenSettings() : openSharing()); });

  async function openSharing(): Promise<void> {
    try {
      await desktop.openSharingSettings();
    } catch (error) {
      host.fail(error);
    }
  }

  /** One administrator prompt does it all. When the system does not let it finish, the guide shows what to do by hand. */
  async function enableAccess(trigger: HTMLElement): Promise<void> {
    if (ctx.enabling) return;
    const go = await askPermission({
      from: trigger, glyph: "shield-check", title: t("permRemoteTitle"), why: t("permRemoteWhy"), next: t("permAdminNext"), action: t("permissionRequest"),
    });
    if (!go) return;
    ctx.enabling = true;
    ctx.render();
    let guide = false;
    try {
      await desktop.enableRemoteAccess();
    } catch (error) {
      if (error === "remoteLoginStillOff" || error === "userStillNotAllowed") guide = true;
      // A cancelled prompt is the user's own choice, so it shows nothing.
      else if (error !== "adminCanceled") host.fail(error);
    }
    ctx.enabling = false;
    await ctx.refresh();
    if (guide) openGuide(trigger);
    // The person came here from Allow control: the pairing window opens now that remote access is on.
    else if (ctx.pairAfterAccess && !ctx.accessMissing()) {
      ctx.pairAfterAccess = false;
      // Access opened the detail pane, so focus returns there when the pairing window closes.
      ctx.openPairWindow(ctx.detailHost.querySelector("button") ?? allowButton);
    }
  }

  async function openScreenSettings(): Promise<void> {
    try {
      await desktop.openScreenSharingSettings();
    } catch (error) {
      host.fail(error);
    }
  }

  async function readLocalScreen(): Promise<void> {
    try {
      ctx.localScreen = await desktop.getScreenSharing();
    } catch {
      // The row keeps its last answer, or says nothing before the first one.
    }
    ctx.render();
  }

  /** One administrator prompt turns it on. When the system wants the switch in Settings, the guide shows what to do by hand. */
  async function enableScreen(trigger: HTMLElement): Promise<void> {
    if (ctx.enablingScreen) return;
    if (!(await askKnown("screenSharing", t, trigger))) return;
    ctx.enablingScreen = true;
    ctx.render();
    let guide = false;
    try {
      ctx.localScreen = await desktop.enableScreenSharing();
    } catch (error) {
      if (error === "screenStillOff" || error === "userStillNotAllowed") guide = true;
      // A cancelled prompt is the user's own choice, so it shows nothing.
      else if (error !== "adminCanceled") host.fail(error);
    }
    ctx.enablingScreen = false;
    // A Screen Sharing that is on now, with a user who may log in, offers the next step in its row.
    ctx.offerScreen = ctx.localScreen?.on === true && ctx.localScreen.userAllowed !== false;
    await readLocalScreen();
    if (guide) openGuide(trigger, "screen");
  }

  async function disableScreen(): Promise<void> {
    try {
      ctx.localScreen = await desktop.disableScreenSharing();
    } catch (error) {
      host.fail(error);
    }
    ctx.offerScreen = false;
    ctx.render();
  }

  async function disableAccess(): Promise<void> {
    ctx.confirming = undefined;
    try {
      await desktop.disableRemoteAccess();
    } catch (error) {
      if (error !== "adminCanceled") host.fail(error);
    }
    await ctx.refresh();
  }
  return { disableAccess, enableAccess, openSharing, enableScreen, disableScreen, openScreenSettings, syncGuide, guide, readLocalScreen };
}
