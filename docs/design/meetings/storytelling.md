# Meetings: the user's story

> Historical design record. See the [current system design](../README.md) and [user guide](../../user-guide.md) for the shipped behavior.

Status: proposal, 2026-11-29 (second round). It describes version 1 from the user's side: every screen, every control, and why it exists. Technical choices are in [proposal.md](proposal.md).

Owner decisions (second and third rounds):
- **Only useful images are kept: shared screens.** When someone shares a screen (slides, a document, code), the app keeps a picture of that content each time it changes, encrypted, and shows it in the transcript and next to the summary items it belongs to. It never keeps people: no camera tiles, no speaker views, no gallery, and no picture of the meeting app itself (for example when someone shares a screen that shows the call). Frames read for speaker names are dropped at once. (Third round, 2026-11-29; it replaces the second round's "no images at all".)
- **The Meetings section works like Obsidian:** a tree of the user's folders, tags, and a dashboard. One search box that understands meaning.
- **No boxes inside boxes.** Views use the whole window, grow with it, and get their structure from whitespace, hairlines and type. A past meeting reads as a document.
- **Icons** on every action, mode and option, with short words only where they help.
- **One AI engine** at a time, picked in a dialog like the Proxy client's server picker, with an optional local fallback.
- **Record anytime:** detection can be off and the user can still record.

## Mockups

Generated images for discussion, built on screenshots of the real app (prompts in the `.json` next to each image). They are not final design.

1. [The Meetings section: folders, search, dashboard](mockups/05-list.png)
2. [The floating window over a call](mockups/01-live.png) and [its modes and sizes](mockups/06-floating-modes.png)
3. [A live meeting in the app](mockups/07-live-in-app.png)
4. [A past meeting as a document](mockups/02-meeting.png)
5. [Confirming a speaker name, without pictures](mockups/03-name-voice.png)
6. Settings: [General](mockups/09-settings-general.png), [Inteligencia](mockups/16-settings-intelligence.png), [the engine picker](mockups/12-engine-picker.png), a custom engine [before the key](mockups/13-custom-engine.png) and [after it](mockups/14-custom-engine-ready.png), [adding a provider](mockups/15-engine-add.png), [Conexión](mockups/11-settings-connection.png), [Privacidad](mockups/10-settings-privacy.png)

## 1. First use

The user opens "Reuniones" for the first time. A short setup, built on the same controls as the settings:

| Step | What the user does | Why |
| --- | --- | --- |
| AI engine | pick one: a plan they already have (ChatGPT, Copilot), a key (OpenRouter, Anthropic, OpenAI, a company service) or "Este dispositivo" | the only real choice; transcription is always local |
| Microphone and meeting audio | macOS asks once for each | without them there is nothing to transcribe |
| Screen of the meeting | optional; asks for Screen Recording | keeps shared screens and reads speaker names; never keeps people |
| Hide when the screen is captured | optional; uses Accessibility | protects meeting content when another app records the screen |
| Download the transcription model | one button with the size | about 2 GB, once |

## 2. A meeting starts

**With detection on** (the power button in the header), when Zoom, Meet or Teams opens the microphone (a video that only plays sound, such as YouTube, never asks, because it does not open the microphone):

> **Zoom está usando el micrófono.** ¿Grabar esta reunión?
> [● Grabar] [Ahora no]

- **Grabar** starts at once. The user decides, because they are the one who tells the others.
- **Ahora no** records nothing. The prompt closes by itself after 20 seconds as "Ahora no", so a missed prompt never records.
- The prompt shows no meeting content, so it is safe on a shared screen.
- "Grabar automáticamente" is a setting, chosen calmly, not a button here.
- For a meeting in a browser, the prompt adds: "Se escuchará todo el audio de Chrome", because macOS gives the browser's audio as a whole.

**With detection off**, nothing asks. The **● Grabar** button next to the power button, and the same item in the menu bar icon, start a recording at any time: a call the app did not detect, or an in-person meeting. Grabar looks at the programs that use audio: when exactly one known meeting program (or a browser in a call) has the microphone open, or, with none, plays audio, it records that program, so shared screens, names and the end of its call follow it, and the live view says "Siguiendo Teams". With none or several, it records the whole device's audio ("Todo el audio del dispositivo").

## 3. The floating window (during the meeting)

It opens when recording starts, where and as the user left it last time, and never takes the keyboard focus.

**Modes** (three icons, with a tip on hover):

| Icon | Mode | Shows |
| --- | --- | --- |
| text lines | Texto | the live transcript |
| list with checks | Resumen | the running summary: agreements, pending items, questions |
| two columns | Ambos | transcript on the left, summary on the right (default) |

**Sizes:** Ambos opens tall enough to read both columns; Compacto shows the last five turns, new ones push the old ones up, the user can scroll back, and the list follows again when they stop touching it; Mínimo is a pill with the red dot, the timer and a small waveform. Every size can be resized from its corner, and the window snaps to a screen corner.

**Reading room:** the list of turns ends above the bottom edge with a short fade, so a line fades out before it reaches the edge and never slides under it. **Actualizar resumen** is always in reach: in Texto it is an icon button in the bar (with its tip); in Resumen and Ambos it sits in the summary column with its words and the age of the summary. Choosing **Ambos** from Compacto or Mínimo grows the window to the expanded size at once (the choice is never disabled).

**Turns:** each starts with the speaker on its own line, a colored dot and the name, and the words below. One color per person, the same in the app.

**Controls** (icons, shown when the pointer is over the window):

| Control | Does | Why |
| --- | --- | --- |
| Marcar | marks this moment | the user knows what matters; marked moments always reach the summary |
| Pausar / Reanudar | stops listening, keeps the meeting open | for a part that must not be recorded; the transcript shows "Pausa · 3 min" |
| Detener | ends and saves | no confirmation: nothing is lost |
| Abrir | opens this meeting in the app | to read more, tag it or write notes |
| Ocultar | hides the window, recording goes on | the menu bar icon keeps the red dot |

Look: Apple's Liquid Glass (macOS 26); before 26, the system's blurred material. When the user shares their screen, or another app captures it, the window hides itself.

At the end: "Reunión guardada · Preparando el resumen…", then "Ver reunión". The window fades and closes about 3 seconds after **Detener**.

**Each control acts at once and shows it:** Detener dims its button while the recording saves, and Pausar changes the window the moment it is pressed: the dot turns amber and holds still, the timer dims, and "En pausa" shows beside it (the pill keeps the pause icon). A paused window never closes; the person resumes from it. **Abrir** brings the meeting forward in the app and the floating window steps aside at once; it comes back when the person leaves the app view (the panel hides or loses focus) or from the menu bar item.

**Actualizar resumen** shows its progress: a bar and the stage in words ("Enviando el texto al motor…", "Esperando la respuesta del motor…", "Comprobando las fuentes…", "Parte 2 de 3…", "Uniendo las partes…"). The stages come from the work itself, never from a timer. If it fails, the bar gives way to "No se pudo actualizar el resumen." and **Reintentar**.

## 4. The Meetings section

**Left column, like Obsidian's file explorer**
- **En curso**: the meeting being recorded, always on top.
- **Recientes**.
- **Carpetas**: the user's own tree, any depth, by project, client, person or anything else. Drag meetings and folders to move them. New meetings land in "Recientes" until the user files them. (Later: the app suggests a folder from the topic.)
- **Etiquetas**: the user's tags; click one to filter.
- The same column can show the meetings **by date** instead (a small sort icon at the top).

**Top: one search box**, "Busca por tema, persona o frase". It finds by meaning, not only exact words: "cuándo lanzamos" finds "el lanzamiento queda para el 15 de enero". A funnel icon opens filters: folder, tag, person, date range. The search index is built on this device with a small embedding model and kept in the vault; it never goes to the AI engine.

**Right of the search: the tool controls**, the same as every tool: the detection state, the quick start switch, the power button (detection on or off), and **● Grabar**.

**Dashboard** (when no meeting is open). Each section folds and unfolds with its chevron and shows its count; the app remembers which are folded.
- **Hoy**: today's meetings.
- **Pendientes de tus reuniones**: open tasks from every meeting, with the meeting they come from; check them here.
- **Esta semana**, then older weeks.
- A small dot marks a meeting that waits for the user, for example "2 voces sin nombre".

**Locked**: when the vault is locked, the section shows only "Reuniones protegidas" and a Touch ID button, centered in the area both ways.

**The left column folds.** A panel icon at the left of the search box hides and shows the column (it slides over the motion time, takes no focus while hidden, and has a tip and an accessible name). The app remembers the choice in this browser, as a per-viewer convenience.

**A title waits for a yes.** Until the person confirms a title, a small spark beside the meeting in the lists says "Un título sugerido espera tu sí".

## 5. Shared screens

When someone shares a screen, the transcript shows a line "Laura comparte su pantalla · 12:38" with a picture of the content, and a new picture each time the content changes (a new slide, a new page). In the summary, an item that comes from that moment shows the picture under it. Click a picture to see it large.

What is kept and what is not:
- **Kept:** the shared content only, cut to its area (the participant strip around it is left out), and only when it changes.
- **Never kept:** camera tiles, the speaker view, the gallery, and a share that shows the meeting app itself.
- **Which programs:** Microsoft Teams, Google Meet and Zoom, as desktop apps and in a browser (Chrome, Safari, Firefox, Edge, Brave, Arc). The app finds the call window by its program and its title, in English and Spanish, and never reads the main window of Teams with its chats. In Teams the window also holds the chat and the roster, so a frame with their words, a face or a tile grid is dropped whole, and only the stage is cut.
- How the app tells them apart, on the device and with macOS's own tools: the meeting app's share layout, face detection (a frame that is mostly faces is dropped) and text detection (slides and documents are mostly text). A frame in doubt is dropped.
- Pictures are stored as WebP (a standard format every platform and webview reads), encrypted in the vault like the text, are never sent to the AI engine, and go with the meeting when it is deleted or reduced to its summary.

## 6. A live meeting in the app

It uses the whole window and grows with it.
- **Top line**: back to Reuniones, red dot, app and timer, folder, tags, and the icons Marcar, Pausar and **Detener**.
- **Suggested title**: under the top line, once the summary has one, "Título sugerido: …" with **Aceptar** and **Editar**. Aceptar gives the meeting that title; Editar opens the title in place with the proposal in it. The summary never sets the title by itself, and a title the person typed is never offered a replacement.
- **Two panes** with a draggable divider. They take the height that is left in the window, so the page never scrolls: each pane scrolls inside itself. The transcript is on the left (speaker labels as in the floating window, "Escuchando…" at the bottom); on the right two tabs share the column: **Resumen** (the running summary as a document: Acuerdos, Pendientes, Preguntas, with the progress of "Actualizar resumen" above it) and **Notas**, where the user writes during the meeting and which takes the whole height of the column.
- **Status line** under "Escuchando…": why shared screens and names are read, or not ("Pantalla: siguiendo la ventana de Teams", "esperando el permiso de Grabación de pantalla", "no encuentro la ventana de la llamada", "apagado en Ajustes"). It shows a program's name and a state, never content. When the permission is missing it offers **Abrir Ajustes** at Screen Recording.
- **Microphone**: pressing Grabar the first time makes the app itself ask for the microphone. If it was refused, the warning "Falta el permiso del micrófono" has **Abrir Ajustes** at the microphone list (also in the floating window).

## 7. A past meeting

A document, in the style of Obsidian with a rich text editor.
- **Title**, editable. Under it, while the title is still the automatic one, "Título sugerido: …" with **Aceptar** and **Editar** (Editar puts the proposal in the title for the person to change). A title the person typed is never replaced.
- **Properties** in small type: date and length, people, folder, tags (with "+"). Change any of them in place.
- **The summary as editable text**: Decisiones, Pendientes (a task list with owner and date), Preguntas abiertas, Puntos clave. Each item has a small source marker; hovering shows the lines it comes from, and "Ver en la transcripción" opens them. The user edits the summary freely; the model never overwrites the user's edits ("Rehacer el resumen" asks first when there are edits).
- The whole view is as tall as the window. The library column and the document each scroll inside their own area, only when their content needs it, and end in a short fade over a little room, so the last line stops cleanly.
- **Notas**: the user's own text, never touched by the model.
- **Transcripción**: a side panel opened from the top right, next to the document, so both read together.
- **"…" menu**: Copiar resumen; Exportar (Markdown, PDF; says the file leaves the vault); Mover a carpeta; Quedarse solo con el resumen and Eliminar (both ask in place: "No se puede deshacer").

## 8. Naming voices

A voice the app does not know shows as "Persona 1" with a dashed outline. When the app has a proposed name, the transcript label shows that name at once, still dashed and with a small "?" (tip "Por confirmar"); a confirmed name shows plain. Click it: a small popover asks "¿Es Laura Méndez?" when the app read that name highlighted on the meeting screen while the voice spoke (Teams, Meet and Zoom, in the app or in a browser: the tile that the program rings, indigo in Teams, blue in Meet, green in Zoom, and the name written on it). The proof is text: how often the name was seen, and two things the voice said. **Sí** names it; **No** stops proposing that name; **Otro nombre** lets the user type it. Two voices given the same name become one. A named voice is known in later meetings, and stays on this device.

**Your own voice ("Tu voz").** The person can record their voice once (Ajustes → General → Tu voz → **Grabar mi voz**). The window is small and has one job. From top to bottom: the title "Tu voz"; one line of what it is for; the **Micrófono** choice with a small live level meter beside it; the text to read (in the language of the app, about 30 seconds) in a calm block; one progress element that shows only while recording ("Grabando", "12 / 30 s", one bar with a mark at the 10 s of speech that are enough, green once it is reached) and one status line; and the buttons. The input is never assumed: the list holds every input the device reports (names only) and **Predeterminado del sistema**; the last choice is kept per viewer on this device, and a chosen input that is gone is said so ("El micrófono que elegiste, X, no está conectado. Se usa el predeterminado del sistema.") and replaced by the default, never by another by guess. The microphone opens when the window opens, so the person sees the level before starting, and it opens once: only another choice or a new reading after a measure sets it up again. It closes with the window, or when the window stops asking for 10 s. Buttons: before, **Empezar**; while recording, **Cancelar** (drops everything and stays) and **Terminar** (enabled once there are 10 s of speech); after, **Listo** and the result, or **Repetir** with the reason (too little speech, no microphone, permission). Escape cancels a reading that runs and closes the window otherwise. Only the microphone is heard, through the same capture helper as a recording; the system asks for the microphone the same way **Grabar** does. The app measures how the voice sounds on this device, keeps only those numbers (the voiceprint) encrypted in the vault, and drops the audio at once. Too little speech is not kept. From then on a segment whose voice matches the print is labelled "Tú" on any channel, also when several people speak into one room microphone. Without a print, the microphone channel is "Tú" as before. **Volver a grabar** replaces the print, and the bin deletes it after an in-place question ("¿Borrar tu voz? … No se puede deshacer"). The print never leaves the device.

## 9. Settings

Two tabs at the top of the section, "Reuniones" and "Ajustes". Ajustes uses the tab bar of the app's Settings, with four sub-tabs: **General · Resúmenes · Modelos · Privacidad**. The panel has one fixed height and each tab scrolls inside it, under its edge. Rows are plain lines with hairlines, never boxes inside boxes; each tab opens with one sentence that says what it is for. Every option has an icon; every button has an icon. A control that is off says why in a tip (an `aria-disabled` option with a tip, never a dead end). Resúmenes has three sections that fold: Quién escribe los resúmenes and Tareas open at first, **Avanzado** closed at its end; Modelos has its own tab. **Preparar**, in the notice at the top of Resúmenes, opens the first steps at the step that waits.

| Tab | Row | Control | Why |
| --- | --- | --- | --- |
| General | Cuando empieza una reunión | Preguntar · Grabar automáticamente | decided calmly, once |
| General | Ventana flotante | three mode icons | the mode it opens in |
| General | Pantallas compartidas | switch | keep pictures of shared screens; never people |
| General | Modelos de pantalla | a row that opens only while Pantallas compartidas is on and its models are missing, with **Ir a Modelos** (opens the Modelos tab) | downloads live in one place |
| General | Proponer nombres de voces | switch | reads the highlighted name; that frame is dropped |
| General | Idioma de la reunión | Automático (español e inglés) · Español · Inglés · Dos idiomas (the user picks the pair) | the transcript is written only in these languages, never in another; the meeting keeps the language it starts in and changes only when the other one wins clearly twice in a row or on one long stretch; one language forces it |
| General | Idioma del resumen | Como se habló · Español · Inglés | transcription detects the language by itself |
| General | Tu voz | **Grabar mi voz** (then **Volver a grabar** and a bin with an in-place question) | meetings write "Tú" for the person's voice on any channel, also in a room with one microphone; only the voiceprint is kept, encrypted, on this device (section 8) |
| General | Palabras de tus reuniones | a field to add a word (Enter or **Añadir**), and the words as chips that each have a remove button; at most 60 words of 40 characters | names, products and terms that meetings say and a model hears wrong. One list in the vault, encrypted, used in two places only: Whisper's initial prompt (the words, short, as a hint to spell them) and the Formato prompt as context, with the rule "fix a misheard term only when the context makes it clear; never invent". No base list, no list for a field of work, no suggestion from a meeting and no text of a shared screen. It sits in General because it serves the transcript as much as the formatting |
| General | Voces conocidas | Administrar | rename or delete voices on this device |
| Resúmenes | QUIÉN ESCRIBE LOS RESÚMENES | ChatGPT · tu plan (green dot and **Conectado** with **Cerrar sesión**, or **Iniciar sesión**; **Cerrar sesión** is off with a tip while a task uses the plan), Copilot (**Aún no disponible** with its tip), each provider of Proxy that is set up, and **Agregar motor** (the engine window: plans, the catalog of Proxy, the form) | the engines that exist, in one place. One sign-in serves every task. The responsibility disclaimer of a plan shows in the sign-in window |
| Resúmenes | TAREAS | **Formato** and **Resumen**: three compact menus on one line (engine, model, effort; effort hides for a model that does not reason; a provider never used here asks its model in its own window), the description with "Sugerido: <model> · esfuerzo <nivel>", and an icon-only reset button (**Restablecer sugerido**, off with a tip when already on the suggestion). Under Resumen, indented: **Cada cuánto** (30 s · 1 min · 2 min · 5 min · 10 min · Personalizado · Desactivado; Personalizado opens a number with Minutos / Segundos, 30 s to 4 h; a warning shows under 5 min with a cloud engine), **Instrucciones del resumen** (**Editar**: a window with the editable text, **Restaurar original** and **Guardar**; the app always adds the transcript as data, the output format, the citations and the language) and **Si el motor no responde, usar este dispositivo** (switch, off with a tip until the local model is there) | each job has its own profile; the person always sees what the app would pick |
| Modelos | — | one row per model, names from the catalog (`models.rs`): Whisper large-v3 turbo, pyannote 3.0 · WeSpeaker ResNet34 · Silero VAD, Qwen3-VL 4B · YuNet, EmbeddingGemma 300M, Gemma 4 E4B (its compact version on a device with less memory). Each has its purpose, its size, and a second line with **En uso: …** or **Sin uso** (or Necesario / Opcional before the download) and the model name; at the end **Listo** with a bin (the row asks in place), **Descargar**, or a bar with percent, **Pausar** / **Reanudar** and **Cancelar** | the person sees what is downloaded, frees space and controls a large download. Whisper and the voice models are two downloads; recording needs both |
| Conexión | Salida | Directa · Otro dispositivo (pick it); each option has a tip in plain words. Without a paired device, Otro dispositivo is off with a tip and a note "Todavía no hay otro dispositivo emparejado" with a link that opens Dispositivos | the user's own network rules; disclaimer under it |
| Conexión | Probar conexión | button with icon | shows the engine answers before a meeting needs it |
| Privacidad | Ocultar si graban la pantalla | switch | protects content when another app captures the screen |
| Privacidad | Pedir Touch ID para abrir Reuniones | switch, and "Volver a pedir: al bloquear la pantalla · tras 10 min sin uso" | meetings stay closed when the user is away |
| Privacidad | Frase de recuperación | Crear frase | without it, a lost device loses the meetings |
| Privacidad | Guardar transcripciones | Siempre · 30 días · 7 días | after that only the summary stays |

### Engines in version 1

- **Con tu plan:** ChatGPT (Codex) and Copilot. The user signs in once inside the app: a device code for ChatGPT, GitHub sign-in for Copilot. No program to install. The token is kept in the Keychain and renewed by itself.
- **Tus proveedores: the same list as Proxy.** Meetings and Proxy share one list of providers in the providers module: a provider added in one appears in the other, with one key in the Keychain. "Agregar proveedor" shows the same catalog as Proxy's "Add a server" (Kimi, GLM, DeepSeek, Qwen, MiniMax, OpenRouter, Ollama, LM Studio, Vercel AI Gateway, Otro), plus Gemini, Anthropic and OpenAI, which this tool adds to that catalog. Among them, **Personalizado** (any service that speaks the OpenAI API, for example a company's own GLM). The form follows the Proxy "New server" form: Nombre, Dirección, Clave. The key is checked by itself when pasted (or with "Probar") and goes to the Keychain. **Modelo stays disabled until the key is checked**, then its list loads from the service. Guardar stays disabled until a model is chosen.
- **En este dispositivo:** Gemma 4 E4B, downloaded on demand.
- Every call goes over HTTPS from the app itself, through the existing providers module, directly or through another device. Nothing of the meeting is written to disk by any engine.
- A plan's token is not an official API; the provider can change or block it. The app says so next to "Con tu plan", with the same responsibility disclaimer as the Pass-through.
- Not in version 1: Claude through a Claude plan (only with an Anthropic key or OpenRouter).

