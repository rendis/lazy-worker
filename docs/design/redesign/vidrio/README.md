# Redesign direction "Vidrio" (HTML prototype)

Status: proposal, 2026-12-02. After four image-only directions did not convince the owner, this one is a working HTML prototype, built from four UI reels the owner pointed to (glassy dashboards and a glassy sidebar; not stored here). Generated images could not show motion or hold exact type sizes; a prototype does both.

Open it from the repository root with a static server, so the logo path resolves:

```bash
python3 -m http.server 4517 --bind 127.0.0.1
```

Then open `http://127.0.0.1:4517/docs/design/redesign/vidrio/index.html`.

## Visual language

- **A real backdrop.** The window is frosted glass over a photograph (`assets/fondo-claro.jpg`, `assets/fondo-oscuro.jpg`, generated; each has its `.json`). In the app the backdrop is the person's own desktop, through the window vibrancy macOS gives (Tauri `windowEffects`), so no picture ships.
- **Glass on the window, light cards inside.** Only the window blurs; cards are translucent fills with a thin bright border, so nested blur never stacks.
- **Small, fine type:** system font, 13 px body, 22 px titles, no decoration.
- **One dark (or white) pill** marks the selection in the sidebar and in each segmented choice, and slides between options.
- **Soft color only as meaning:** tinted icon chips per kind of thing (meetings blue, pending amber, awake teal, devices violet), red only for recording.
- **Light** (warm room) and **dark** (blue hour) themes; the system choice decides first.

## The mix

One design, not a set of modes: the owner asked for a mix of every reference shared. Glass is the base; each other reference adds a few details, in small doses.

| Piece | From |
|---|---|
| Frosted window over a photo, pill navigation, icon rail with Dock-like growth, tinted cards | Glassy Dashboard V2/V4/V5 and Glassy Sidebar V10 reels |
| Serif page titles with one italic word in the accent ("Tus *reuniones*") | Editorial "anatomy of a dashboard" sheet, skeuomorphic reel |
| Uppercase, tracked section labels; round icon badges; summary numbers on top; minimal charts | Sustainability dashboard |
| Deep teal for primary actions and on-states, softly embossed | Component style sheet |
| Faint paper grain on cards (`assets/papel.svg`), round embossed title-bar buttons, the meeting as a folder with its tab, notes on a lined pad, a summary card at the foot of the sidebar, cards that enter one after another | Skeuomorphic dashboard reel |

Left out on purpose: the leather sidebar, gold buttons and the cork board of the skeuomorphic reel (too strong next to glass), and every heavy cream surface of the Editorial direction the owner found childish.

## Motion

- The selection pill slides in the sidebar and in every segmented control.
- Views fade and lift in; tabs crossfade.
- The sidebar folds into an icon rail; on the rail, icons grow under the pointer like the Dock.
- In the live view the provisional text writes itself in gray, then settles as a phrase; the summary marks what is new.
- Timers, the awake bar and the input level move live. Reduced motion stops all of it.

## Screens

| View | Content |
|---|---|
| Inicio | Today in four numbers, what is running, start actions, recent meetings, the week, devices |
| Reuniones | Library, meeting document (suggested title, counts, summary with times, agreements, tasks, shared screens), transcript panel that opens on the right |
| En curso | Recording capsule (timer, level, pause, mark, stop, floating window), live transcript, summary and notes as tabs |
| Ventana flotante | Last three lines over the call, draggable, Stop, Mark, open the meeting |
| Primer uso | Four steps before the first recording (Permisos, Resúmenes, Descargas, Prueba), opened by Grabar |
| Despierto | Activity and Caffeinate as one place: ring, durations, options, schedule |
| Apps de IA | Proxy reframed: connect from this device or another one, the client apps, key services and sharing under More |
| Dispositivos | Devices with their ways in, and what the selected one may do here |
| Ajustes | General, Reuniones, Privacidad, Avisos, Avanzado; Appearance drives the theme |

`capturas/` holds screenshots of each view (Chromium, 1512×945). The layout was checked in Playwright's WebKit too; its headless mode does not paint `backdrop-filter` (the style applies), so the glass itself was checked in Chromium only.
