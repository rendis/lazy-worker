<p align="center">
  <img src="src-tauri/icons/icon.png" width="76" height="76" alt="Lazy Worker icon">
</p>

<h1 align="center">Lazy Worker</h1>

<p align="center">
  <strong>Control your devices, route your AI tools, and work without limits.</strong><br>
  Mac, Windows and Ubuntu devices that use each other over SSH, AI apps with your own keys, power tools, boards, and encrypted local meeting notes — with no accounts and no cloud servers.
</p>

<p align="center">
  <a href="#install"><img src="https://img.shields.io/badge/Download_for_macOS-111315?style=for-the-badge&logo=apple&logoColor=white" height="44" alt="Download for macOS"></a>
  <a href="#windows-11"><img src="https://img.shields.io/badge/Download_for_Windows_11-0067C0?style=for-the-badge" height="44" alt="Download for Windows 11"></a>
  <a href="#ubuntu-2604"><img src="https://img.shields.io/badge/Download_for_Ubuntu_26.04-E95420?style=for-the-badge&logo=ubuntu&logoColor=white" height="44" alt="Download for Ubuntu 26.04"></a>
</p>

<p align="center"><sub>Free &amp; open source (MIT) · macOS 12+ (Apple silicon &amp; Intel), signed &amp; notarized · Windows 11 and Ubuntu 26.04 (x64 &amp; ARM64), in testing · Meetings requires <!-- meetings-needs -->Ubuntu 26.04, or a Mac with Apple silicon and macOS 14.2 or later<!-- /meetings-needs --></sub></p>

<p align="center">
  <a href="https://rendis.github.io/lazy-worker/">Website</a> ·
  <a href="#the-four-pillars">Overview</a> ·
  <a href="#devices">Devices</a> ·
  <a href="#ai-apps--hub">AI apps &amp; Hub</a> ·
  <a href="#awake">Awake</a> ·
  <a href="#meetings">Meetings</a> ·
  <a href="#boards">Boards</a> ·
  <a href="#what-works-on-each-system">Systems</a> ·
  <a href="#privacy--architecture">Privacy</a> ·
  <a href="#install">Install</a> ·
  <a href="docs/user-guide.md">User guide</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/screens/home-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="docs/images/screens/home.png">
    <img src="docs/images/screens/home.png" width="960" alt="Lazy Worker Home dashboard showing active tools, today's meetings, open tasks, and online paired Macs">
  </picture>
</p>

<br>

## Why Lazy Worker exists

Working across Macs shouldn't require cloud relays, scattered API keys, or half a dozen fragile utilities:

- **Working across two Macs** means juggling screen sharing, AirDrop, SSH tunnels, and copy-pasted secrets.
- **AI coding tools** break on restricted networks or duplicate API keys across machines.
- **macOS** puts long builds to sleep or marks you away while you read.
- **Meeting tools** join calls as bots and upload your audio to third-party clouds.

Lazy Worker brings all four into **one calm, native macOS workspace** — sharing one encrypted SSH layer, one Keychain boundary, an in-app workspace search (`⌘K`), a global Quick launcher (`⌥Space`) that runs apps and actions from anywhere, and one Home view.

<br>

## The four pillars

