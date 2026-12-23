// Lazy Worker landing page behavior:
// - Two-state color-scheme toggle synced with <meta name="color-scheme"> and storage events
// - Accessible pill tablists (pillars + download methods)
// - EN / ES language toggle
// - Clipboard copy for Terminal commands and AI Agent install prompt

const THEME_KEY = "lw-site-color-scheme";
const LANG_KEY = "lw-site-lang";

const translations = {
  en: {
    navPillars: "Workspace",
    navClips: "Clips",
    navSystems: "Systems",
    navPrivacy: "Privacy",
    navDownload: "Download",
    switchDark: "Switch to dark theme",
    switchLight: "Switch to light theme",
    heroBadge: "Open source for macOS, Windows and Ubuntu",
    heroTitle: "Control your devices, route your AI tools, and work without limits.",
    heroLead:
      "Mac, Windows and Ubuntu devices that use each other over SSH, AI apps with your own keys, power tools, boards, and encrypted local meeting notes — with no accounts and no cloud servers.",
    heroDownload: "Download for macOS",
    heroDownloadWindows: "Download for Windows",
    heroDownloadUbuntu: "Download for Ubuntu",
    ctaGithub: "Explore on GitHub",
    stat1Title: "Peer-to-peer Devices",
    stat1Desc: "6-digit SPAKE2 pairing, SSH + yamux, native App Mirror, Screen, Files & Mailbox.",
    stat2Title: "AI apps & Hub",
    stat2Desc: "Route Claude Code, Codex & provider gateways while keys stay in Keychain.",
    stat3Title: "Awake & Menu bar",
    stat3Desc: "Lid-closed awake, idle schedule, Quick start, ⌘K search, screen-share safe.",
    stat4Title: "Bonus: Local Meetings",
    stat4Desc: "On-device Whisper/Cohere notes, floating companion & Touch ID vault.",
    pillarsKicker: "Workspace",
    pillarsTitle: "Five tools. One quiet native app.",
    pillarsSub: "One encrypted SSH layer between your devices, keys that never leave their owner, and one search for everything.",
    tabMeetings: "Meetings",
    tabDevices: "Devices",
    tabAi: "AI apps & Hub",
    tabAwake: "Awake",
    tabBoards: "Boards",
    boardsHeading: "Think on an infinite board, or right over your screen.",
    boardsDesc: "Draw diagrams, collect notes and images, and mark any app while you explain it. Boards save by themselves, encrypted on your device.",
    boardsK1: "Infinite boards",
    boardsV1: "Shapes, connectors that follow them, notes, images and handwriting, kept in folders.",
    boardsK2: "Screen annotations",
    boardsV2: "Mark an area or the whole screen, switch back to your apps with one shortcut, and capture what you want to keep.",
    boardsK3: "Narration",
    boardsV3: "Replay a drawing, or a part of it, in the order you made it.",
    watchMiga: "Watch Miga clip (15 s)",
    meetingsHeading: "Private meeting notes, built right in when you need them.",
    meetingsDesc:
      "Optional on-device transcription and cited summaries on Apple silicon — captures call and mic audio with WebRTC AEC3, keeps no audio once the meeting is processed, and shields its floating panel during screen sharing.",
    meetingsK1: "On-device speech & voices",
    meetingsV1: "Whisper or Cohere Nano (switch mid-recording), speaker diarization, personal voiceprint, and a floating panel in three sizes.",
    meetingsK2: "Shared slides, never faces",
    meetingsV2: "Crops shared screens only when they change; images stay strictly local.",
    meetingsK3: "Your AI engine & encrypted vault",
    meetingsV3: "Topics, people chips, source circles and tasks from a ChatGPT/Copilot plan, BYOK provider, or local LLM; types, tags and folders by themselves. Sealed with XChaCha20-Poly1305, Touch ID & BIP39 recovery.",
    devicesHeading: "Control your other devices over zero-server SSH.",
    devicesDesc:
      "Pair devices with a one-time 6-digit SPAKE2 code over LAN or Tailscale. No relays, no password logins, and every permission is enforced locally by the host device.",
    devicesK1: "Native App Mirror",
    devicesV1: "Run a single app from another Mac inside its own native window here, with its Dock badge and Quick start. It yields when you use that Mac and closes by itself when idle.",
    devicesK2: "Screen, Files & Mailbox",
    devicesV2: "SSH-tunneled Screen Sharing, time-scoped folder access, and a Mailbox with 10-minute in-memory Secrets.",
    devicesK3: "Actions, shell & kill switch",
    devicesV3: "Scheduled remote actions, locally-granted timed shell, per-subsystem access levels, and an audit log.",
    aiHeading: "Route Claude Code, Codex, and API keys across your devices.",
    aiDesc:
      "Launch AI desktop and CLI apps locally or through another paired Mac's connection and provider gateways — keys stay sealed in their owner's Keychain.",
    aiK1: "Per-app route selector",
    aiV1: "One card per provider with App and Code rows, plus custom commands, each switched between local and paired servers on demand.",
    aiK2: "Built-in Shared internet",
    aiV2: "127.0.0.1 HTTP/HTTPS forward proxy over SSH limited to public ports 80 & 443, with a live 200-request view.",
    aiK3: "Provider gateways & Hub bridge",
    aiV3: "Share Kimi, OpenRouter, or other providers from a hub device — or bridge across controlled devices without dialing back.",
    awakeHeading: "Stay awake and active on your own schedule.",
    awakeDesc:
      "Keep long builds running — even with the lid closed — and prevent idle away status without recording a single keystroke.",
    awakeK1: "Keep awake",
    awakeV1: "Charger-only or battery mode, screen and external disk awake, and safe closed-lid mode that restores your system setting.",
    awakeK2: "Tied to processes & timers",
    awakeV2: "Run indefinitely, for a set time, or until a chosen app or PID exits.",
    awakeK3: "Appear active",
    awakeV3: "Brief pointer nudge after 45 s idle, daily overnight-capable schedules, pauses while you type.",
    liveKicker: "Live companion",
    liveTitle: "Follow the call. Stay invisible on screen shares.",
    liveDesc:
      "A compact floating panel shows speaker-labeled transcript beside a running summary and formatted notes. Adjust transparency across three sizes — it shields itself automatically whenever another app records your screen.",
    liveP1: "Live split view",
    liveP2: "Formatted notes",
    liveP3: "Capture-shielded",
    liveP4: "Sample preview",
    clipsKicker: "Meet Miga",
    clipsTitle: "Before & after, in 10 seconds.",
    clipsSub:
      "Miga is the wind-up helper built into Lazy Worker's in-app Guide. Press play on any clip to see the desk without the tool, then with it.",
    clipMeetingsDesc: "Local notes, voices, and shared slides — zero call bots.",
    clipDevicesDesc: "Apps, files, screen, and secrets across devices over SSH.",
    clipAiDesc: "Reach Claude Code, Codex & providers through your own device.",
    clipAwakeDesc: "Keep long jobs running and stay active on your schedule.",
    clipLauncher: "Quick launcher",
    clipLauncherDesc: "Find and run anything from any app with ⌥Space.",
    clipBoards: "Boards",
    clipBoardsDesc: "Draw on an infinite board, or directly over your screen.",
    privKicker: "Architecture & privacy",
    privTitle: "Built like local infrastructure, not a cloud wrapper.",
    privSub:
      "Rust core (Tauri) with native Swift helpers for virtual-display App Mirror, macOS audio capture, speaker diarization, and screen classification.",
    privC1Title: "Encrypted local vault",
    privC1: "Meeting transcripts, summaries, notes, and voiceprints are encrypted on disk with a Keychain key, Touch ID unlock, and 24-word recovery phrase. Audio is deleted once the meeting is processed.",
    privC2Title: "Direct device-to-device transport",
    privC2: "One-time 6-digit SPAKE2 verification never crosses the network. Every remote tool, file transfer, mailbox message, and mirrored window runs over key-only SSH.",
    privC3Title: "Loopback-only & local authority",
    privC3: "Internal proxies and gateways bind exclusively to loopback. Origin is derived from the window label, and sensitive powers (Screen, Files, Shell, Recording) are enabled only locally.",
    privC4Title: "Nothing phoning home",
    privC4: "No sign-up, no analytics, no relay server of ours. The only automatic network request Lazy Worker makes is checking GitHub Releases for signed, notarized updates.",
    dlTitle: "Download Lazy Worker",
    dlChangelog: "Release notes",
    dlTabCli: "Terminal",
    dlTabAgent: "AI Agent",
    ctaSilicon: "Download for Apple Silicon",
    ctaIntel: "Download for Intel",
    betaText: "There is no stable version yet, so these links download the newest beta, and the app keeps itself up to date with the next ones.",
    reqTitle: "Minimum Requirements",
    reqText: "macOS 12 (Monterey) or later (Apple Silicon or Intel). Meetings requires Apple Silicon and macOS 14.2 or later.",
    ctaX64: "Download for most PCs (x64)",
    ctaArm64: "Download for ARM",
    winPickTitle: "Which one is mine?",
    winPickText: "Almost every PC takes x64. Take ARM64 only if Settings → System → About → System type names an ARM processor. It needs Windows 11, installs for you only with no administrator, and updates itself.",
    winWarnTitle: "If Windows warns you",
    winWarnText: "The installer has no Windows certificate yet, so Windows can say that it protected your PC. Select More info, then Run anyway, only if you downloaded it from here. If Smart App Control is on, Windows blocks it and gives no way to allow a single app: do not turn it off just for Lazy Worker.",
    winTestedTitle: "How far it has been tested",
    winTestedText: "This version is in testing. So far it has only run on virtual machines (Windows 11 on ARM64, and x64 under emulation), never on a physical PC, and without a real Claude or Codex account. It does not record meetings.",
    winLink: "What it does on Windows",
    ubuntuPickText: "Almost every PC takes x64. Take ARM64 only if Settings → System → About → System Details names an ARM processor. It needs Ubuntu 26.04. In Files, right-click the package, choose Open With… → App Center and press Install: it asks for your password. After that Lazy Worker updates itself.",
    ubuntuTestedText: "This version is in testing. It does what the Mac does, meetings included, but so far it has only run on a virtual machine (ARM64), never on a physical PC, and without a real Claude or Codex account.",
    ubuntuLink: "What is different on Ubuntu",
    cliTitle: "Install or update from a terminal",
    cliOthers: "On Windows and Ubuntu:",
    cliVerifyTitle: "Automatic verification",
    cliVerifyText:
      "Detects Apple Silicon or Intel, verifies release SHA-256 checksums and Apple Developer ID notarization, and keeps all existing settings and data. Pass <code>--dry-run</code> to inspect without installing.",
    agentTitle: "Paste this into your favorite AI agent",
    copyPrompt: "Copy prompt",
    agentNoteTitle: "Safe by default",
    installGuide: "Installation guide",
    agentNoteText: "The same prompt works on Mac, Windows and Ubuntu. The agent follows the installation guide, checks the download before it opens it, and leaves every password and permission to you.",
    copy: "Copy",
    copied: "Copied",
    linkGuide: "User guide",
    linkDesign: "System design",
    linkReleases: "Releases",
    linkIssues: "Issues",
  },
  es: {
    navPillars: "Espacio",
    navClips: "Clips",
    navSystems: "Sistemas",
    navPrivacy: "Privacidad",
    navDownload: "Descargar",
    switchDark: "Cambiar a tema oscuro",
    switchLight: "Cambiar a tema claro",
    heroBadge: "Open source para macOS, Windows y Ubuntu",
    heroTitle: "Controla tus dispositivos, rutea tus apps de IA y trabaja sin límites.",
    heroLead:
      "Dispositivos con Mac, Windows y Ubuntu que se usan entre sí por SSH, apps de IA con tus propias claves, herramientas de energía, pizarras y notas de reuniones cifradas en el dispositivo — sin cuentas ni servidores en la nube.",
    heroDownload: "Descargar para macOS",
    heroDownloadWindows: "Descargar para Windows",
    heroDownloadUbuntu: "Descargar para Ubuntu",
    ctaGithub: "Explorar en GitHub",
    stat1Title: "Dispositivos punto a punto",
    stat1Desc: "Emparejamiento SPAKE2 de 6 dígitos, SSH + yamux, App Mirror, Pantalla, Archivos y Buzón.",
    stat2Title: "Apps de IA y Hub",
    stat2Desc: "Rutea Claude Code, Codex y gateways sin sacar tus llaves del Keychain.",
    stat3Title: "Despierto y barra de menú",
    stat3Desc: "Tapa cerrada, horario diario, Inicio rápido, búsqueda ⌘K y oculto al compartir.",
    stat4Title: "Extra: Reuniones locales",
    stat4Desc: "Notas con Whisper/Cohere en tu dispositivo, panel flotante y bóveda con Touch ID.",
    pillarsKicker: "Espacio de trabajo",
    pillarsTitle: "Cinco herramientas. Una sola app nativa y silenciosa.",
    pillarsSub: "Un único túnel SSH cifrado entre tus dispositivos, claves que nunca salen de su dueño y una sola búsqueda para todo.",
    tabMeetings: "Reuniones",
    tabDevices: "Dispositivos",
    tabAi: "Apps de IA y Hub",
    tabAwake: "Despierto",
    tabBoards: "Pizarras",
    boardsHeading: "Piensa en una pizarra infinita, o directo sobre tu pantalla.",
    boardsDesc: "Dibuja diagramas, junta notas e imágenes y marca cualquier app mientras la explicas. Las pizarras se guardan solas, cifradas en tu dispositivo.",
    boardsK1: "Pizarras infinitas",
    boardsV1: "Figuras, conectores que las siguen, notas, imágenes y escritura a mano, ordenadas en carpetas.",
    boardsK2: "Anotaciones en pantalla",
    boardsV2: "Marca una zona o toda la pantalla, vuelve a tus apps con un atajo y captura lo que quieras guardar.",
    boardsK3: "Narración",
    boardsV3: "Reproduce un dibujo, o una parte, en el orden en que lo hiciste.",
    watchMiga: "Ver clip de Miga (15 s)",
    meetingsHeading: "Notas privadas de reuniones, incluidas cuando las necesites.",
    meetingsDesc:
      "Transcripción local opcional y resúmenes con citas en Apple silicon — captura audio con WebRTC AEC3, no guarda audio una vez procesada la reunión y oculta su panel flotante al compartir pantalla.",
    meetingsK1: "Voz y transcripción en el dispositivo",
    meetingsV1: "Whisper o Cohere Nano (cambia de modelo mientras graba), separación de hablantes, huella de tu voz y panel flotante en tres tamaños.",
    meetingsK2: "Pantallas compartidas, nunca rostros",
    meetingsV2: "Recorta diapositivas solo cuando cambian; las imágenes jamás salen del equipo.",
    meetingsK3: "Tu motor de IA y bóveda cifrada",
    meetingsV3: "Temas, etiquetas de personas, círculos de fuente y tareas con un plan de ChatGPT/Copilot, proveedor propio o LLM local; tipos, etiquetas y carpetas solos. Cifrado con XChaCha20-Poly1305, Touch ID y recuperación BIP39.",
    devicesHeading: "Controla tus otros dispositivos por SSH sin servidores intermedios.",
    devicesDesc:
      "Empareja dispositivos con un código SPAKE2 de 6 dígitos en red local o Tailscale. Sin relays, sin contraseñas abiertas y con cada permiso aplicado localmente por el dispositivo remoto.",
    devicesK1: "App Mirror nativo",
    devicesV1: "Usa una app de otro Mac dentro de su propia ventana nativa aquí, con su contador en el Dock e Inicio rápido. Cede cuando usas ese Mac y se cierra sola si no se usa.",
    devicesK2: "Pantalla, Archivos y Buzón",
    devicesV2: "Pantalla compartida sobre SSH, acceso acotado a carpetas y Buzón con Secretos en memoria por 10 minutos.",
    devicesK3: "Acciones, shell y corte inmediato",
    devicesV3: "Acciones remotas programadas, shell temporal aprobado localmente, permisos por módulo y registro de auditoría.",
    aiHeading: "Rutea Claude Code, Codex y llaves de API entre tus dispositivos.",
    aiDesc:
      "Abre apps de IA de escritorio o terminal en local o a través de la conexión y gateways de otro Mac emparejado — las llaves nunca salen del Keychain del equipo dueño.",
    aiK1: "Selector de ruta por app",
    aiV1: "Una tarjeta por proveedor con filas App y Code, más comandos propios, cada una entre servidores locales y remotos al instante.",
    aiK2: "Internet compartido integrado",
    aiV2: "Proxy HTTP/HTTPS en 127.0.0.1 sobre SSH limitado a puertos públicos 80 y 443, con vista en vivo de 200 peticiones.",
    aiK3: "Gateways de proveedores y puente Hub",
    aiV3: "Comparte Kimi, OpenRouter u otros proveedores desde un dispositivo hub — o puentea entre dispositivos controlados sin conexión inversa.",
    awakeHeading: "Mantente despierto y activo según tu horario.",
    awakeDesc:
      "Deja corriendo compilaciones largas — incluso con la tapa cerrada — y evita el estado ausente sin registrar una sola tecla.",
    awakeK1: "Mantener despierto",
    awakeV1: "Solo cargador o batería, pantalla y discos externos despiertos, y modo tapa cerrada seguro que restaura tu ajuste.",
    awakeK2: "Atado a procesos y temporizadores",
    awakeV2: "Corre sin límite, por tiempo fijo o hasta que cierre una app o PID.",
    awakeK3: "Aparentar actividad",
    awakeV3: "Breve movimiento tras 45 s de inactividad, horarios diarios que cruzan medianoche y pausa automática mientras escribes.",
    liveKicker: "Compañero en vivo",
    liveTitle: "Sigue la llamada. Invisible al compartir pantalla.",
    liveDesc:
      "Un panel flotante compacto muestra la transcripción por hablante junto al resumen en curso y notas con formato. Ajusta su transparencia en tres tamaños — se oculta solo cuando otra app captura tu pantalla.",
    liveP1: "Vista dividida en vivo",
    liveP2: "Notas con formato",
    liveP3: "Protegido en captura",
    liveP4: "Vista previa",
    clipsKicker: "Conoce a Miga",
    clipsTitle: "Antes y después, en 10 segundos.",
    clipsSub:
      "Miga es el ayudante mecánico de la Guía integrada en Lazy Worker. Dale play a cualquier clip para ver el escritorio sin la herramienta y con ella.",
    clipMeetingsDesc: "Notas locales, voces y diapositivas compartidas — sin bots.",
    clipDevicesDesc: "Apps, archivos, pantalla y secretos entre dispositivos por SSH.",
    clipAiDesc: "Usa Claude Code, Codex y proveedores desde tu propio dispositivo.",
    clipAwakeDesc: "Mantén procesos largos en marcha y activo según tu horario.",
    clipLauncher: "Buscador rápido",
    clipLauncherDesc: "Encuentra y ejecuta lo que necesites desde cualquier app con ⌥Espacio.",
    clipBoards: "Pizarras",
    clipBoardsDesc: "Dibuja en una pizarra infinita o directamente sobre tu pantalla.",
    privKicker: "Arquitectura y privacidad",
    privTitle: "Hecho como infraestructura local, no como un envoltorio en la nube.",
    privSub:
      "Núcleo en Rust (Tauri) con helpers nativos en Swift para App Mirror con pantalla virtual, audio de macOS, diarización y clasificación de pantallas.",
    privC1Title: "Bóveda local cifrada",
    privC1: "Transcripciones, resúmenes, notas y huellas de voz se cifran en disco con llave en Keychain, Touch ID y frase BIP39 de 24 palabras. El audio se elimina una vez procesada la reunión.",
    privC2Title: "Transporte directo entre dispositivos",
    privC2: "La verificación SPAKE2 de 6 dígitos nunca cruza la red. Herramientas remotas, archivos, buzón y ventanas espejo corren por SSH solo con llaves.",
    privC3Title: "Solo loopback y autoridad local",
    privC3: "Los proxies y gateways escuchan solo en loopback. El origen se deduce de la ventana y los permisos sensibles (Pantalla, Archivos, Shell, Grabar) solo se activan localmente.",
    privC4Title: "Cero llamadas a terceros",
    privC4: "Sin registros, sin analíticas y sin servidores relay nuestros. La única consulta automática de red es verificar actualizaciones firmadas en GitHub Releases.",
    dlTitle: "Descargar Lazy Worker",
    dlChangelog: "Notas de versión",
    dlTabCli: "Terminal",
    dlTabAgent: "Agente IA",
    ctaSilicon: "Descargar para Apple Silicon",
    ctaIntel: "Descargar para Intel",
    betaText: "Todavía no hay una versión estable: estos enlaces descargan la beta más nueva, y la app se actualiza sola con las siguientes.",
    reqTitle: "Requisitos mínimos",
    reqText: "macOS 12 (Monterey) o posterior (Apple Silicon o Intel). Reuniones requiere Apple Silicon y macOS 14.2 o posterior.",
    ctaX64: "Descargar para casi todos los PC (x64)",
    ctaArm64: "Descargar para ARM",
    winPickTitle: "¿Cuál es el mío?",
    winPickText: "Casi todos los PC usan x64. Elige ARM64 solo si Configuración → Sistema → Información → Tipo de sistema nombra un procesador ARM. Necesita Windows 11, se instala solo para ti sin pedir administrador y se actualiza sola.",
    winWarnTitle: "Si Windows te avisa",
    winWarnText: "El instalador aún no tiene certificado de Windows, así que Windows puede decir que protegió tu PC. Pulsa Más información y luego Ejecutar de todas formas, solo si lo descargaste de aquí. Si Smart App Control está encendido, Windows lo bloquea y no permite aceptar una sola app: no lo apagues solo por Lazy Worker.",
    winTestedTitle: "Hasta dónde se ha probado",
    winTestedText: "Esta versión está en pruebas. Hasta ahora solo se ha usado en máquinas virtuales (Windows 11 en ARM64, y x64 por emulación), nunca en un PC físico ni con una cuenta real de Claude o Codex. No graba reuniones.",
    winLink: "Qué hace en Windows",
    ubuntuPickText: "Casi todos los PC usan x64. Elige ARM64 solo si Configuración → Sistema → Acerca de → Detalles del sistema nombra un procesador ARM. Necesita Ubuntu 26.04. En Archivos, haz clic derecho en el paquete, elige Abrir con… → Centro de aplicaciones y pulsa Instalar: pide tu contraseña. Después Lazy Worker se actualiza sola.",
    ubuntuTestedText: "Esta versión está en pruebas. Hace lo mismo que en el Mac, también las reuniones, pero hasta ahora solo se ha usado en una máquina virtual (ARM64), nunca en un PC físico ni con una cuenta real de Claude o Codex.",
    ubuntuLink: "Qué cambia en Ubuntu",
    cliTitle: "Instalar o actualizar desde una terminal",
    cliOthers: "En Windows y Ubuntu:",
    cliVerifyTitle: "Verificación automática",
    cliVerifyText:
      "Detecta Apple Silicon o Intel, verifica checksums SHA-256 y notarización de Apple Developer ID, y conserva tus datos y ajustes. Agrega <code>--dry-run</code> para revisar sin instalar.",
    agentTitle: "Pega esto en tu agente de IA favorito",
    copyPrompt: "Copiar prompt",
    agentNoteTitle: "Seguro por defecto",
    installGuide: "Guía de instalación",
    agentNoteText: "El mismo prompt sirve en Mac, Windows y Ubuntu. El agente sigue la guía de instalación, verifica la descarga antes de abrirla y te deja a ti las contraseñas y los permisos.",
    copy: "Copiar",
    copied: "Copiado",
    linkGuide: "Guía de usuario",
    linkDesign: "Diseño del sistema",
    linkReleases: "Versiones",
    linkIssues: "Issues",
  },
};

