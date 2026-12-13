# Lazy Worker redesign proposal ("Calma")

> Historical design record. See the [current system design](../README.md) and [user guide](../../user-guide.md) for the shipped behavior.

Status: proposal, 2026-11-30, waiting for the owner's approval. A full redesign of the whole app (not only Meetings), with no loyalty to the current UI. Images are generated mockups (`*.png`, each with a `.json` holding its prompt); `01-inicio.png` is the style anchor every other screen used as reference.

## Why

Lazy Worker started as two small tools (keep awake, AI proxy) and grew into a meeting recorder, remote devices and AI apps. The current UI is organized by technical tool (Activity, Caffeinate, Proxy server/client, providers) and assumes a technical user. The target user is not technical: the app must say what is happening and offer one clear next action, with everything configurable but nothing required.

## Principles

1. **Organize by what the person wants to do, not by tool.** Sidebar: Inicio, Reuniones, Despierto, IA, Dispositivos; Ajustes at the bottom. Activity and Caffeinate become one "Mantener despierto"; Proxy client/server/providers become "Apps de IA" with one "Conectarse desde" choice.
2. **State first, one primary action.** Every screen opens with what is happening now ("Tu equipo está despierto · Quedan 42 min · Detener") and at most one coral primary action per area.
3. **Progressive disclosure.** Defaults that work; options appear as plain toggles with one sentence each; technical things (models, effort, servers, keys, connection) live under "Más opciones" or Ajustes → Avanzado.
4. **Plain language.** No "motor", "proxy", "pass-through", "VAD", "esfuerzo" on the main paths; names of models only in Avanzado.
5. **Calm, native, modern macOS.** Edge-to-edge sidebar with colored icons, large window radius, warm off-white canvas (dark mode equivalent), white cards with soft shadow and 16 px radius, one accent color (coral), generous whitespace, large clear type. No boxes inside boxes.
6. **Guided first use.** A short, skippable, resumable setup per feature, asked at the moment it is needed (example: Reuniones step "¿Quién escribe tus resúmenes?").
7. **The floating window is the meeting's companion**: compact glass panel over the call with transcript, live summary, Detener and Marcar.

## Screens

| File | Screen |
|---|---|
| 01-inicio | Home: what is running now, three start actions, last meetings |
| 02-reuniones | Library + meeting document (summary with sources, agreements, tasks, shared screens) |
| 03-en-vivo | Live meeting in the app |
| 04-flotante | Floating window over a call |
| 05-primer-uso | First use of Reuniones, step 2 of 4 |
| 06-despierto | Keep awake (Activity + Caffeinate merged) |
| 07-ia | AI apps with "Conectarse desde" |
| 08-dispositivos | Devices with per-device permissions |
| 09-ajustes | Settings: General, Reuniones, Privacidad, Avanzado |
| 10-inicio-oscuro | Home in dark mode |

## Sources consulted

- Apple, WWDC25 "Build an AppKit app with the new design" (session 310) and "Get to know the new design system" (session 356): glass toolbars and sidebars, concentric radii, restraint in using glass. https://developer.apple.com/videos/play/wwdc2025/310/
- MacRumors, "All the Liquid Glass Changes in macOS Golden Gate" (June 2026): edge-to-edge sidebars, colored sidebar icons, uniform toolbars and corner radii. https://www.macrumors.com/2026/06/09/macos-golden-gate-liquid-glass/
- MacStories, macOS 26 Tahoe review (Liquid Glass on the Mac). https://www.macstories.net/stories/macos-26-tahoe-the-macstories-review/2/
- Calm/minimal UI trend notes: https://trends.daisyui.com/ui-design-trends-2026/ and https://www.saasui.design/blog/7-saas-ui-design-trends-2026 (Linear as the calm-design example).
- Meeting notes apps for non-technical users (Granola's short onboarding, consent and setup friction in Notion and Fathom): https://www.granola.ai/blog/how-to-use-ai-to-take-meeting-notes-a-step-by-step-guide-for-2026, https://www.notion.com/help/ai-meeting-notes
- The UX review of the current app: `docs/design/meetings/ux-review.md`.
