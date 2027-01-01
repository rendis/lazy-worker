import type { MeetingsSettings } from "./desktop-types";

/** Language codes from PAIRABLE in meetings/settings.rs. */
export const spokenPairable = ["es", "en", "pt", "fr", "de", "it", "nl", "pl", "ja"];

/** Migrate the browser sample like the native settings. An unused pair never changes the active language. */
export function migrateLanguages(settings: Pick<MeetingsSettings, "spokenLanguage" | "spokenPair">): void {
  if (settings.spokenPair.every(code => spokenPairable.includes(code))) return;
  settings.spokenPair = ["es", "en"];
  if (settings.spokenLanguage === "pair") settings.spokenLanguage = "auto";
}