const still = window.matchMedia("(prefers-reduced-motion: reduce)");

/** Fades the page from how it is to how `change` leaves it. */
function fade(change) {
  if (still.matches || !document.startViewTransition) change();
  else document.startViewTransition(change);
}

// 1. Two-state dark-mode toggle (modern-web-guidance: dark-mode-toggle)
const metaScheme = document.querySelector('meta[name="color-scheme"]');
const darkQuery = window.matchMedia("(prefers-color-scheme: dark)");

function getStoredScheme() {
  try {
    const val = localStorage.getItem(THEME_KEY);
    return val === "light" || val === "dark" ? val : null;
  } catch {
    return null;
  }
}

function applyScheme(value) {
  metaScheme.content = value ?? "light dark";
}

document.getElementById("theme-toggle")?.addEventListener("click", () => {
  const system = darkQuery.matches ? "dark" : "light";
  const current = getStoredScheme() ?? system;
  const target = current === "dark" ? "light" : "dark";
  try {
    if (target === system) localStorage.removeItem(THEME_KEY);
    else localStorage.setItem(THEME_KEY, target);
  } catch {}
  fade(() => applyScheme(target === system ? null : target));
});

window.addEventListener("storage", (event) => {
  if (event.key === THEME_KEY) applyScheme(getStoredScheme());
  if (event.key === LANG_KEY) applyLanguage(getInitialLanguage());
});