<table>
  <tr>
    <td width="50%" valign="top">
      <a href="#devices"><img src="docs/images/screens/devices.png" width="100%" alt="Devices view controlling a paired Mac with remote tools, applications, actions, screen, files, and mailbox"></a>
      <h3>Devices — Peer-to-peer control &amp; App Mirror</h3>
      <p>Pair your Macs with a 6-digit SPAKE2 code over SSH (LAN or Tailscale). Run a single app from another Mac inside its own native window here, open its screen or scoped files, send ephemeral secrets via Mailbox, schedule actions, or grant a timed shell.</p>
      <p><a href="#devices">Details</a> · <a href="docs/user-guide.md#devices">Watch Miga clip →</a></p>
    </td>
    <td width="50%" valign="top">
      <a href="#ai-apps--hub"><img src="docs/images/screens/ai.png" width="100%" alt="AI apps view launching Claude App, Claude Code, and Codex with per-app route selectors across devices"></a>
      <h3>AI apps &amp; Hub — Multi-Mac AI routing &amp; gateways</h3>
      <p>Launch Claude Code, Codex, desktop apps, or custom CLI commands through local Keychain provider gateways or another Mac's Shared internet. Use Hub and Hub bridge so controlled Macs reach providers without keys ever leaving the host Mac.</p>
      <p><a href="#ai-apps--hub">Details</a> · <a href="docs/user-guide.md#ai-apps">Watch Miga clip →</a></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="#awake"><img src="docs/images/screens/awake.png" width="100%" alt="Awake view with Keep awake lid-closed controls and Appear active scheduling"></a>
      <h3>Awake — Stay awake &amp; active on your terms</h3>
      <p>Keep your Mac awake on charger, battery, or with the lid closed, tied to a timer or a running process. Optionally nudge the pointer while idle on a daily schedule so chats stay active — without recording keystrokes.</p>
      <p><a href="#awake">Details</a> · <a href="docs/user-guide.md#awake">Watch Miga clip →</a></p>
    </td>
    <td width="50%" valign="top">
      <a href="#meetings"><img src="docs/images/screens/meetings.png" width="100%" alt="Meetings view showing an encrypted meeting summary, source citations, tasks, and side-by-side transcript with captured shared screens"></a>
      <h3>Meetings — Built-in local encrypted notes</h3>
      <p>Optional on-device meeting companion: transcribes locally with Cohere Transcribe (no audio kept once a meeting is processed), separates voices, captures shared slides, writes cited summaries, and encrypts everything, with Touch ID or your password to open it if you want.</p>
      <p><a href="#meetings">Details</a> · <a href="docs/user-guide.md#meetings">Watch Miga clip →</a></p>
    </td>
  </tr>
</table>

<br>

## Devices

Control your other Macs over an end-to-end encrypted, multiplexed SSH link (`yamux`) — with zero cloud relays and per-device permissions enforced by the target Mac itself.

- **Single-app mirroring (App Mirror):** use one application from another Mac inside its own native window on this Mac — click, type, see its unread badge on a Dock icon named “App - device”, minimize it, or mark it to open with Lazy Worker. It gives way when you use that Mac and closes by itself after a while unused.
- **Screen, Files, Mailbox &amp; Ephemeral Secrets:** open macOS Screen Sharing over SSH, browse/transfer scoped folders (default `~/Lazy Worker`, read-only, 1 hour), or exchange texts, files, folders, and 10-minute in-memory secrets in Mailbox.
- **Remote tools, actions &amp; timed shell:** open a remote device window to control its tools, run saved actions once/daily/weekly, launch its Claude/Codex apps with its configured route, or grant a time-limited full shell (always turned on locally).
- **Zero-trust local authority:** pair with a one-time 6-digit SPAKE2 code never sent over the network, work seamlessly across networks via Tailscale, inspect every incoming request in the audit log, and cut all access with one click.

<details>
<summary>Full Devices capability list</summary>

- Turns on remote access with one button, allowing key-only SSH login (nothing is reachable beforehand). Turning it off preserves paired devices while blocking connections.
- Pairs two devices with a one-time 6-digit SPAKE2 code that is never transmitted over the network.
- Per-device permissions, set only at the host device: two shortcuts (**Messages only** and **Recommended**) or one switch per subsystem. Files and Terminal stay separate, each for a chosen time.
- **Mutual control**: one code pairs two devices, and one switch then lets each control the other, each with its own permissions.
- Opens a full Lazy Worker window for another device; every request executes on the target Mac and is verified there.
- Live online status with periodic checks, manual re-check, and clear state when a device turned remote access off or removed this Mac.
- Reaches paired Macs across networks automatically via Tailscale when both devices use it.
- Forgets a device on both sides (queues as pending if offline, with undo).
- Lists all applications on another Mac with search, pinned apps at the top, and live Dock badge counts; opens or quits apps remotely.
- Runs one application of another Mac in its own native window here (App Mirror), requiring local permission plus Screen Recording and Accessibility on the host. It yields to the person at the host, ends after 30 minutes unused (10 out of sight) and says why. Terminal apps require **Terminal** to be on. Optional **Prioritize smoothness when using applications** pauses AirDrop, Handoff, and Universal Control during a session.
- Opens Claude and Codex desktop apps on another Mac using that Mac's own **Open my apps** route configuration.
- Runs saved actions on another Mac and schedules them once, daily, or weekly.
- Shares files over SSH with progress and a Stop button; defaults to `~/Lazy Worker` (read-only, 1 hour) and lets the host pick other folders, whole disk, read/write, or custom duration.
- Bidirectional Mailbox for messages, pasted images, files, and compressed folders (saved to Downloads), plus in-memory secrets shown masked with a copy button that expire after 10 minutes.
- Opens macOS Screen Sharing tunneled over the encrypted SSH link; macOS still verifies the account password.
- Keeps an audit log of remote requests and provides an immediate cut-all-access switch.

