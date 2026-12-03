import assert from "node:assert/strict";
import { test } from "node:test";
import { messages } from "./messages.ts";

const en = messages.en as Record<string, string>;
const es = messages.es as Record<string, string>;

test("every message key exists in English and Spanish", () => {
  assert.deepEqual(Object.keys(en).filter((k) => !(k in es)), [], "missing in Spanish");
  assert.deepEqual(Object.keys(es).filter((k) => !(k in en)), [], "missing in English");
});

test("Meetings sentences are translated, not copied from English", () => {
  const same = Object.keys(en).filter(
    (k) => /^(meeting|live|doc|float|voice|intel)/i.test(k) && en[k] === es[k] && /\s/.test(en[k]) && /[a-z]{4}/i.test(en[k].replace(/\{[^}]*\}/g, "")),
  );
  assert.deepEqual(same, []);
});

// One behavior, one word. The glossary is in AGENTS.md ("Words").
const BANNED_ES: [RegExp, string][] = [
  [/\bborr\w*/i, "Borrar: use Eliminar (destroy), Quitar (take out) or Vaciar (empty)"],
  [/\bvincul\w*/i, "vincular: use emparejar"],
  [/\b(des)?habilitad\w*|\bhabilitar\b/i, "Habilitado: use Encendido / Apagado"],
  [/\b(des)?activad[oa]s?\b/i, "Activado/Desactivado as a status: use Encendido / Apagado"],
  [/\b(des)?activar\b/i, "Activar/Desactivar: use Encender / Apagar"],
  // "equipo" in the device sense. "equipo" meaning a team of people is the only valid use, and it has no key today.
  [/\b(este|ese|otro|otros|el otro|tu|tus|los dos|algunos|ningún|del) equipos?\b|\bequipos? (que|se|no|en)\b|\b(de|a) equipos?\b/i, "equipo as a device: use dispositivo"],
];
const BANNED_EN: [RegExp, string][] = [
  [/\b(enabled?|disabled?)\b/i, "Enabled/Disabled: use On / Off, Turn on / Turn off"],
  [/^(Start recording|Record your first meeting)$/, "Record: the button is just Record"],
];

test("no banned word in a Spanish message", () => {
  const found = Object.entries(es).flatMap(([k, v]) => BANNED_ES.filter(([re]) => re.test(v)).map(([, why]) => `${k}: ${why}`));
  assert.deepEqual(found, []);
});

test("no banned word in an English message", () => {
  const found = Object.entries(en).flatMap(([k, v]) => BANNED_EN.filter(([re]) => re.test(v)).map(([, why]) => `${k}: ${why}`));
  assert.deepEqual(found, []);
});