// 2. Reusable accessible tablists (pillars + download methods)
for (const root of document.querySelectorAll("[data-tabs]")) {
  const tablist = root.querySelector('[role="tablist"]');
  const tabs = [...root.querySelectorAll('[role="tab"]')];
  const panels = [...root.querySelectorAll(':scope > .tab-panels > [role="tabpanel"]')];

  function selectTab(nextTab, { focus = false, scroll = true } = {}) {
    const targetId = nextTab.dataset.panel;
    for (const tab of tabs) {
      const active = tab === nextTab;
      tab.setAttribute("aria-selected", String(active));
      tab.toggleAttribute("focusgroupstart", active);
      tab.tabIndex = active ? 0 : -1;
    }
    for (const panel of panels) {
      const active = panel.id === targetId;
      if (active) {
        panel.removeAttribute("hidden");
        panel.tabIndex = 0;
      } else {
        panel.setAttribute("hidden", "");
        panel.removeAttribute("tabindex");
        for (const vid of panel.querySelectorAll("video")) vid.pause();
      }
    }
    if (scroll) nextTab.scrollIntoView({ block: "nearest", inline: "nearest" });
    if (focus) nextTab.focus();
  }

  for (const tab of tabs) {
    tab.tabIndex = tab.getAttribute("aria-selected") === "true" ? 0 : -1;
    tab.addEventListener("click", () => selectTab(tab));
    // A link to the downloads opens the tab of the system that it names.
    for (const link of document.querySelectorAll(`[data-pick="${tab.id}"]`)) link.addEventListener("click", () => selectTab(tab));
  }

  // A visitor finds the download of their own system open. Android also says Linux.
  const system = /Windows/.test(navigator.userAgent) ? "windows" : /Linux/.test(navigator.userAgent) && !/Android/.test(navigator.userAgent) ? "ubuntu" : "";
  const own = tabs.find((tab) => tab.id === `dl-tab-${system}`);
  if (own) selectTab(own, { scroll: false });

  tablist?.addEventListener("keydown", (event) => {
    const index = tabs.indexOf(document.activeElement);
    if (index === -1) return;
    let next = index;
    if (event.key === "ArrowRight") next = (index + 1) % tabs.length;
    else if (event.key === "ArrowLeft") next = (index - 1 + tabs.length) % tabs.length;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = tabs.length - 1;
    else return;

    event.preventDefault();
    selectTab(tabs[next], { focus: true });
  });
}

