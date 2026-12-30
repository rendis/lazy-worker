import { desktop } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { askPermission } from "../ui/permission";
import { anyWindowOpen } from "../ui/windows";

/**
 * How many old displays make a device wait. macOS reads its whole list of displays again for each one in it, so the time
 * grows with the square: 191 froze every app for 20 seconds at each change of monitor, and 30 take well under one.
 */
const ENOUGH_TO_WAIT = 30;
/** How often it looks for a calm moment: the person is in this window and nothing else is open over it. */
const LOOK_MS = 1_000;

/**
 * Earlier versions left a display in macOS for each application they shared, and only an administrator can take them out.
 * A device that keeps enough of them to freeze is offered the repair by itself, once in each launch: one window that says
 * why, and then the password of macOS. A device with few of them hears nothing.
 */
export async function offerDisplayRepair(options: {
  translate: (key: Message) => string;
  /** Whether the setup guide is open, which goes first. */
  held: () => boolean;
  fail: (error: unknown) => void;
}): Promise<void> {
  const { translate, held, fail } = options;
  if (await desktop.getOldDisplays().catch(() => 0) < ENOUGH_TO_WAIT) return;
  const looking = window.setInterval(() => {
    if (!document.hasFocus() || held() || anyWindowOpen()) return;
    window.clearInterval(looking);
    void askPermission({
      glyph: "monitor", title: translate("oldDisplays"), why: translate("oldDisplaysWhy"), next: translate("permAdminNext"), action: translate("oldDisplaysRepair"),
    }).then(go => go ? desktop.forgetOldDisplays() : undefined).catch(error => {
      if (error !== "adminCanceled") fail(error);
    });
  }, LOOK_MS);
}
