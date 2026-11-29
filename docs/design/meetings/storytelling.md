# Meetings: the user's story

Status: proposal, 2026-11-29. It describes version 1 from the user's side: every screen, every control, and why it exists. Technical choices are in [proposal.md](proposal.md).

Change from the earlier plan: the running summary during the meeting moves into version 1, because the floating window shows it. "Someone is asking you" and sharing stay in version 2.

## Mockups

Generated images for discussion, built on screenshots of the real app (prompts in the `.json` next to each image). They are not final design.

1. [The Meetings panel](mockups/05-list.png)
2. [The floating window over a call, compact](mockups/01-live.png) and [its modes and sizes: split Ambos, Compacto, Mínimo](mockups/06-floating-modes.png)
3. [A live meeting in the app](mockups/07-live-in-app.png)
4. [A past meeting: summary, tags, project](mockups/02-meeting.png)
5. [Confirming a speaker name](mockups/03-name-voice.png)
6. Settings: [General](mockups/09-settings-general.png), [Modelos](mockups/04-settings.png), [Conexión](mockups/11-settings-connection.png), [Privacidad](mockups/10-settings-privacy.png)

## Places

1. **The Meetings panel** in the app (sidebar, "Reuniones"): every meeting, search, tags.
2. **A meeting** in the app: one meeting, live or past, with transcript, summary and notes.
3. **The floating window**: a small window over the call while recording. The user never has to open the app during a meeting.
4. **The prompt** when a meeting starts.

## 1. First use

The user opens "Reuniones" for the first time. A short setup, built on the same controls as the settings:

| Step | What the user does | Why |
| --- | --- | --- |
| Where the text work runs | "En este dispositivo" or "Mi cuenta de IA" (and which account) | The only real choice. Transcription is always local and needs no choice. |
| Microphone and meeting audio | macOS asks once for each | Without them there is nothing to transcribe. |
| Pictures of the meeting window | optional, asks for Screen Recording | Some users do not want pictures; the tool works without them. |
| Hide when the screen is captured | optional, uses Accessibility | Protects meeting content when another app records the screen. |
| Download the transcription model | one button, shows the size | About 2 GB, once. |

## 2. A meeting starts

Zoom, Meet or Teams opens the microphone. A small prompt appears near the menu bar:

> **Zoom está usando el micrófono.** ¿Grabar esta reunión?
> [Grabar] [Ahora no]

- **Grabar**: starts at once. The user decides, because they are the one responsible for telling the others.
- **Ahora no**: nothing is recorded. The prompt also closes by itself after 20 seconds, as "Ahora no", so a missed prompt never records.
- The prompt never shows meeting content, so it is safe on a shared screen.
- "Grabar siempre" is a setting, not a button here, so it is a decision taken calmly, not in a hurry.
- The user can also start by hand: "Grabar ahora" in the panel, or from the menu bar icon.

## 3. The floating window (during the meeting)

It opens when recording starts, in the size and corner the user left last time. It never takes the keyboard focus, so typing in the call is never interrupted.

### Modes: what it shows

| Mode | Shows | For |
| --- | --- | --- |
| Texto | the live transcript, newest at the bottom | following who says what |
| Resumen | the running summary: points, agreements, pending items | knowing where the meeting stands without reading |
| Ambos | a split panel: transcript on the left, summary on the right | the default |

The summary updates every one or two minutes. A new item glows for a moment, so the eye catches it without reading everything again.

### Sizes: how much space it takes

| Size | Looks like | Why |
| --- | --- | --- |
| Expandido | the chosen mode at full size (split in Ambos) | reading |
| Compacto | the last five transcript lines; new lines push the old ones up; the user can scroll back, and the list follows again when they stop touching it | keeping an eye on it while presenting or taking notes |
| Mínimo | a pill: red dot, timer, a small live waveform | only knowing it is recording |

Click the pill or the expand icon to grow it. Drag it anywhere; it snaps to a corner.

Look: Apple's Liquid Glass (macOS 26): translucent, blurred, minimal, with the red dot as the only strong color. The controls appear when the pointer is over the window, so at rest it shows only text. On macOS versions before 26 it falls back to the system's blurred material.

### Buttons

| Button | Does | Why |
| --- | --- | --- |
| Marcar | marks this moment as important | the user knows better than the model what matters; marked moments always reach the summary as "Marcado por ti" |
| Pausar / Reanudar | stops listening and keeps the meeting open | for a part that must not be recorded; the transcript shows "Pausa · 3 min" |
| Detener | ends the recording | no confirmation: nothing is lost, the meeting is saved |
| Abrir | opens this meeting in the app | to read more, add tags or notes while it goes on |
| Ocultar (×) | hides the window, recording goes on | the menu bar icon still shows the red dot; click it to bring the window back |

When the user shares their screen, or another app captures it, the window hides itself and comes back when it ends.

When the meeting ends (Detener, or the call app closes the microphone), the window shows "Reunión guardada · Preparando el resumen…" and then "Ver reunión" for a few seconds, and closes.

## 4. A meeting in the app

One view, the same for a live and a past meeting. There are no modes here: the app has room for everything.