// 3. Language toggle (EN / ES)
const HTML_KEYS = new Set(["cliVerifyText"]);

function getInitialLanguage() {
  try {
    const saved = localStorage.getItem(LANG_KEY);
    if (saved === "en" || saved === "es") return saved;
  } catch {}
  return navigator.language?.toLowerCase().startsWith("es") ? "es" : "en";
}

let currentLang = getInitialLanguage();

function applyLanguage(lang) {
  currentLang = lang === "es" ? "es" : "en";
  document.documentElement.lang = currentLang;
  const dict = translations[currentLang];
  for (const el of document.querySelectorAll("[data-i18n]")) {
    const key = el.dataset.i18n;
    if (!(key in dict)) continue;
    if (HTML_KEYS.has(key)) el.innerHTML = dict[key];
    else el.textContent = dict[key];
  }
  for (const btn of document.querySelectorAll("[data-set-lang]")) {
    btn.setAttribute("aria-pressed", String(btn.dataset.setLang === currentLang));
  }
}

for (const btn of document.querySelectorAll("[data-set-lang]")) {
  btn.addEventListener("click", () => {
    const lang = btn.dataset.setLang;
    try { localStorage.setItem(LANG_KEY, lang); } catch {}
    fade(() => applyLanguage(lang));
  });
}