### Model downloads and deletion

A download runs in the background of the app and can be **paused** (the unfinished `.part` file stays; **Reanudar** asks the host for the rest with `Range`, and the hash of the whole file decides at the end) or **cancelled** (the unfinished file is deleted; the row asks first when something was downloaded). Changing the engine never stops a download. **Eliminar** frees the disk: the row asks in place, says what it frees and, for a model in use, what stops working (formatting, the summary, its fallback, shared screens; for the transcription, that the person cannot record). All four requests are Local-only. Each profile shows its suggested model and effort, and the engine dialog lets a download pause and go on.

### The running summary

A setting decides when the summary updates by itself: **Desactivado** or a preset (30 s, 1, 2, 5 or 10 min), or **Personalizado** (a number with Minutos or Segundos, from 30 s to 4 h). The value is saved in seconds; a file saved in minutes reads as the same time in seconds. With a cloud engine, an interval under 5 min warns in plain words that more requests go out. "Actualizar resumen" (the icon in the floating window and in the live view) and the end of the meeting update it with either choice, so "on demand" and "only at the end" are not options of their own: they are what Desactivado does. A file saved with the old words reads as the nearest interval (5 and 10 min as they were; the other two as Desactivado). The user weighs how much of their plan or key it uses.

## What is not in version 1

- Links between meetings, and folder suggestions by the agent.
- Sharing a meeting with another device or the team.
- "Te están preguntando a ti" during the meeting.
- Devices other than Apple silicon with macOS 14.2 or later.