</details>

<br>

## AI apps &amp; Hub

Keep using your AI coding tools cleanly across work and personal Macs without duplicating API keys or setting up manual proxies.

- **Open my apps:** one card per provider (Claude and Codex, each with an App row and a Code row, plus custom commands with your own name/icon), every row with its own route selector covering this Mac and every paired Mac — even turning a remote server on directly from the card.
- **Shared internet &amp; Provider gateways:** run an in-app HTTP/HTTPS forward proxy (strictly public ports 80/443 over SSH, never LAN/localhost) and local provider gateways (Kimi, OpenRouter, etc.) backed by the macOS Keychain, with a live 200-request in-memory monitor.
- **Hub &amp; Hub bridge:** a hub Mac shares its own servers — and bridges another controlled Mac's servers — to the Macs it controls. Connections are always initiated by the hub so controlled Macs never dial back, and API keys never leave the Mac that owns them.

<details>
<summary>Full AI apps &amp; Hub capability list</summary>

- Works by intent: **Open my apps** launches AI tools through the connection you choose; **Share** shares this Mac's connection and provider servers.
- Runs **Shared internet**, a built-in HTTP/HTTPS forward proxy bound to `127.0.0.1` with no extra software required.
- Serves only the paired devices that you let use your internet, carried over SSH, reaching public internet ports 443 and 80 only (never the host device or its local network).
- Shows active device count and live requests (last 200 kept in memory, cleared on stop).
- Adds provider servers (such as Kimi or OpenRouter) from a searchable list, storing API keys in the macOS Keychain.
- Host decides whether permitted paired devices can remotely toggle its Shared internet and provider servers.
- Route chip on every tool card lists local and paired servers, remembers your chosen route, starts stopped servers on demand, and explains if a route is unavailable.
- Launches Claude Code or Codex through another device's Shared internet with an ephemeral per-launch proxy key; detects installed tools automatically.
- Shows, copies, edits, or restores the exact command behind each tool, and supports custom tool commands (receiving `HTTPS_PROXY` when routed through Shared internet).
- **Hub:** shares enabled Shared internet and provider servers with every controlled device (with per-device exclusions); hub-initiated tunnels ensure keys stay on the hub.
- **Hub bridge:** lets one controlled device use the Shared internet or provider server of another controlled device, with all connections initiated by the hub and keys staying on the serving device.

</details>

> Lazy Worker lets one of your devices reach the internet through another device you own (Shared internet). Use it only where you are allowed to. You are responsible for following the rules of any network, device, or organization you use it with.

<br>

## Awake

Two focused macOS power tools grouped under one view — each with its own timer, power switch, and Turn on at open toggle.

- **Keep awake:** wraps macOS `caffeinate` for charger-only or battery operation, optional screen-on and external-disk awake, closed-lid awake (admin-authorized once, auto-restored when stopped), and automatic stop on timer or when a chosen PID/app exits.
- **Appear active:** nudges the pointer briefly after 45 seconds of inactivity (waiting whenever you type or move the mouse, never recording keystrokes), with timer, process tracking, or daily schedules with several time ranges (a lunch break in between, or a range past midnight).

<details>
<summary>Full Awake capability list</summary>

- **Keep awake:** keeps the Mac awake on charger or always, can keep the display and external disks awake, can wake the screen on start, shows the exact command under Advanced, supports closed-lid sleep prevention (never, on charger, or always) while preserving pre-existing system settings, and auto-applies changes to a running session.
- **Appear active:** moves the pointer at most once every 45 seconds of idle time, waits while you actively use the Mac, keeps the Mac awake while running, supports timers, process-exit tracking (pick from list or enter PID), and daily schedules with several time ranges (including overnight ones). Requires Accessibility permission; records no keystrokes.

</details>

<br>

## Meetings

An optional, private meeting notebook built right in — no bots joining your calls and no audio kept once a meeting is processed.

