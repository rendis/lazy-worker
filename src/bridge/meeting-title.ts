import type { Message } from "../i18n/messages";
import { fill } from "../ui/dom";

/** The names of the programs that the recorder knows (`KNOWN` in src-tauri/src/meetings/detect.rs), by their key. */
export const APP_NAMES: Record<string, string> = {
  zoom: "Zoom", teams: "Teams", meet: "Google Meet", webex: "Webex", slack: "Slack", discord: "Discord", facetime: "FaceTime", skype: "Skype",
  chrome: "Chrome", safari: "Safari", firefox: "Firefox", edge: "Edge", brave: "Brave", arc: "Arc", opera: "Opera", vivaldi: "Vivaldi",
};

/** The program a recording follows, as a person says it ("Zoom"), or `undefined` for the audio of the whole device. */
export const appName = (app: string | null | undefined): string | undefined => (app ? APP_NAMES[app] : undefined);

/** The name a view gives a meeting: its own title, or "Reunión de Zoom" while the title is still the recorder's (program and time). */
export function meetingTitle(item: { title: string; titleAuto?: boolean; app: string | null }, translate: (key: Message) => string): string {
  if (!item.titleAuto) return item.title || translate("docTitlePlaceholder");
  const app = item.app ? APP_NAMES[item.app] : undefined;
  return app ? fill(translate("meetingOfApp"), { app }) : translate("meetingUntitled");
}