applyLanguage(currentLang);

// Which device controls which: the page holds the answer of each pair, from scripts/site-platforms.mjs, and the style
// moves from one to the next.
const pair = document.getElementById("pair");
let counting;

/** The number of the ring goes from the one it shows to the new one. */
function countTo(target) {
  const shown = pair.querySelector(".ring strong");
  const start = Number(shown.textContent);
  cancelAnimationFrame(counting);
  if (still.matches || start === target) return void (shown.textContent = target);
  const began = performance.now();
  const step = (now) => {
    const part = Math.min(1, (now - began) / 450);
    shown.textContent = Math.round(start + (target - start) * (1 - (1 - part) ** 3));
    if (part < 1) counting = requestAnimationFrame(step);
  };
  counting = requestAnimationFrame(step);
}

/** The new words come in where the old ones leave. */
async function sayCount(words) {
  const count = pair.querySelector(".pair-count");
  const write = () => {
    for (const [index, lang] of ["en", "es"].entries()) count.querySelector(`[data-lang="${lang}"]`).textContent = words[index];
  };
  if (still.matches || !count.animate) return write();
  for (const running of count.getAnimations()) running.cancel();
  const out = count.animate({ opacity: [1, 0], translate: ["0 0", "0 -6px"], filter: ["blur(0)", "blur(4px)"] }, { duration: 140, easing: "ease-in" });
  await out.finished.catch(() => {});
  write();
  if (out.playState !== "finished") return;
  count.animate({ opacity: [0, 1], translate: ["0 6px", "0 0"], filter: ["blur(4px)", "blur(0)"] }, { duration: 260, easing: "ease-out" });
}