- **No audio kept, no bot in the call:** captures the meeting app and microphone with WebRTC AEC3 echo cancellation, auto-detects Zoom, Meet, and Teams, and always asks before recording unless you opt in.
- **Local speech &amp; speaker recognition:** uses Cohere Transcribe 2.0 on your device, separates speakers, learns your voiceprint (**Your voice**), and lets you rename or merge voices across meetings. On Mac, Meetings checks overlapping voices again after you stop recording.
- **Live floating companion:** take notes or follow the live transcript and running summary in a transparent panel in three sizes (pill, standard, expanded) with one ⋯ menu, hidden during screen sharing.
- **Cited summaries &amp; encrypted library:** topics, people chips, source circles, and **Tasks** under who does each one, with what is on you first, written by your ChatGPT/Copilot plan (with quota tracking), your Claude plan through Claude Code, any OpenAI-compatible/BYOK provider, or your own Ollama or LM Studio — only text is sent, never images or audio. Meetings get a type, tags, and a folder by themselves (with Undo and **Reorganize**), search by meaning or words (`⌘K`), and show their tasks in Home.

<p align="center">
  <img src="docs/images/screens/floating.png" width="760" alt="Floating meeting window displaying live speaker-labeled transcript beside a running summary">
</p>

<details>
<summary>Full Meetings capability list</summary>

- Follows a meeting and writes it down on this device. Hears the meeting app and your microphone, tells voices apart, and keeps no audio once the meeting is processed. Requires <!-- meetings-needs -->Ubuntu 26.04, or a Mac with Apple silicon and macOS 14.2 or later<!-- /meetings-needs -->.
- Records a call in progress with one click, and asks for the audio source only when it sees no call or several. Notes-only mode works even without speech models.
- Asks before recording when Zoom, Meet, or Teams opens the microphone (a notice that closes by itself counts as "Not now"), or records automatically if you choose. Only the person at the device starts a recording.
- Previews the floating window with sample content before a call. Adjust transparency and text size, edit and highlight notes, or read the transcript and summary together. Pause, resume, and stop in all three sizes.
- Transcribes locally with Cohere Transcribe 2.0 (2.4 GB). Automatic detects Spanish or English. In **Two languages**, choose any pair of Spanish, English, Portuguese, French, German, Italian, Dutch, Polish and Japanese.
- Shows missing audio inline in the transcript, with a dismissible banner for long gaps, and lets you retry transcription during recording. **Record** says Preparing until the live view opens, and the spoken language stays locked while recording.
- Lists **Participants** alongside the summary and transcript. Search saved voices, enter a name, choose **That’s me**, or confirm a merge when one person appears twice.
- Captures shared screens cropped to their content area and only when they change. Never keeps faces, and never sends pictures to the AI engine.
- Writes a running summary and a final summary whose items link directly to the transcript lines they came from. Choose update frequency and summary language. Regenerate the summary beside the tabs (with another model if you like) or use **Process again**; each meeting lists its **Usage**.
- Supports ChatGPT or Copilot plans (choose model and reasoning effort separately for live text and summaries, view remaining quota and renewal date, and configure low-quota behavior), your Claude plan through your own Claude Code (summaries only), BYOK providers (including custom OpenAI-compatible endpoints), or a local on-device model.
- Mark important transcript lines live so the summary covers every marked line. Text correction runs once at the end of the meeting; turn on live correction to run it while you record.
- Types, tags, and folders by rule when a meeting ends (turn it off for one-tap suggestions); **Reorganize** proposes a new tree from your criteria and can be undone.
- Learns your voice from a short reading (**Your voice**); the voiceprint stays inside the encrypted store.
- Keeps favorites in the sidebar, organizes meetings in folders and tags, searches by meaning or words (`⌘K`), tracks tasks across meetings (completable from Home), copies summaries, and exports Markdown.
- Seals every meeting in one XChaCha20-Poly1305 encrypted vault with its key in the Keychain (the keyring on Ubuntu). If you turn it on, asks for Touch ID, or your fingerprint or password on Ubuntu, to open and locks with the screen or after 10 minutes idle. Restores via a 24-word BIP39 recovery phrase.
- Configurable retention: keep transcripts indefinitely or auto-remove transcripts and shared pictures after 30 or 7 days while keeping summaries and notes. **Delete the transcript** does the same for one meeting, permanently.
- Covers its windows while another app captures the screen, and never hides the macOS microphone indicator.
- Lets a paired device read your meetings only when the Meetings permission is explicitly enabled (off by default).

</details>

