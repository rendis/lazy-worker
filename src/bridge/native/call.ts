import { invoke } from "@tauri-apps/api/core";
import { native } from "../preview/base";
import { remoteId, reportLink } from "../preview/gate";
import { isLinkError } from "../remote";

export const macApp = native && navigator.userAgent.includes("Macintosh");

/** The arguments of `call` for a request about the actions of this device (`target` is `null`) or of another one. */
export function actionRequest(target: string | null, command: string, args: object): [string, object] {
  return target === null ? [command, args] : ["remoteCall", { id: target, request: { command, args } }];
}

/** Every native call goes through the one `dispatch` command, which decides the access in Rust. */
export function call<T>(command: string, args?: object): Promise<T> {
  return invoke<T>("dispatch", { request: { command, args } }).then(
    value => {
      if (remoteId !== null) reportLink(undefined);
      return value;
    },
    (error: unknown) => {
      // In a window that controls a device, a failed link is a state of the window and not of the request.
      if (remoteId !== null && isLinkError(error)) reportLink(error);
      // A first launch whose setup guide closed early keeps its Keychain reads waiting: the app explains it (`mountKeychainRequest`).
      if (remoteId === null && error === "keychainWaiting") window.dispatchEvent(new Event("keychain-waiting"));
      throw error;
    },
  );
}