function showPair() {
  const [from, to] = ["from", "to"].map((side) => pair.querySelector(`[name="pair-${side}"]:checked`).value);
  const items = [...pair.querySelectorAll(".pair-item")];
  for (const item of items) {
    item.dataset.state = JSON.parse(item.dataset.pairs)[`${from}-${to}`];
    item.dataset.effort = JSON.parse(item.dataset.work)[`${from}-${to}`] ?? "";
  }
  const ready = items.filter((item) => item.dataset.state === "yes").length;
  pair.toggleAttribute("data-apart", ready === 0);
  for (const [index, part] of pair.querySelectorAll(".ring path").entries()) part.toggleAttribute("data-on", index < ready);
  countTo(ready);
  return ready === 0
    ? JSON.parse(pair.dataset.note)
    : [`${ready} of ${items.length} available today`, `${ready} de ${items.length} disponibles hoy`];
}
pair?.addEventListener("change", (event) => {
  void sayCount(showPair());
  if (still.matches) return;
  // The laptop that changed gives a small nod.
  event.target.closest(".pair-side")?.querySelector(".pc").animate(
    { scale: [1, 0.965, 1.012, 1] }, { duration: 520, easing: "cubic-bezier(0.3, 0.7, 0.3, 1)" });
});
// A browser can bring back the choice of the last visit.
if (pair) {
  const words = showPair();
  for (const [index, lang] of ["en", "es"].entries()) pair.querySelector(`.pair-count [data-lang="${lang}"]`).textContent = words[index];
}