> You are responsible for how you record. Many places and workplaces require everyone's consent before a meeting is recorded, and signed-in AI plans have their own terms. Inform participants, follow applicable laws and policies, and use your plan only where its terms permit.

<br>

## Boards

<table>
  <tr>
    <td width="33%" valign="top"><a href="src/assets/clips/whiteboard-loop.mp4"><img src="src/assets/clips/whiteboard-poster.jpg" width="100%" alt="Watch Miga draw a diagram on a board and mark the screen"></a></td>
    <td width="33%" valign="top"><strong>Infinite boards</strong><br>Connect shapes, notes and images, then replay the diagram in creation order. Boards save automatically with local encryption.<p><a href="docs/user-guide.md#boards">Open the library →</a></p></td>
    <td width="33%" valign="top"><strong>Annotate screen</strong><br>Draw over an app or a selected area. Switch back to using the app and capture any marks you want to keep before discarding them.<p><a href="docs/user-guide.md#annotate-the-screen">Use screen annotations →</a></p></td>
  </tr>
</table>

<br>

## What works on each system

The Mac has every feature and Ubuntu does what the Mac does. Windows has part of it, and the rest is on the list below. [Every feature, system by system](docs/platforms.md) has the whole table.

<!-- platforms: written by `npm run docs:platforms` -->

One device controls and the other is controlled. This is how much of what two devices do together works today:

| | Mac is controlled | Windows is controlled | Ubuntu is controlled |
| --- | :-: | :-: | :-: |
| **A Mac controls** | 10 of 10 | 6 of 10 | 10 of 10 |
| **A Windows device controls** | 7 of 10 | Not yet | 7 of 10 |
| **An Ubuntu device controls** | 10 of 10 | 6 of 10 | 10 of 10 |

**What is pending.** All these features are pending on Windows. Ubuntu also lacks automatic separation of overlapping voices. Effort estimates are based on similar work on Ubuntu.

| On Windows | Effort | What it takes |
| --- | --- | --- |
| Turn handwriting into text | Low | Read it with the text recognizer of Windows. |
| Stay awake with the lid closed | Low | Change your power plan with your permission, and put it back at the end. |
| Glass window | Low | Windows 11 already gives this material to apps. |
| Files of another device | Low | Set which names and folders of Windows are never shared. The Mailbox already sends files over the same connection. |
| Record a call and notice that it started | Medium | Take the sound of one app and your microphone with the audio of Windows. The encrypted library comes with it. |
| Automatic separation of overlapping voices | Medium | Run the separation models locally and check who said what when several people speak at once. |
| Names and slides from the call window | Medium | Capture that window and read its text with what Windows offers. |
| Offer its own apps to other devices | Medium | List the installed apps, and open and quit them when another device asks. |
| Two Windows devices together | Medium | One of the two must accept the connection, with the SSH server that Windows offers. Tools, terminal, Mailbox, actions, internet and AI servers come with it. |
| Voice to text, voices and summaries | High | Run the models in a process with no network and no access to your files, and put them in the installer. |
| Screen and apps of another device | High | Show the picture of the other device, and share its own with its mouse and keyboard. |

<!-- /platforms -->

<br>

## Windows