**Header**
- Title: made from the content when the meeting ends ("Revisión del plan Q1"); click to edit. A live meeting is titled by its app and time until then.
- Date, length, people.
- **Proyecto**: one project per meeting, to group related meetings.
- **Etiquetas**: chips, and "+ Etiqueta" opens a small field that searches existing tags or creates a new one. Tags are how the user finds meetings later.
- Live only: Marcar momento, Pausar, Detener, the same as in the floating window.
- Past only: the "…" menu (below).

Live, the transcript and the summary sit side by side. For a past meeting the panel shows one at a time with a switch "Resumen · Transcripción · Notas", because the panel has a fixed size and the summary is what the user opens a past meeting for.

**Transcripción**
- Who said what, with the time, and the pictures of the meeting window beside the moment they were taken. Click a picture to enlarge it.
- Search inside the meeting.
- Click "Persona 1" to give that voice a name. When the app has seen the name on the meeting screen, it proposes it ("¿Persona 1 es Laura Méndez?"); the name is set only when the user confirms. This works on Zoom and Google Meet; on Teams the user names voices by hand for now. If two voices get the same name, they become one. A banner "2 voces sin nombre · Nombrar" lists the ones left.

**Resumen / Notas**
- **Resumen** (live: "Resumen en vivo"; after the meeting, the final one): Decisiones, Pendientes, Preguntas abiertas, Puntos clave.
  - Each item shows "2 momentos". Live, hovering highlights those lines in the transcript beside it. In a past meeting, a click opens the quoted lines in a small popover with "Ver en la transcripción", which switches to the transcript and highlights them. An item can come from several moments.
  - Pending items have a checkbox, owner and date, so the user can follow them up.
  - Edit or delete an item: the summary is the user's document in the end.
  - "Rehacer el resumen" after naming voices or fixing text.
- **Notas**: the user's own text, with simple formatting. Notes are never changed by the model.

**The "…" menu (past meetings)**

| Action | Why | Asks first |
| --- | --- | --- |
| Copiar resumen | paste it into an email or a chat | no |
| Exportar (Markdown, PDF) | keep it outside the app | says that the file leaves the vault |
| Quedarse solo con el resumen | keep the decisions, drop the details | yes, in place: "Se borran la transcripción y las imágenes. No se puede deshacer." |
| Eliminar | remove the meeting | yes, in place, same wording |

Copy and export always go through the app, never a plain file kept by the app.

## 5. The Meetings panel

What the user sees when they click "Reuniones".

**Top**
- **Detectar reuniones** switch: on, the app asks when a meeting starts; off, it never asks. The same switch as every tool's quick start.
- **Buscar en reuniones**: titles, tags, people and transcript text.
- **Filter chips** by tag and project, and "+ Etiqueta" to manage tags.
- **Grabar ahora**: for a call the app did not detect, or an in-person meeting.

**List**
- A meeting in progress is always first, as a card with "Abrir" and "Detener".
- Then by day: Hoy, Ayer, Esta semana, and by month after that.
- Each row: title, time and length, people (initials), tags, and a badge only when something waits for the user: "Preparando resumen", "2 voces sin nombre", "Solo resumen".
- Click a row to open the meeting.

**Empty**: one line on what the tool does and the "Grabar ahora" button.

**Locked**: when the vault is locked (screen locked or idle), the panel shows "Reuniones bloqueadas" and "Desbloquear" (Touch ID or password). Nothing of the list shows until then.

## 6. Settings (inside the tool)

The tool has two tabs at the top, "Reuniones" and "Ajustes", like the Proxy tool. Ajustes uses the same card and tab bar as the app's Settings, with four tabs. Every row has an icon, a label, one line on what it does, and the control at the end.

| Tab | Row | Control | Why |
| --- | --- | --- | --- |
| General | Al detectar una reunión | Preguntar · Grabar siempre | the user decides calmly, once |
| General | Ventana flotante | Texto · Resumen · Ambos | the mode it opens in |
| General | Imágenes de la reunión | switch | some users do not want pictures |
| General | Idioma | Español e inglés (detected per sentence) | the transcription model needs no choice; this only sets the summary language |
| General | Voces conocidas | Administrar | rename or delete voices; they stay on this device |
| Modelos | Transcripción | status and "Comprobar" | always on this device; shows the model and its size |
| Modelos | Ordenar y resumir | Este dispositivo · Mi cuenta de IA | the only real model choice |
| Modelos | Cuenta | list: Codex (ChatGPT plan), Claude, Gemini, OpenRouter, other API keys | uses what the user already pays for |
| Modelos | Modelo local | Descargar / Eliminar, with size | only for "Este dispositivo" |
| Conexión | Salida | Directa · A través de otro dispositivo (pick the device) | the user's own network rules |
| Conexión | Probar | button | shows that the account answers before a meeting needs it |
| Privacidad | Ocultar si graban la pantalla | switch | protects content when another app captures the screen |
| Privacidad | Bloquear reuniones | after screen lock or N minutes | the vault closes when the user is away |
| Privacidad | Desbloquear con Touch ID | switch | quick and safe |
| Privacidad | Frase de recuperación | Crear frase | without it, a lost device loses the meetings |
| Privacidad | Guardar transcripciones | Siempre · 30 días · 7 días | after that only the summary stays |

## What is not in version 1

- Sharing a meeting with another device or the team.
- "Te están preguntando a ti" during the meeting.
- Devices other than Apple silicon with macOS 14.2 or later.