// One group of the table is open at a time. The other folds up while it opens and takes what is below with it, at the same
// pace in every browser. A second click turns both around midway.
const groups = [...document.querySelectorAll(".fit-group")];
const moves = new Map();

function moveGroup(group, opening) {
  const summary = group.querySelector("summary");
  const from = group.offsetHeight;
  moves.get(group)?.cancel();
  group.open = true;
  group.toggleAttribute("data-closing", !opening);
  const to = opening ? group.offsetHeight : summary.offsetHeight + group.offsetHeight - group.clientHeight;
  group.style.overflow = "clip";
  const move = group.animate({ height: [`${from}px`, `${to}px`] }, { duration: still.matches ? 0 : 380, easing: "cubic-bezier(0.22, 0.9, 0.28, 1)" });
  moves.set(group, move);
  move.onfinish = () => {
    group.open = opening;
    group.removeAttribute("data-closing");
    group.style.overflow = "";
    moves.delete(group);
  };
}

/** Keeps a title that goes up with its group from leaving under the top bar. */
function keepInView(summary) {
  const over = summary.getBoundingClientRect().top - document.querySelector(".topbar").offsetHeight;
  if (over < 0) window.scrollBy({ top: over, behavior: "instant" });
  if (moves.size) requestAnimationFrame(() => keepInView(summary));
}