Lazy Worker for Windows 11 is in the [downloads](#windows-11), and it is still being tested.

> **How far it has been tested.** Only on virtual machines so far: Windows 11 on ARM64, and the x64 version under the emulation of that same Windows. Nobody has run it on a physical PC yet, so several screens, a pen, sleep and a laptop battery are unknown. Opening Claude and Codex was tried without a real account, and with a stand-in for the provider. The installer has no Windows certificate, so Windows warns about it, and [Smart App Control](#windows-11) can block it. If you try it, [tell us what fails](https://github.com/rendis/lazy-worker/issues).

The Windows device opens the connection to your Mac or Ubuntu device, also when that one controls it. No port stays open on Windows, and **the other device needs its remote access on**.

It keeps the device awake, opens Claude and Codex with your own providers, draws on the screen, and shares tools, actions, terminal, mailbox and internet with your devices. The screen, the files and the app windows of a device, and recording meetings, are [pending](#what-works-on-each-system).

What it leaves out, and why: [Lazy Worker on Windows](docs/user-guide.md#lazy-worker-on-windows). Feature by feature, with what is still pending: [What works on each system](docs/platforms.md).

<br>

## Ubuntu

Lazy Worker for Ubuntu 26.04 is in the [downloads](#ubuntu-2604), and it is still being tested. It does what the Mac does, in both directions: an Ubuntu device and a Mac control each other, share internet, pass files, and open the screen and the applications of the other. It also records meetings, with every model on the device.

> **How far it has been tested.** Only on a virtual machine so far, on ARM64. The x64 package is built and installed automatically, and nobody has used it yet. A physical device, a graphics card, several screens, a touch screen, a pen and a real laptop lid are unknown. Opening Claude and Codex was tried without a real account, and with a stand-in for the provider. If you try it, [tell us what fails](https://github.com/rendis/lazy-worker/issues).

What is different there, because of the desktop:

- GNOME asks once before a shortcut, a screen or an application is shared, and each time a meeting looks at a window.
- Nothing can hide a window from someone else's capture, so the Quick launcher and the drawing bar show in a shared screen.

The rest is in [Lazy Worker on Ubuntu](docs/user-guide.md#lazy-worker-on-ubuntu).

<br>

## Shared across the whole workspace

Every pillar lives inside the same calm window:

<table>
  <tr>
    <td width="33%" valign="top"><strong>Menu bar &amp; Turn on at open</strong><br>Run selected tools together at launch or with one click. Close the panel and tools keep running in the menu bar.</td>
    <td width="33%" valign="top"><strong>Quick launcher (⌥Space) &amp; Search (⌘K)</strong><br>Press ⌥Space anywhere to launch AI apps, mirror or open remote apps across Macs, toggle tools, and run actions without opening the panel — or press ⌘K inside the app to jump to any control.</td>
    <td width="33%" valign="top"><strong>Hidden while sharing</strong><br>Hide the menu bar icon, the panel and live meetings automatically during screen sharing. The Quick launcher, drawing and boards stay available.</td>
  </tr>
  <tr>
    <td valign="top"><strong>Native light &amp; dark · EN &amp; ES</strong><br>Follows macOS appearance and language (English and Spanish), with resizable sidebar and icon-rail mode.</td>
    <td valign="top"><strong>Live bell &amp; built-in Guide</strong><br>The bell shows only active notices and updates. The built-in Guide plays Miga clips and walks through first steps.</td>
    <td valign="top"><strong>In-place updates</strong><br>Signed and notarized releases with Stable and Beta channels — switching back to Stable preserves your data.</td>
  </tr>
</table>

<p align="center">
  <img src="docs/images/hero.jpg" width="620" alt="Miga, Lazy Worker's clay wind-up helper, appears in the built-in Guide and User guide clips">
  <br>
  <sub>Meet <strong>Miga</strong>, the wind-up helper inside Lazy Worker's built-in Guide and <a href="docs/user-guide.md">User guide clips</a>.</sub>
</p>

<br>

## Privacy &amp; architecture

- **No account, no telemetry, no backend:** settings, vault data, and logs stay on your devices. A report of a problem goes only when you send it, and its record holds fixed words and numbers, never your content. The only external request Lazy Worker initiates on its own is checking GitHub Releases for updates.
- **Encrypted Meetings, no audio kept:** audio is encrypted with a key held only in memory and deleted once the meeting is processed; transcripts, summaries, notes, and voiceprints are sealed with **XChaCha20-Poly1305**, keyed in the macOS Keychain or the Ubuntu keyring, optionally behind Touch ID, a fingerprint or a password, and recoverable via a 24-word BIP39 phrase.
- **Peer-to-peer SSH everywhere:** all inter-device features run over key-only SSH + `yamux` after a 6-digit SPAKE2 handshake. Every app server binds to `127.0.0.1` only.
- **Strict permission boundaries:** Accessibility is requested only for Appear active and Hide while sharing; Screen Recording only for shared-slide capture or App Mirror; remote permissions are enforced locally on the target Mac.

<br>

## Install

No technical knowledge needed. Lazy Worker is in beta: there is no stable version yet, so these links download the newest beta, and the app keeps getting the next betas.

| Your device | Download |
| --- | --- |
| Mac with Apple silicon | [Lazy-Worker-apple-silicon.dmg](https://github.com/rendis/lazy-worker/releases/download/channel-beta/Lazy-Worker-apple-silicon.dmg) |
| Mac with Intel | [Lazy-Worker-intel.dmg](https://github.com/rendis/lazy-worker/releases/download/channel-beta/Lazy-Worker-intel.dmg) |
| Windows 11, most PCs (x64) | [Lazy-Worker-windows-x64-setup.exe](https://github.com/rendis/lazy-worker/releases/download/channel-beta/Lazy-Worker-windows-x64-setup.exe) |
| Windows 11 with an ARM processor | [Lazy-Worker-windows-arm64-setup.exe](https://github.com/rendis/lazy-worker/releases/download/channel-beta/Lazy-Worker-windows-arm64-setup.exe) |
| Ubuntu 26.04, most PCs (x64) | [Lazy-Worker-linux-x64.deb](https://github.com/rendis/lazy-worker/releases/download/channel-beta/Lazy-Worker-linux-x64.deb) |
| Ubuntu 26.04 with an ARM processor | [Lazy-Worker-linux-arm64.deb](https://github.com/rendis/lazy-worker/releases/download/channel-beta/Lazy-Worker-linux-arm64.deb) |

### macOS

1. **Check your Mac chip:** Apple menu → **About This Mac** (`Apple M…` = Apple silicon; `Intel` = Intel).
2. **Download the notarized installer** for it from the table.
3. **Install:** open the `.dmg` and drag **Lazy Worker** into **Applications**.
4. **Open:** launch **Lazy Worker** from Applications to run the short setup guide.

### Windows 11

1. **Check your processor:** **Settings → System → About → System type**. Take **ARM64** only if it names an ARM processor; every other PC takes **x64**.
2. **Download the installer** for it from the table and open it. It installs for you only, with no administrator.
3. **Pass the warning:** the installer has no Windows certificate yet, so Windows can say that it protected your PC. Select **More info**, then **Run anyway**, only if you downloaded it from this page.
4. **Open** Lazy Worker from the Start menu. It stays as an icon beside the clock and updates itself.

If **Smart App Control** is on, Windows blocks the installer and gives no way to allow a single app. Look in **Windows Security → App & browser control**. Do not turn it off just for Lazy Worker: wait for a version with a certificate.

What it does and does not do there: [Lazy Worker on Windows](docs/user-guide.md#lazy-worker-on-windows). To uninstall it: **Settings → Apps → Installed apps**.

### Ubuntu 26.04

1. **Check your processor:** **Settings → System → About → System Details**. Take **ARM64** only if it names an ARM processor; every other PC takes **x64**.
2. **Download the package** for it from the table. In **Files**, right-click it, choose **Open With… → App Center** and press **Install**: it asks for your password, and warns that the package comes from outside its catalog. A double click opens it as an archive instead.
3. **Open** Lazy Worker from the applications. It stays as an icon in the top bar and updates itself, with no password.

How it differs from the Mac, and how to uninstall it: [Lazy Worker on Ubuntu](docs/user-guide.md#lazy-worker-on-ubuntu).

### Install or update a Mac from Terminal

Verifies release checksums and Apple notarization, replaces any running copy cleanly, and preserves your data (`--dry-run` checks without installing):

```bash
curl -fsSL https://raw.githubusercontent.com/rendis/lazy-worker/main/scripts/install.sh | sh -s -- --beta
```

Once a stable version exists, leave out `-s -- --beta` to install only stable versions.

To check a download or install it from a terminal on any system: [Installation guide](docs/install.md).

### Let your AI agent install it

Paste this into your favorite AI agent, on a Mac, Windows or Ubuntu:

```text
Install Lazy Worker on this device.

Read the installation guide and follow the steps for the system you are on (macOS, Windows or Ubuntu):
https://raw.githubusercontent.com/rendis/lazy-worker/main/docs/install.md

Check the download as the guide says before you open it. If a check fails, stop and tell me.
Leave every password and permission to me. Tell me when Lazy Worker is open.
```

<br>

## Contributing &amp; docs

- [Installation guide](docs/install.md) — Install, check, update and remove it on each system, for people and AI agents.
- [User guide](docs/user-guide.md) — Walkthroughs with Miga clips for every feature, permissions, and updates.
- [System design](docs/design/README.md) — Device boundaries, meeting pipeline, voice matching, and vault design.
- [Development guide](docs/development.md) — Repo layout, local runs, builds, and releases.
- [Security](SECURITY.md) — How to report a vulnerability in private.
- [Contributing](CONTRIBUTING.md) — Workflow, verification checks, and the checklist for adding a new tool.
- [Issues](https://github.com/rendis/lazy-worker/issues) — Report a bug or suggest a capability.

<p align="center"><sub>Released under the <a href="LICENSE">MIT License</a>.</sub></p>
