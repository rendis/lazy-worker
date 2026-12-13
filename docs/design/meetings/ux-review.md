# UX review: Reuniones (non-technical user)

> Historical design record. See the [current system design](../README.md) and [user guide](../../user-guide.md) for the shipped behavior.

Screens seen (1440x900 dark, Spanish, preview samples). Files are in `.claude/ux/`:
01-empty-library, 02-settings-general (full page), 03-settings-intelligence, 04-settings-connection, 05-settings-privacy, 06-engine-add, 07-library-sample, 08-meeting-doc, 09-after-record, 10-live, 11-locked, 12-tu-voz, 13-floating.
Not explored (preview offered no route): pictures viewer, ChatGPT sign-in window, real permission prompts, download progress.

## 1. Top problems, ranked

1. **No first-run flow.** The story (storytelling.md sec. 1) describes a short setup (engine, mic/audio, screen, model download). The app has none: a new user lands on an empty library with Grabar (01). The tool is Off and sits under "OTRAS" in Tools. Nothing says "you need a model and an engine first". Fix: a setup guide of 4 steps (see sec. 2) that Grabar opens until done. Redesign.
2. **Default engine points at something not installed.** In Inteligencia (03) Formato and Resumen say "Este dispositivo", but Gemma 4 E4B (8 GB) is not downloaded and the fallback switch is disabled. Nothing is ready, yet it looks configured. Fix: one status line at the top, "Listo para resumir" / "Falta elegir cómo resumir", with one button. Redesign.
3. **Vocabulary: "Motor", "Tareas", "Formato", "Esfuerzo", "Cada cuánto", "Salida: Directa / Otro dispositivo", "Probar conexión", "Llavero", "Proxy".** A non-technical person does not know these (03, 04, 06). Fix: "Quién escribe tus resúmenes" with 3 cards: Mi plan de ChatGPT / Una clave de otro servicio / Solo en este dispositivo (privado, sin internet). Hide Formato/Resumen split, effort and Conexión under Avanzado. Quick win for copy, redesign for the picker.
4. **Model list shows model names, sizes and jargon** ("Whisper large-v3 turbo", "pyannote 3.0 · WeSpeaker ResNet34 · Silero VAD", "Qwen3-VL 4B · YuNet", "EmbeddingGemma 300M") (03). Total is about 13 GB with no total or "required/optional". Fix: name by job ("Transcribir", "Separar voces", "Leer pantallas", "Buscar por significado", "Resumir sin internet"), mark required vs optional, show total, one "Descargar lo necesario" button. Model names go to a detail line.
5. **Settings overload.** General (02) holds 9 mixed items (detection, floating window, screens, names, two languages, voice, glossary, known voices). Four tabs plus the outer Reuniones/Ajustes tabs make two tab bars. Fix: General keeps 4 (when to ask, language, my voice, floating window); glossary, known voices, screen options go to Avanzado; Conexión tab disappears into Avanzado.
6. **English leaks in the Spanish UI.** "Stop and save" and "Transcript" in the live view (10): the keys `liveStop`, `liveTranscript`, `docTranscript` exist only in the English block of `src/messages.ts` (lines 729, 757, 798). Also "Remove Kubernetes" in the glossary (snapshot). Quick win.
7. **Starting a recording gives no orientation.** After Grabar (09) the screen stays on the old open meeting; only a small "En curso" row appears in the side column, and the power switch still reads "Desactivado". The person must find "En curso" alone. Fix: open the live view at once and show what is heard ("Todo el audio del dispositivo") with a clear red "Grabando". Quick win. Also the live bar mixes "Detener" (header) and "Stop and save" (view): use one button and one word.
8. **Permissions are not asked at the right moment.** The text only says "Necesita Grabación de pantalla" (02, 05), and the "Ir a Modelos" row hides the real blocker. No step tells the person that macOS will ask for mic/audio, and what to press. Fix: ask each permission in the setup step and again, in context, on the first Grabar, with a plain sentence before the system prompt and a "Abrir Ajustes del Sistema" button after a refusal.
9. **Opaque labels and icon-only controls.** "Persona 1/2/3" with no hint that the user can name them; "Ver original"; "Marcar este momento"; icon-only mark / pause / stop / hide / compact in the floating window (13) and three unlabelled icons in the live bar (10). A square icon for Detener is risky next to Pausar. Fix: label Pausar and Detener in the floating window (icons plus words in expanded size), a one-time "Haz clic para poner un nombre" hint on the first unnamed voice, rename "Ver original" to "Ver texto sin corregir".
10. **Privacy and safety wording is heavy.** "Ocultar si graban la pantalla" (05) is a 3-line paragraph with "primeros 2 o 3 cuadros". Recovery phrase ("Frase de recuperación") appears as optional while the text says that without it the meetings are lost: the risk is high and the control is easy to miss. Fix: shorter text, move the technical caveat to a tip; ask for the phrase in setup with a "Guardar ahora" step. Also "Dos idiomas" and "Automático (español e inglés)" in Idioma de la reunión need one-line examples.

