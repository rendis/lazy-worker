import { type RemoteDevice, desktop, type DevicesOverview } from "../bridge/desktop";
import { h } from "../ui/dom";
import { only } from "../ui/motion";
import { infoTip } from "../ui/ui";
import type { DevicesContext } from "./device-context";
import { type Item, type Row } from "./device-context";

/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type LeavingApi = {
  leavingRow: (item: Item) => Row<Item>;
  forgetRemote: (device: RemoteDevice) => Promise<void>;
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
    const dropAsk = confirmAsk(t("leavingDropConfirm"), t("leavingDrop"), () => void dropLeaving(entry), () => {
      ctx.confirming = undefined;
      ctx.render();
      drop.button.focus();
    }, { icon: "user-minus", detail: t("leavingDropDetail") });
    const confirm = dropAsk.root;
    undo.button.addEventListener("click", () => void undoLeaving(entry));
    drop.button.addEventListener("click", () => {
      ctx.confirming = `drop:${entry.id}`;
      ctx.render();
      dropAsk.no.focus();
    });
    const head = h("div", { class: "device-head" },
      kindTile(item.kind),
      h("span", { class: "device-name" }, oneLine(h("strong", {}, item.name)), h("span", { class: "device-sub" }, state, info)),
      h("span", { class: "device-card-end" }, undo.root, drop.root), confirm);
    const root = h("div", { class: "device", "data-leaving": "" }, head);
    return {
      root,
      update() {
        const asking = ctx.confirming === `drop:${entry.id}`;
        const normal = [state, info, undo.root, drop.root];
        only([...normal, confirm], asking ? [confirm] : normal);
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
  return { leavingRow, forgetRemote };
}
