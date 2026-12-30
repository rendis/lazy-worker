import { type Controller, type RemoteDevice, desktop, type DevicesOverview } from "../bridge/desktop";
import { mailboxBlocked } from "./mailbox";
import { canControl, relationWords } from "../bridge/relation";
import { h, icon, fill, setText, setAttribute } from "../ui/dom";
import { reducedMotion, fadeText, hideNow, setHidden } from "../ui/motion";
import { moreMenu } from "../ui/menus";
import { setTip as markTip, textLink, tip, whileOpening } from "../ui/ui";
import type { DevicesContext } from "./device-context";
import { type Item, type Paired, type Row } from "./device-context";

/** The spinner of the Refresh button shows at least this long, so the check can be seen. */
const refreshShown = 500;
/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type CardsApi = {
  detailHost: HTMLDivElement;
  listHost: HTMLDivElement;
  selfList: { sync(items: readonly Item[]): void; };
  groupTitle: HTMLHeadingElement;
  groupCount: HTMLSpanElement;
  groupEmpty: HTMLParagraphElement;
  groupHost: HTMLDivElement;
  devices: { sync(items: readonly Item[]): void; };
};

export function mountDeviceCards(ctx: DevicesContext): CardsApi {
  const { checkReach, readSession, readTools, readApps, readActions, leavingRow, t, labelButton, iconButton, mailboxButton, host, forgetRemote, track, oneLine, kindTile, thisDeviceBody, remoteBody, peerBody, deviceSelect, disclosures, accessMissing, mailboxOf, unreadWith, mailboxWith, relation, elapsed, accessText, setTip, isOpen, setOpen, deviceList, list } = ctx;

  /** The devices whose Refresh button was pressed and has not finished. */
  const refreshing = new Set<string>();

  /** The Refresh button: checks the device now and reads its session, tools, applications, and actions again. */
  async function refreshDevice(device: RemoteDevice): Promise<void> {
    if (refreshing.has(device.id)) return;
    refreshing.add(device.id);
    ctx.render();
    const shown = new Promise(resolve => window.setTimeout(resolve, reducedMotion.matches ? 0 : refreshShown));
    const online = await checkReach(device.id);
    if (online !== false) {
      await Promise.all([
        readSession(device.id), readTools(device.id), readApps(device.id), readActions(device.id),
        // Asks the mailbox too, so a mailbox turned on there shows here at once.
        desktop.mailboxCheck({ device: device.id }).catch(() => {}),
      ]);
      void ctx.readMailboxes();
    }
    await shown;
    refreshing.delete(device.id);
    ctx.render();
  }

  /**
   * A device is two things: its card in the list, which selects it, and its pane in the detail pane, which holds its
   * header, its actions and its tabs. The pane is taken away with the row (`dispose`).
   */
  function deviceRow(item: Item): Row<Item> {
    if (item.leaving) return leavingRow(item);
    const name = h("strong", {}, item.name || t("thisDevice"));
    const paneName = h("h1", { tabindex: "-1" }, item.name || t("thisDevice"));
    // The state of a paired device, in the card and in its pane. A device that does not let this one in says why there, once.
    const state = h("span", { class: "device-state" });
    const paneState = h("span", { class: "device-state" });
    // Its Lazy Worker version: in the pane after the state, amber with Update while it is older than this device's. The
    // card only carries an amber dot, whose tip says which version it is.
    const versionText = h("span", { "aria-hidden": "true" });
    const versionName = h("span", { class: "visually-hidden" });
    const paneVersion = tip({ class: "device-version", attributes: { hidden: true } }, h("span", { "aria-hidden": "true" }, "·"), versionText, versionName);
    const updateWords = h("span");
    const updateLink = textLink({ label: [icon("refresh-cw"), updateWords], class: "device-version-update", attributes: { hidden: true } });
    updateLink.addEventListener("click", () => {
      if (latestRemote) ctx.updateDevice(latestRemote);
    });
    const olderDot = tip({ class: "device-older", attributes: { hidden: true, role: "img" } });
    // Open its Lazy Worker launches a separate window. Selecting the row stays here and opens the device details.
    const open = labelButton(t("openLazyWorker"), "square-arrow-out-up-right", "device-open");
    const refreshButton = iconButton(t("refreshDevice"), "refresh-cw", "outlined");
    // The mailbox is one of the actions of the header, beside Screen, Files and Terminal, named like them.
    const mailbox = mailboxButton();
    // What is new in the mailbox shows on the card as a count on the tile.
    const unread = tip({ class: "device-unread", attributes: { hidden: true } });
    const paired = item.self ? undefined : item.data as Paired;
    const remote = paired?.device;
    let latestRemote = remote;
    let latestPeer: Controller | undefined = paired?.peer;
    mailbox.button.setAttribute("aria-haspopup", "dialog");
    mailbox.button.addEventListener("click", () => {
      const entry = latestRemote ?? latestPeer;
      if (entry) host.openMailbox(mailboxWith(entry.id), entry.name, latestRemote ? latestRemote.online === true : null, mailbox.button);
    });
    // Check again and Forget are the one More menu of the device. Forget asks in its row what happens on the other device:
    // its access goes now, or when it is back online. A device that refuses this one offers Forget only, and Check again
    // stays on its card, because that is what its line tells the person to do.
    let locked = false;
    const more = moreMenu({
      label: t("deviceMore"),
      class: "outlined",
      fail: error => host.fail(error),
      choices: () => {
        const device = latestRemote;
        const peer = latestPeer;
        if (!device) {
          return peer ? [{
            glyph: "user-minus", label: t("forgetAccept"), danger: true, run: () => ctx.removeController(peer),
            question: fill(t("forgetConfirm"), { name: peer.name }), detail: t("forgetPeerDetail"),
          }] : [];
        }
        const forgetChoice = {
          glyph: "user-minus", label: t("forgetAccept"), danger: true, run: () => forgetRemote(device),
          question: fill(t("forgetConfirm"), { name: device.name }), detail: t(ctx.forgetDetail(device, peer !== undefined)),
        };
        return locked ? [forgetChoice] : [...(remoteContent?.choices() ?? []), { glyph: "refresh-cw", label: t("refreshDevice"), run: () => refreshDevice(device) }, forgetChoice];
      },
    });
    track(() => more.setLabel(t("deviceMore")));
    open.button.addEventListener("click", () => {
      if (remote) void whileOpening([{ ...open, opening: t("appsOpening") }], () => desktop.openRemoteWindow(remote.id)).catch(error => host.fail(error));
    });
    refreshButton.button.addEventListener("click", () => {
      if (remote) void refreshDevice(remote);
    });
    olderDot.addEventListener("click", () => head.querySelector<HTMLElement>(".device-toggle")?.click());
    const nameTip = oneLine(name);
    // The tip lies above the card's toggle, so a click on the name goes on to it.
    nameTip.addEventListener("click", () => head.querySelector<HTMLElement>(".device-toggle")?.click());
    // This device says in a second line whether others can reach it, and how many devices control it.
    const sub = h("span", { class: "device-sub" });
    const paneSub = h("span", { class: "device-sub" });
    if (!item.self) {
      sub.append(state, olderDot);
      paneSub.append(paneState, paneVersion, updateLink);
    }
    const cardEnd = h("span", { class: "device-card-end" }, !item.self && unread);
    const deniedEnd = remote && ctx.deniedActions(remote, () => latestPeer !== undefined);
    if (deniedEnd) {
      hideNow(deniedEnd, true);
      cardEnd.append(deniedEnd);
    }
    const head = h("div", { class: "device-head" },
      kindTile(item.kind),
      h("span", { class: "device-name" },
        nameTip,
        sub),
      cardEnd);
    // The actions of the selected device sit in the header of its pane. A device that refuses this Mac and has no
    // permissions here has no pane to select, so they move to its card.
    const selfContent = item.self ? thisDeviceBody() : undefined;
    const remoteContent = remote && remoteBody(remote);
    const peerContent = !remote && latestPeer ? peerBody(latestPeer.id) : undefined;
    const content = (selfContent ?? remoteContent ?? peerContent)!;
    const bar = h("div", { class: "device-actions" }, ...(remoteContent?.actions ?? []), mailbox.root, more.root);
    const paneHead = h("div", { class: "pane-head" }, kindTile(item.kind),
      h("div", { class: "pane-title" },
        item.self ? h("span", { class: "device-line" }, oneLine(paneName), h("span", { class: "device-badge" }, t("thisDevice"))) : oneLine(paneName),
        paneSub),
      remote && desktop.system.can.deviceWindows && open.root, !item.self && bar);
    const pane = h("section", { class: "device-pane", "data-kind": item.self ? "this" : "other" }, paneHead, content.root);
    const toggle = deviceSelect(item.id, head, name, pane);
    const root = h("div", { class: item.self ? "device device-self-row" : "device" }, head);
    let onCard: boolean | undefined;
    const place = (onTheCard: boolean): void => {
      if (onCard === onTheCard) return;
      onCard = onTheCard;
      if (onTheCard) cardEnd.append(refreshButton.root, more.root);
      else bar.append(more.root);
    };
    const paint = (node: HTMLElement, on: boolean, warning: boolean, text: string): void => {
      node.toggleAttribute("data-on", on);
      node.toggleAttribute("data-warning", warning);
      fadeText(node, text);
    };
    return {
      root,
      dispose() {
        disclosures.delete(item.id);
        (remoteContent ?? peerContent)?.dispose();
        pane.remove();
      },
      update(current) {
        if (current.self) {
          const data = current.data as DevicesOverview["thisDevice"];
          const count = data.controllers.filter(canControl).length;
          const summary = accessMissing() ? t("thisAccessOff") : count === 0 ? t("thisControlledNone") : fill(t(count === 1 ? "thisControlledOne" : "thisControlledMany"), { count });
          setText(sub, summary);
          setText(paneSub, summary);
          selfContent!.update(data);
          return;
        }
        const { device, peer } = current.data as Paired;
        latestRemote = device;
        latestPeer = peer;
        const id = (device ?? peer)!.id;
        const news = unreadWith(mailboxWith(id));
        setText(unread, news > 99 ? "99+" : String(news));
        setTip(unread, fill(t("mailboxUnread"), { n: news }));
        // What the device is to this one, in one word. While remote access is off here, its control waits.
        const what = relation(id);
        const relationWord = t(ctx.paused() && (what === "mutual" || what === "controlled") ? "relationPaused" : relationWords[what]);
        if (!device) {
          setHidden(unread, news === 0);
          place(false);
          mailbox.set(news, peer!.permissions.mailbox ? undefined : fill(t("mailboxOffHere"), { name: peer!.name }));
          paint(state, peer!.connected, false, `${relationWord} · ${peer!.connected ? t("connectedNow") : peer!.lastAccess === null ? t("noAccessYet") : elapsed(peer!.lastAccess)}`);
          paint(paneState, peer!.connected, false, `${relationWord} · ${accessText(peer!)}`);
          setHidden(refreshButton.root, true);
          peerContent!.update(peer!);
          return;
        }
        // The mailbox is always there. Until that device allows it for this one, it is off and says where to turn it on.
        const box = mailboxOf({ device: device.id });
        const refuses = device.refusal === "denied" || device.refusal === "remoteOff";
        place(refuses && !peer);
        setHidden(refreshButton.root, !(device.refusal === "remoteOff" && !peer));
        // The tip of an off button explains it in the words of the mailbox window: off there, not reached, or not answered yet.
        const blocked = mailboxBlocked(box?.granted ?? null, box?.check ?? null, device.name, t, host.language());
        const checking = refreshing.has(device.id);
        const refusal = device.refusal ?? undefined;
        const reason = refusal === "denied" ? t("deviceDeniedTip") : refusal === "remoteOff" ? t("deviceRemoteOffTip") : undefined;
        // A device that allows it but was not reached keeps the button on, so what came before stays readable. A
        // device that refuses this Mac takes no message either.
        // One that may use the mailbox here takes messages that way too.
        const mailReason = peer?.permissions.mailbox ? undefined : reason ?? (box?.granted === true ? undefined
          : blocked ? `${blocked.text} ${blocked.checked}`.trim() : fill(t("mailboxNotOn"), { name: device.name }));
        mailbox.set(news, mailReason);
        setHidden(unread, news === 0 || (reason !== undefined && !peer));
        // A device that refuses this Mac has nothing to open: it is not selected, and only Check again and Forget stay,
        // until it lets this Mac in again. The person decides whether to forget it. One that is also paired the other
        // way keeps its page, where its permissions here are.
        locked = reason !== undefined && !peer;
        if (locked && isOpen(item.id)) setOpen(item.id, false);
        toggle.disabled = locked;
        head.toggleAttribute("data-locked", locked);
        // A device that refuses this Mac is not one to use, even when it answers on the network.
        const usable = device.online === true && refusal === undefined;
        const word = checking ? t("deviceChecking")
          : refusal === "denied" ? t("deviceDenied") : refusal === "remoteOff" ? t("deviceRemoteOff")
            : `${t(device.online === true ? "deviceOnline" : "deviceOffline")} · ${relationWord}`;
        paint(state, usable && !checking, refusal !== undefined && !checking, word);
        paint(paneState, usable && !checking, refusal !== undefined && !checking, word);
        // The version shows in the pane only while the device is not refusing this one; the card keeps just the dot.
        const known = ctx.versionOf(device);
        const shownVersion = checking || known.version === undefined ? undefined : known.version;
        if (shownVersion !== undefined) {
          setText(versionText, shownVersion);
          setText(versionName, `${t("deviceVersionTip")} ${shownVersion}`);
          paneVersion.dataset.tip = t("deviceVersionTip");
        }
        paneVersion.toggleAttribute("data-warning", known.older);
        paneVersion.toggleAttribute("data-seen", known.seen);
        setHidden(paneVersion, shownVersion === undefined);
        const run = ctx.runOf(device.id);
        const working = run?.phase === "updating" || run?.phase === "restarting";
        const failed = run?.phase === "failed";
        setHidden(updateLink, !(known.older || working || failed));
        setText(updateWords, run?.phase === "updating" ? t("updateAllUpdating") : run?.phase === "restarting" ? t("updateAllRestarting")
          : failed ? t("updateAllTryAgain") : t("deviceUpdate"));
        updateLink.disabled = working;
        setAttribute(updateLink, "aria-busy", String(working));
        // A failed update says why in the tip of its link.
        if (failed && run.reason) updateLink.dataset.tip = run.reason; else delete updateLink.dataset.tip;
        markTip(updateLink, failed && !!run.reason);
        if (known.older && known.version) {
          olderDot.dataset.tip = fill(t("deviceVersionOlderTip"), { version: known.version });
          setAttribute(olderDot, "aria-label", olderDot.dataset.tip);
        }
        setHidden(olderDot, !known.older);
        // One that took this device off its list has two ways out, right on its card.
        const out = refusal === "denied" && !peer;
        if (deniedEnd) setHidden(deniedEnd, !out);
        setHidden(more.root, out);
        setAttribute(refreshButton.button, "aria-busy", String(checking));
        const offline = usable ? undefined : reason ?? t("deviceOfflineTip");
        open.disable(offline, t("openDeviceTip"));
        setHidden(mailbox.root, locked);
        remoteContent!.update(device, peer);
      },
    };
  }

  const selfHost = h("div", { class: "device-self" });
  const groupTitle = h("h2", {});
  const groupCount = h("span", { class: "setting-note" });
  const groupEmpty = h("p", { class: "setting-note device-none" });
  const groupHost = h("div", { class: "device-group" });
  const back = textLink({ label: [icon("arrow-left"), ctx.bind(h("span"), "devicesBack")] });
  back.addEventListener("click", () => ctx.closeDetail());
  const detailHost = h("div", { class: "device-detail", hidden: true }, back);
  const listHost = h("div", { class: "device-master" },
    h("div", { class: "device-section" }, groupTitle, groupCount), groupEmpty, groupHost,
    h("div", { class: "device-section" }, ctx.bind(h("h2"), "thisDevice")), selfHost);
  deviceList.append(listHost, detailHost);
  // A device that this one starts or stops controlling has another page, so its row is built again.
  const rowSignature = (item: Item) => JSON.stringify([host.language(), item.self, item.leaving, item.name, item.kind, !item.self && !item.leaving && (item.data as Paired).device !== undefined]);
  const selfList = list<Item>(selfHost, rowSignature, deviceRow);
  const devices = list<Item>(groupHost, rowSignature, deviceRow);
  return { detailHost, listHost, selfList, groupTitle, groupCount, groupEmpty, groupHost, devices };
}
