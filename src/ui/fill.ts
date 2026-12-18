/** Puts values into the `{name}` markers of a translated text. It touches no page, so a test can use it. */
export function fill(text: string, values: Record<string, string | number>): string {
  return text.replace(/\{(\w+)\}/g, (marker, key: string) => key in values ? String(values[key]) : marker);
}