Smaller: the locked screen (11) is clear, but the preview also holds a "archivo dañado" message in the DOM that must have its own visible screen with a repair action; "Tu voz" window (12) shows "Elige un micrófono" yet "Empezar" looks active; the sidebar folder "Lanzamien..." is truncated; the library date headings ("Esta semana 0", "Semana del 16 nov") show empty groups; a default title like "zoom 2026-11-30 11:30" is a technical name (07), "Un título sugerido espera tu sí" is good but terse.

## 2. Proposed information architecture and first-run flow

Top level: **Reuniones** (library + live) and **Ajustes** as a gear in the header, not a second tab bar. Ajustes tabs: **General** (when to record, language, my voice, floating window), **Resúmenes** (who writes them, how often), **Privacidad** (lock, recovery phrase, save transcripts, hide when captured), **Avanzado** (models list, instructions, glossary, known voices, shared-screen options, Salida/Conexión, effort, fallback).

First-run (opens on first Grabar or on first visit; each step one screen, skippable, resumable, last step is a test):
1. "Qué hace Reuniones" in one sentence + "Todo se queda en tu dispositivo". Button Empezar.
2. **Quién resume**: 3 cards (ChatGPT plan, otra clave, solo en este dispositivo). Sign-in or key; a "Probar" check with a plain result.
3. **Descargas**: "Para transcribir se necesita 1,6 GB" with one progress bar; optional items listed as "Más tarde".
4. **Permisos**: Micrófono, audio de la reunión; each has a one-line reason and a button; Pantalla is optional ("para guardar lo que compartan").
5. **Protección**: Touch ID on by default; show the recovery phrase and ask to save it.
6. **Prueba**: "Di una frase" and see the live transcript; then "Listo, ya puedes grabar".

## 3. Quick wins vs redesign

Quick wins: translate the missing keys (item 6); open the live view on Grabar (7); one stop word; rename Motor/Tareas/Formato/Esfuerzo; label floating window controls; shorten Privacy texts; show total size and required flag in models; move Conexión, glossary, known voices into an Avanzado fold; default title from the first topic, not the app name.
Redesign: first-run guide; engine picker as 3 plain choices with a readiness status; merged settings IA; permission-in-context flow; unnamed-voice onboarding.

## 4. Already good

- Library as a document-like page with dashboard (Hoy / Pendientes), tags with counts and a single search box (07).
- Meeting document: sources as numbered badges and shared-screen thumbnails beside each item, editable fields, Regenerar resumen (08).
- Live view: speaker-colored turns, shared screen inline, "Pantalla: siguiendo la ventana de Teams", running summary with "actualizado hace" (10).
- Floating window: simple three-mode switch, clear empty text for the summary (13).
- Locked screen: short, one action (11). Privacy by default (Touch ID on). Consistent tab and row patterns with the rest of the app. The "Agregar motor" dialog is tidy and groups plans before keys (06), though the list of 14 brands is long.
- Empty states in the library tell what will appear ("Las etiquetas que pongas...").
