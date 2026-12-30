import type { AccessLevel, CapabilityId } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { fill } from "../ui/fill";

// The words and the reading of what a device may do here, apart from the panel that shows them so they can be tested
// without a page. A level is what the app stores; the person sees two shortcuts and the permissions they turn on.

/** A shortcut turns a set of permissions on or off at once. Neither one is ever chosen by another device. */
export type Shortcut = "messages" | "recommended";

/**
 * The one that lets that device offer this one its internet and providers. The device that lends decides what to lend, and
 * the person here picks it or not in AI apps, so it is no choice of its own: it comes with every permission but the mailbox.
 */
const offering: CapabilityId = "hub";

/** Whether two capability lists hold the same capabilities, in any order. */
export function sameList(a: readonly CapabilityId[], b: readonly CapabilityId[]): boolean {
  return a.length === b.length && a.every(id => b.includes(id));
}

/** What a level grants, of what this device offers and in its order. */
export function grantedBy(level: AccessLevel, offered: readonly CapabilityId[]): CapabilityId[] {
  if (level.kind === "full") return [...offered];
  const list: readonly CapabilityId[] = level.kind === "paired" ? ["mailbox"] : level.capabilities;
  return offered.filter(id => list.includes(id));
}

/**
 * The shortcut that a level reads as, or nothing for a list the person made. Messages only says that the mailbox is all
 * there is, so it is not that while Files or Terminal is on (`sensitive`). The recommended one never speaks for those two.
 */
export function shortcutOf(level: AccessLevel, recommended: AccessLevel | undefined, sensitive = false): Shortcut | undefined {
  if (level.kind === "paired" || (level.kind === "custom" && sameList(level.capabilities, ["mailbox"]))) return sensitive ? undefined : "messages";
  return level.kind === "custom" && recommended?.kind === "custom" && sameList(level.capabilities, recommended.capabilities) ? "recommended" : undefined;
}

/** The one name of what a device may do here: a shortcut, a list the person made, or all of it, which an earlier version offered. */
export function levelName(level: AccessLevel, recommended: AccessLevel | undefined, sensitive = false): Message {
  const shortcut = shortcutOf(level, recommended, sensitive);
  return shortcut === "messages" ? "levelMessages" : shortcut === "recommended" ? "levelRecommended" : level.kind === "full" ? "levelFull" : "levelCustom";
}

/** How many permissions are on: `8 of 10 on`, `Custom · 7 of 10 on`, or that all of them are. */
export function levelCount(t: (key: Message) => string, level: AccessLevel, offered: readonly CapabilityId[], recommended: AccessLevel | undefined, sensitive = false): string {
  if (level.kind === "full") return t("permsAll");
  const counted = offered.filter(id => id !== offering);
  return fill(t(shortcutOf(level, recommended, sensitive) ? "permsCount" : "permsCustomCount"), { n: grantedBy(level, counted).length, m: counted.length });
}

/** Names as one phrase: `Kimi`, `Kimi and OpenRouter`, `Kimi, OpenRouter and Groq`. */
export function joinNames(t: (key: Message) => string, names: string[]): string {
  return names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} ${t("permsAnd")} ${names[names.length - 1]}`;
}

/** The level with one capability on or off. Using an application needs the list of them, so the two move together where one
 *  needs the other, and what that device may offer comes and goes with the rest (`offering`). */
export function withCapability(level: AccessLevel, id: CapabilityId, on: boolean, offered: readonly CapabilityId[]): AccessLevel {
  const list = new Set(grantedBy(level, offered));
  if (on) list.add(id); else list.delete(id);
  if (id === "useApplications" && on) list.add("applications");
  if (id === "applications" && !on) list.delete("useApplications");
  if ([...list].some(item => item !== "mailbox" && item !== offering)) list.add(offering); else list.delete(offering);
  return { kind: "custom", capabilities: offered.filter(item => list.has(item)) };
}

/** The level with Screen too, granting nothing else more: Full already has it, Custom takes it, Messages only becomes the
 *  mailbox with it. It is `Level::with` of the app. */
export function withScreen(level: AccessLevel): AccessLevel {
  if (level.kind === "full") return level;
  const list: CapabilityId[] = level.kind === "custom" ? level.capabilities : ["mailbox"];
  return list.includes("screen") ? level : { kind: "custom", capabilities: [...list, "screen"] };
}
