import type { Message } from "../i18n/messages";
import { isLinkError } from "../bridge/remote";
import { fill } from "../ui/fill";

/**
 * What a failed try with an application of another device says, in plain words and by name, in its page and in the search.
 * `undefined` for a code that has no words of its own.
 */
export function appFailure(
  t: (key: Message) => string,
  code: string,
  { app, name, through, signOut = false }: { app: string; name: string; through?: string; signOut?: boolean },
): string | undefined {
  if (isLinkError(code)) return t("remoteLost");
  if (code === "useApplicationsNotAllowed" || code === "notPermitted") return fill(t("appUseNotAllowed"), { name });
  if (code === "appMirrorNeedsShell") return fill(t("appMirrorNeedsShell"), { app, name });
  // The desktop app of an AI client opens there by its saved route, as Open of Open my apps there does.
  if (code === "appRouteOff" || code === "appRouteFailed") return fill(t(code), { app, name, through: through || t("appRouteSomeDevice") });
  if (code === "appQuitSelf" || code === "appNotOpen" || code === "appQuitFailed" || code === "screenLocked" || code === "appNotFound") return t(code);
  if (code === "appMirrorUnsupported") return fill(t("appMirrorUnsupportedNote"), { name });
  // The device shows four applications to one device at a time, and one application opens once.
  if (code === "busy" || code === "streamsFull") return fill(t("appMirrorBusy"), { name });
  if (code === "appMirrorNotAllowed") return fill(t(signOut ? "appMirrorSignOut" : "appMirrorMissing"), { name });
  if (code === "appMirrorFailed") return fill(t("appMirrorFailed"), { app });
  return undefined;
}