for (const group of groups) {
  // The browser closes the others of the same name at once, with no movement.
  group.removeAttribute("name");
  const summary = group.querySelector("summary");
  summary.addEventListener("click", (event) => {
    event.preventDefault();
    const opening = !group.open || group.hasAttribute("data-closing");
    for (const other of groups) if (other !== group && other.open && !other.hasAttribute("data-closing")) moveGroup(other, false);
    moveGroup(group, opening);
    if (opening) keepInView(summary);
  });
}

// 4. Copy buttons (Terminal commands & AI Agent prompt)
async function writeClipboard(text) {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.append(ta);
    ta.select();
    document.execCommand("copy");
    ta.remove();
  }
}

function flashLabel(el, copiedText, restoreKey) {
  if (!el) return;
  el.textContent = copiedText;
  window.setTimeout(() => {
    el.textContent = translations[currentLang][restoreKey];
  }, 1600);
}

for (const button of document.querySelectorAll("[data-copy]")) {
  button.addEventListener("click", async () => {
    await writeClipboard(button.dataset.copy);
    flashLabel(button.querySelector("span"), translations[currentLang].copied, "copy");
  });
}

const agentCopyBtn = document.getElementById("copy-agent-prompt");
agentCopyBtn?.addEventListener("click", async () => {
  const prompt = document.getElementById("agent-prompt")?.textContent ?? "";
  await writeClipboard(prompt);
  flashLabel(agentCopyBtn.querySelector("span"), translations[currentLang].copied, "copyPrompt");
});
