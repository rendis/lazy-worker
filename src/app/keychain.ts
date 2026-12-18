import { desktop } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { askPermission } from "../ui/permission";

/** How long a closed window waits before the same request may ask again. */
const QUIET_MS = 60_000;

/**
 * A setup guide that closed before its Keychain step leaves the first launch's Keychain reads waiting (`keychain_gate`).
 * The first thing that needs one answers `keychainWaiting` (the bridge says so with the `keychain-waiting` event). Then
 * this window says what the keychain holds and what macOS shows, with the words of the guide's own step, and its one
 * button opens the gate. Closing asks nothing.
 */
export function mountKeychainRequest(translate: (key: Message) => string): void {
  let asking = false;
  let quietUntil = 0;
  window.addEventListener("keychain-waiting", () => {
    if (asking || Date.now() < quietUntil) return;
    asking = true;
    void askPermission({
      glyph: "key-round",
      title: translate("onboardingKeychain"),
      why: translate("onboardingKeychainLead"),
      next: translate("onboardingKeychainLater"),
      action: translate("permissionRequest"),
    }).then(go => {
      if (go) return desktop.allowKeychain();
      quietUntil = Date.now() + QUIET_MS;
    }).catch(() => {}).finally(() => { asking = false; });
  });
}
