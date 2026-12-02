# Redesign direction "Editorial"

Status: proposal, 2026-12-02. Built from three reference images the owner shared (a warm "anatomy of a dashboard" sheet, a sustainability dashboard and a component style sheet; not stored here). Each PNG has a `.json` with its prompt; `01-inicio.png` is the anchor the other screens used as reference, together with the component sheet.

## Visual language

- **Warm cream base** (#F6F2EA) with lighter cream cards (#FBF8F3), very soft raised shadows, hairline warm borders, 14 px radius. Airy, nothing compressed.
- **Editorial type:** serif page titles (Canela/Newsreader class) with an italic brown subtitle; small uppercase letter-spaced section labels; Inter for body and data; large numbers in summary cards.
- **Palette:** deep teal (#0F4C4C) for primary buttons, selection and switches; sage, sand and warm brown for charts and badges; soft green for active, amber for pending, muted red only for destructive actions.
- **Thin line icons inside round cream badges**, minimal charts (bars, rings, thin lines) in teal, sage and sand.
- **Sidebar** with the app mark, the five places (Inicio, Reuniones, Despierto, IA, Dispositivos), "CUENTA → Ajustes", and a quiet quote card at the bottom.
- **Header** per page: serif title, italic subtitle, date chip and bell; the page's one primary action in teal.
- **Dark mode**: warm espresso version (`10-inicio-oscuro.png`).

## Structure

Same organization as the earlier proposals: by what the person wants to do, state first ("Resumen de hoy", "En curso"), one primary action per area, technical options behind "Más opciones" and Ajustes → Avanzado.

| File | Screen |
|---|---|
| 01-inicio | Home: today's summary KPIs, in progress, start, recent meetings, privacy note |
| 02-reuniones | Library and meeting document with agreement/task/screen counts, summary with sources |
| 03-en-vivo | Live meeting: recording bar, transcript, live summary and notes |
| 04-flotante | Floating panel over a video call |
| 05-primer-uso | First use, 4-step process (Permisos, Resúmenes, Descargas, Prueba) |
| 06-despierto | Keep awake: ring, durations, week chart, options, schedule |
| 07-ia | AI apps with "Conectarse desde" and more options |
| 08-dispositivos | Devices and what each may do here |
| 09-ajustes | Settings tabs (General, Reuniones, Privacidad, Notificaciones, Avanzado) |
| 10-inicio-oscuro | Home in warm dark mode |
