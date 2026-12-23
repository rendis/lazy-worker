import { linuxMessages } from "./linux";
import { messages, type Language, type Message } from "./messages";
import { pcMessages } from "./pc";
import { windowsMessages } from "./windows";

type Words = Record<Language, Partial<Record<Message, string>>>;

const over = (own: Words): Words => ({ en: { ...pcMessages.en, ...own.en }, es: { ...pcMessages.es, ...own.es } });

/**
 * What the messages say on each system other than macOS, where the one of `messages.ts` names something of macOS. Both
 * languages have the same keys, and `src/help/systems.test.ts` finds a message that a system can show and that still
 * names macOS.
 */
export const systemMessages = { windows: over(windowsMessages), linux: over(linuxMessages) };

/** Puts the words of a system in the messages. It runs before any view reads them. */
export function useWordsOf(system: string): void {
  const words = systemMessages[system as keyof typeof systemMessages];
  if (words) for (const language of ["en", "es"] as const) Object.assign(messages[language], words[language]);
}
