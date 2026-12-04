// Web links in a text that another device sent. The text stays text: a link is only a part with a checked target.

/** A part of a text: plain text, or a link whose `url` opens. */
export type TextPart = { text: string; url?: string };

// `http://`, `https://`, or `www.`, then anything up to whitespace.
const candidate = /\b(?:https?:\/\/|www\.)\S+/giu;
const closers: Record<string, string> = { ")": "(", "]": "[", "}": "{" };

/** Drops the punctuation that ends a sentence, a closing quote, and a closing bracket the link does not open. */
function trimEnd(link: string): string {
  let end = link.length;
  while (end > 0) {
    const last = link[end - 1];
    if (".,;:!?'\"’”»".includes(last)) {
      end -= 1;
      continue;
    }
    const opener = closers[last];
    if (opener) {
      const body = link.slice(0, end);
      if (body.split(last).length > body.split(opener).length) {
        end -= 1;
        continue;
      }
    }
    break;
  }
  return link.slice(0, end);
}

/**
 * The target of a link as written: a bare `www.` opens as `https://`. Only http and https become links, and never one
 * with a user part before its host (`https://bank.example@evil.example`), which the app refuses too.
 */
function target(link: string): string | undefined {
  const url = /^www\./i.test(link) ? `https://${link}` : link;
  const authority = /^https?:\/\/([^/?#]*)/i.exec(url)?.[1];
  if (!authority || /[@\\]/.test(authority)) return undefined;
  return url;
}

/** Splits `text` into plain parts and links, in order. Joined, the parts give `text` back. */
export function splitLinks(text: string): TextPart[] {
  const parts: TextPart[] = [];
  let at = 0;
  for (const match of text.matchAll(candidate)) {
    const start = match.index ?? 0;
    const link = trimEnd(match[0]);
    const url = target(link);
    if (!url || /^www\.$/i.test(link)) continue;
    if (start > at) parts.push({ text: text.slice(at, start) });
    parts.push({ text: link, url });
    at = start + link.length;
  }
  if (at < text.length) parts.push({ text: text.slice(at) });
  return parts;
}
