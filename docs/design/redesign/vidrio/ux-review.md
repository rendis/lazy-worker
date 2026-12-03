# UX review of the redesign (2026-12-02)

A review by a UI/UX agent of the app after block 1 (glass base, sidebar, Inicio), from WebKit screenshots in Spanish. The Inicio, sidebar, and header items are applied. This file keeps the guidance for the blocks that rebuild the other views, so each block follows it.

## Rules for every view

- The title of a view is the name of its sidebar entry. The name of a sub-tool goes in a segmented choice under the description, never in the title. A section with one module has no tab bar.
- Header: `Title · ?  ···  [primary action] [settings] | [status] [Quick start] [power]`, the description under it (one line, at most about 80 characters, what you achieve, not how it works), then segments or tabs, then notices. The title sits at the same height in every view.
- Teal is the primary action (`--accent`, `.access-action`, `.home-primary`); ink is the selection and the state. A secondary action is outlined.
- Notices are thin: a light amber wash, no border, about 36 px, with their way forward as a secondary button. They live in the place they are about and fold away elsewhere.
- The help `?` belongs to the views that are tools.
- Places inside a view (settings) use the breadcrumb pattern of Meetings: `data-subview`, back by the title, the chevron, or Escape.

## Despierto (block 2)

- One screen titled "Despierto", without tabs: Activity and Caffeinate merge as in the prototype (ring, durations, options, schedule). Inicio then shows one row for it.
- The ring with the time left is the focus. Under it, the durations as `.segments` with icons, and "Hasta que lo apague".
- Today most of the screen is empty: center the content in a maximum width and let the ring breathe.
- Plain words: "Hasta que lo apague", "Mientras una app esté abierta", "A estas horas". No "Caffeinate", "Proceso", or "Horario" without explanation.
- Header: no primary action of its own; the settings button only if there are advanced options, and the tool group.

## Reuniones (block 3)

- Keep the header pattern. The notice already folds away in its settings.
- Align the left edge of the library with the other views when moving between them.
- Group titles ("Hoy", "Pendientes de tus reuniones", "Esta semana") are one level smaller than the view title: Title › Group › Row.
- "Pendientes de tus reuniones" mixes tasks with meetings in one list: give it its own section, or leave it to Inicio.
- Show "Reunión de Zoom" while a meeting has no suggested title, instead of "zoom 2026-11-30 11:30".

## Apps de IA (block 4)

- Organize by intent: "Abrir mis apps" and "Compartir con mis equipos", not "Servidor | Cliente". Explain or rename "Pass-through" in one line.
- Replace the eleven provider chips with one "Añadir un proveedor" button that opens a window with the list and a search.
- The server card follows the rule of Inicio: bolt and power named once.
- "Peticiones", a technical log, goes behind an icon in the header, not as a visible row.

## Dispositivos (block 5)

- One primary action: "Conectar un dispositivo" in teal; the other is secondary and reads "Dejar que otro equipo me controle".
- Each row has six icons without words. Screen and folder are not universal actions: keep one labeled action ("Abrir") and the rest in the detail.
- "Este dispositivo" is a card of its own on top.
- Long names: one line with an ellipsis and a tip.
- Header: primary and secondary action, no tool group (it is not a tool).

## Ajustes (block 5)

- As in the reference (`capturas/dark-ajustes-reu.png`): a tab bar as wide as its words over one full-width pane of rows parted by hairlines. No column cap, no heading over a card, no box inside the pane. A section that waits carries the pending dot on its tab.
- Every view takes the full width of the window from one left edge; empty margins read as dead space.
- Language and Appearance as menus. "Sistema" reads "Automático (según tu equipo)".
- "Ejecutar Inicio rápido al abrir la app" reads "Al abrir Lazy Worker, iniciar mis herramientas marcadas".
- A one-line description, as every view.

## Not judged from screenshots

Hover and focus, animations, the rail with tools running, the dark theme on real glass, the contrast of teal over a busy desktop, network errors, and sizes in the WebKit of macOS 12.
