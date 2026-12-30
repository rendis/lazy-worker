import { type RemoteDevice, desktop, type DevicesOverview } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { fill, h } from "../ui/dom";
import { actionButton, infoTip } from "../ui/ui";
import type { DevicesContext } from "./device-context";
import { type Item, type Row } from "./device-context";

/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type LeavingApi = {
  leavingRow: (item: Item) => Row<Item>;
  forgetRemote: (device: RemoteDevice) => Promise<void>;
  /** What the question before Forget says goes away. `mutual` is a device that also controls this one. */
  forgetDetail: (device: RemoteDevice, mutual: boolean) => Message;
  /** The two ways out of a device that took this one off its list: pair again, or forget it. */
  deniedActions: (device: RemoteDevice, mutual: () => boolean) => HTMLElement;
};

export function mountDeviceLeaving(ctx: DevicesContext): LeavingApi {
  const { persist, host, t, iconButton, confirmAsk, kindTile, oneLine } = ctx;


  async function forgetRemote(device: RemoteDevice): Promise<void> {
    ctx.confirming = undefined;
    try {
      const { removeOnDevice, pending } = await desktop.forgetDevice(device.id);
      const { [device.id]: _forgotten, ...rest } = ctx.recentApps;
      ctx.recentApps = rest;
      persist();
      // A device that answered took the key out itself. One out of reach is asked when it is back. An
      // older version does not know the request, so the person removes the key there.
      if (removeOnDevice) host.notify("forgetRemoveThere");
      else if (pending) host.notify("forgetPending");
    } catch (error) {
      host.fail(error);
    }
    await ctx.refresh();
  }

  // Forgetting ends both ways, so a device that also controls this one is said to stop.
  function forgetDetail(device: RemoteDevice, mutual: boolean): Message {
    return device.refusal === "denied" ? mutual ? "forgetConfirmDeniedMutualDetail" : "forgetConfirmDeniedDetail"
      : device.online === true ? mutual ? "forgetConfirmMutualDetail" : "forgetConfirmDetail"
      : mutual ? "forgetConfirmOfflineMutualDetail" : "forgetConfirmOfflineDetail";
  }

  function deniedActions(device: RemoteDevice, mutual: () => boolean): HTMLElement {
    const again = actionButton({ icon: "link", label: t("devicePairAgain"), onClick: () => ctx.openConnect(again, "control") });
    const forget = iconButton(t("forgetAccept"), "user-minus", "outlined");
    forget.button.addEventListener("click", () => {
      const denied: RemoteDevice = { ...device, refusal: "denied" };
      confirmAsk(fill(t("forgetConfirm"), { name: device.name }), t("forgetAccept"), () => void forgetRemote(device), () => {},
        { icon: "user-minus", detail: t(forgetDetail(denied, mutual())) }).open(forget.button);
    });
    return h("span", { class: "device-end denied-actions" }, again, forget.root);
  }

  /**
   * A device forgotten while out of reach. It cannot be opened or used: it only says that its access
   * goes when it is back online, and offers to bring it back or to stop asking.
   */
  function leavingRow(item: Item): Row<Item> {
    const entry = item.data as DevicesOverview["leaving"][number];
    const state = h("span", { class: "device-state device-pending" }, t("leavingState"));
    // When the access goes on both, and what to do to stop waiting.
    const info = infoTip({ text: t("leavingTip") });
    const undo = iconButton(t("leavingUndo"), "rotate-ccw", "outlined");
    const drop = iconButton(t("leavingDrop"), "user-minus");
    const asks = `drop:${entry.id}`;
    const dropAsk = confirmAsk(t("leavingDropConfirm"), t("leavingDrop"), () => void dropLeaving(entry), () => {
      if (ctx.confirming !== asks) return;
      ctx.confirming = undefined;
      ctx.render();
    }, { icon: "user-minus", detail: t("leavingDropDetail") });
    undo.button.addEventListener("click", () => void undoLeaving(entry));
    drop.button.addEventListener("click", () => {
      ctx.confirming = asks;
      dropAsk.open(drop.button);
      ctx.render();
    });
    const head = h("div", { class: "device-head" },
      kindTile(item.kind),
      h("span", { class: "device-name" }, oneLine(h("strong", {}, item.name)), h("span", { class: "device-sub" }, state, info)),
      h("span", { class: "device-card-end" }, undo.root, drop.root));
    const root = h("div", { class: "device", "data-leaving": "" }, head);
    return {
      root,
      update() {
        if (ctx.confirming !== asks) dropAsk.close();
      },
    };
  }

  async function undoLeaving(entry: DevicesOverview["leaving"][number]): Promise<void> {
    ctx.confirming = undefined;
    try {
      await desktop.undoForgetDevice(entry.id);
    } catch (error) {
      host.fail(error);
    }
    await ctx.refresh();
  }

  async function dropLeaving(entry: DevicesOverview["leaving"][number]): Promise<void> {
    ctx.confirming = undefined;
    try {
      await desktop.dropForgetDevice(entry.id);
      host.notify("forgetRemoveThere");
    } catch (error) {
      host.fail(error);
    }
    await ctx.refresh();
  }
  return { leavingRow, forgetRemote, forgetDetail, deniedActions };
}
