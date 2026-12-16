<p align="center"><img src="docs/images/hero.jpg" alt="Miga, a clay wind-up helper, stands on a workbench between a pointer, an espresso, an open padlock, and a toolbox."></p>

<h1 align="center">Lazy Worker</h1>

<p align="center"><strong>A toolbox for your Mac menu bar.</strong><br>
Small tools that keep locks and limits out of your way.</p>

<p align="center">
  <a href="https://github.com/rendis/lazy-worker/releases/latest"><img src="https://img.shields.io/badge/Download_for_macOS-c9603f?style=for-the-badge&logo=apple&logoColor=white" height="44" alt="Download for macOS"></a>
</p>

<p align="center"><sub>Free and open source · macOS 12 or later · Apple silicon and Intel</sub></p>

<p align="center">
  <a href="#tools">Tools</a> ·
  <a href="#what-each-tool-can-do">What each tool can do</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#features">Features</a> ·
  <a href="#install">Install</a> ·
  <a href="#privacy">Privacy</a> ·
  <a href="#contributing">Contributing</a> ·
  <a href="docs/user-guide.md">User guide</a>
</p>

<br>

## Why

Your Mac decides things for you. It falls asleep in the middle of a long job. Your chat marks you as away while you read. Your network blocks the AI service you need. A meeting ends and nobody wrote it down. The application you need is on your other Mac.

Lazy Worker gives you one small tool for each of these limits, and one place to run them all.

<br>

## Tools

Each tool does one job. Select a tool to watch Miga, the wind-up helper, show the desk without it, then with it.

<br>

<!-- Tool cards, three in a row. Add a cell for each new tool, and start a new row after the third. -->
<table>
  <tr>
    <td width="33%" valign="top">
      <a href="docs/user-guide.md#appear-active"><img src="src/assets/clips/activity-poster.jpg" width="100%" alt="Appear active: a scene from its clip"></a>
      <h3>Appear active</h3>
      <p>Moves the pointer briefly when your Mac is idle. Run it on a timer or a daily schedule.</p>
      <p><a href="docs/user-guide.md#appear-active">Watch it in the user guide →</a></p>
    </td>
    <td width="33%" valign="top">
      <a href="docs/user-guide.md#keep-awake"><img src="src/assets/clips/caffeinate-poster.jpg" width="100%" alt="Keep awake: a scene from its clip"></a>
      <h3>Keep awake</h3>
      <p>Keeps your Mac awake for a set time, while a process runs, or until you stop it.</p>
      <p><a href="docs/user-guide.md#keep-awake">Watch it in the user guide →</a></p>
    </td>
    <td width="33%" valign="top">
      <a href="docs/user-guide.md#ai-apps"><img src="src/assets/clips/proxy-poster.jpg" width="100%" alt="AI apps: a scene from its clip"></a>
      <h3>AI apps</h3>
      <p>Opens your AI tools through the connection you choose: a provider with your own key, or another of your devices when this one can't reach the service.</p>
      <p><a href="docs/user-guide.md#ai-apps">Watch it in the user guide →</a></p>
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <a href="docs/user-guide.md#meetings"><img src="src/assets/clips/meetings-poster.jpg" width="100%" alt="Meetings: a scene from its clip"></a>
      <h3>Meetings</h3>
      <p>Follows your meetings on this device: who said what, the shared screens, and a private summary. Needs Apple silicon and macOS 14.2.</p>
      <p><a href="docs/user-guide.md#meetings">Watch it in the user guide →</a></p>
    </td>
    <td width="33%" valign="top"></td>
    <td width="33%" valign="top"></td>
  </tr>
</table>

Beside the tools, [Devices](docs/user-guide.md#devices) lets you use your other devices from this one: their tools, applications, files and screen, over an encrypted link that each device controls.

<br>

## What each tool can do

This is the full list for each tool. The [user guide](docs/user-guide.md) shows how to use each item.

<!-- Capability list. Add one for each new tool, and one line for each new function. -->

**Appear active**

- Moves the pointer briefly after 45 seconds without input, and at most once every 45 seconds. It waits while you use the Mac.
- Keeps the Mac awake while it runs: on the charger only, or always, on battery too.
- Runs until you stop it, for a time you set, or while a process you choose stays open. Choose the process from a list or enter its PID.
- Runs on a daily schedule with a start and an end time. A schedule can span midnight.
- Shows the time left or the time elapsed in its header.
- Needs the Accessibility permission. It records no keystrokes.

**Keep awake**

- Keeps the Mac awake with the macOS `caffeinate` utility: only while the charger is connected, or always.
- Can keep the screen on.
- Under Advanced, can keep an external disk awake, turn the screen on at start, and show the command it runs.
- Keeps the Mac awake with the lid closed while it runs: never, only on the charger, or always. It detects a Mac that is already set that way.
- Runs until you stop it, for a set duration, or while a process you choose stays open. Choose the process from a list or enter its PID.
- Saves each change automatically and applies it to a running session.

**AI apps**

- Works by intent. **Open my apps** opens AI tools through the connection you choose. **Share with my devices** shares this device’s connection and AI servers.
- Share: runs Shared internet, an HTTP and HTTPS forward proxy inside the app. It needs no other software and listens on this device only.
- Share: serves only the paired devices whose access level allows Shared internet, over SSH. It reaches the public internet only, on ports 443 and 80, never this device or its network.
- Share: shows how many devices use it now, and each request as it arrives. It keeps the last 200 in memory and clears them when it stops.
- Share: says on each card how many of your devices get it.
- Share: adds a provider server, such as Kimi or OpenRouter, from one searchable list. Its key stays in the Keychain.
- Share: lets the person here decide whether a paired device whose access level allows it may turn its Shared internet and provider servers on or off.
- Open: gives each tool a card with a route chip that lists every server, on this device and on each paired device, and turns one that is off on from here.
- Open: keeps the chosen route, and says on the card where the tool leaves from, or why it cannot open now.
- Open: opens Claude Code or Codex through the Shared internet of another device, with a proxy key that only that launch has. It detects which tools are installed.
- Open: opens Claude or Codex straight from this device, as the desktop app or as the command-line tool.
- Open: shows the command behind each tool. You can copy it, edit it, or restore it.
- Open: runs commands of your own for other tools, each with a name and an icon. Through Shared internet, a command gets the proxy in `HTTPS_PROXY`.
- Hub: shares what it has on, its Shared internet and provider servers, with every device it controls, unless you keep something from one. The hub opens the connections, so the other device never connects back, and keys stay on the hub.
- Hub bridge: passes on what another device it controls has on, so one controlled device can use a provider server or Shared internet of another. The hub opens every connection, and the key stays on the device that serves it.

> Lazy Worker lets one of your devices reach the internet through another device you own (Shared internet). Use it only where you are allowed to. You are responsible for following the rules of any network, device or organization you use it with.

**Meetings**

- Follows a meeting and writes it down on this device. It hears the meeting app and your microphone, tells the voices apart, and keeps no audio. It needs an Apple silicon chip and macOS 14.2 or later.
- Records a call in progress with one click, and asks for the audio source only when it sees no call or several. Notes only works even without the speech models.
- Asks before it records when Zoom, Meet or Teams opens the microphone. A notice that closes by itself counts as "Not now". It can record automatically if you choose that. A Record button and a menu bar item start a recording at any time. Only the person at the device starts one.
- Previews the floating window with sample content before a call. Adjust transparency and text size, edit and highlight notes, or read the transcript and summary together.
- Pauses, resumes and stops a recording from the floating window in all three sizes.
- Transcribes locally with Whisper or Cohere Nano. Whisper downloads by itself; choose the other under Advanced mode. In automatic or two-language mode, Nano also needs Whisper.
- Shows gaps in a partial transcript and lets you retry transcription during recording.
- Lists participants alongside the summary and transcript. Search saved voices, enter a name, choose **That’s me** or confirm a merge when one person appears twice.
- Keeps favorites in the sidebar. Search unlocked meetings with **⌘K**, review sources beside the document and edit tasks across meetings. Complete a task directly from Home.
- Keeps the shared screens, cut to their area and only when they change. It never keeps people, and never sends pictures to the AI engine.
- Writes a running summary and a final summary whose items link to the lines they come from. Choose how often it updates, and its language.
- Uses the AI engine you choose: your ChatGPT or Copilot plan, a provider with your own key (the same list as AI apps, and a custom service that speaks the OpenAI API), or a model on this device. Only the text goes to a cloud engine, directly or through another of your devices.
- With a plan, you choose the model that writes and how much effort it uses, for the summaries and for the live text apart. The list comes from the service, with what each model costs.
- Shows how much of your plan is left and when it renews, and does what you choose when it runs low: nothing, a warning, or stop using it.
- Marks a line of the transcript as important while you listen. The summary covers every marked line.
- Learns your voice from a short reading (**Your voice**), so it tells you apart from someone else at your microphone. The voiceprint stays in the encrypted store.
- Opens each meeting as a document you can edit, with your own notes. Put meetings in folders and tags, search them by meaning or by words, and see the pending items of all of them.
- Copies a summary or exports a meeting as Markdown. Delete a meeting, or keep only its summary.
- Keeps every meeting in one encrypted store on this device, with its key in the Keychain. Touch ID opens it, it locks with the screen or after 10 minutes idle, and a 24-word recovery phrase restores it.
- Keeps transcripts indefinitely or removes them and shared pictures after 30 or 7 days. The summary and your notes remain.
- Covers its windows while another app captures the screen, and never hides the macOS microphone indicator.
- Lets a paired device read your meetings only with the Meetings permission, which is off by default.

> You are responsible for how you record. Many places and workplaces need everyone's consent before a meeting is recorded, and a plan you sign in with has its own terms. Tell the others, follow the law and the rules that apply to you, and use your plan only where its terms allow it.

**Devices**

See the [user guide](docs/user-guide.md#devices) for the steps.

- Turns on remote access with one button. It lets only keys log in over SSH, and nothing is reachable before that. Turning it off keeps the paired devices, which cannot connect until it is on again.
- Pairs two devices with a 6-digit code that works once. The code is never sent over the network. “Let another device control this one” lets another device control this one, and Connect a device controls another one.
- Gives each device one access level: Full control, Custom (a list you choose, by part of the app), or Paired only. Screen, Files, and Shell stay apart, turned on only at the device.
- Opens a window for another device. Every request runs there, and that device checks it.
- Shows whether each device is online, checks again every few seconds, and has a button to check one now. It says when a device removed this one or turned its remote access off.
- Shows the selected device beside the list when space allows, with shortcuts to its screen, files and mailbox when permitted.
- Reaches a device on another network through Tailscale when both use it. It learns that address by itself.
- Forgets a device on both sides. A device that is away waits as pending until the two meet again, and you can undo it.
- Lists every application of another device with a search, opens them, and keeps the ones you pin at the top. A row shows the count that the application's icon shows in the Dock there, such as unread messages.
- Uses one application of another device in a window of its own here: you see it, click, and type in it as if it ran here. Only the device itself allows it, and it needs Screen Recording and Accessibility there. Mark an application for Quick start to open it with Lazy Worker. Minimize the window to keep it in the Dock, where its icon shows that count.
- Opens the Claude and Codex desktop apps of another device as Open of Open my apps there does, with the internet of the device chosen there, and says on their row when one was already open. Quits an open application there from its row.
- Shares a terminal application that way only while Full shell is also on for that device. The window ends when the application quits there.
- Prioritize smoothness pauses AirDrop, Handoff, and Universal Control while such a window is open, when both devices have it on. It is off by default.
- Runs saved actions on another device, and schedules them once, daily, or weekly.
- Allows a full shell for a limited time, and only at the device that is shared. Pairing never turns it on.
- Shares files with another device. It starts with the folder `~/Lazy Worker`, read only, for one hour, and you can choose other folders or the whole disk, read and write, or another time. It sends and saves files over the same SSH connection, with progress and a Stop button. Only the device itself turns it on.
- Sends texts, files, and folders to another device, and receives its replies, in a mailbox. Only the device itself turns it on. Paste files and images too. Folders are compressed first, and received files go to your Downloads folder. Links in messages open in the browser.
- Sends a secret, such as an API key, through the mailbox. It stays in memory only, shows masked with a copy button, and expires after 10 minutes.
- Opens the screen or the files of another device from a button on its row. The screen uses macOS Screen Sharing, carried over the encrypted SSH link between the two devices. Only the device itself turns it on, offers right away to let the device that controls it open it, and macOS asks for the account password.
- Keeps a log of what other devices asked, and cuts all access at once.

**Every tool**

- Starts and stops from the panel or from the menu bar, and keeps running with the panel closed.
- Joins Quick start, which starts your selected tools together, by hand or when Lazy Worker opens.
- Shows a timer for its session and a short help clip.
- Has a card in Tools with its status, Quick start and power button. Pin a card to keep it at the front.
- Shows in the menu bar while it runs: the key of the icon turns terracotta.
- Lists in the bell only what is current: the newest version, a problem that is still there, and news you have not seen. Nothing needs to be cleared by hand.
- Finds every setting, tab and action from the search (**⌘K**) by the words its view shows, goes there and lights it.
- Has a tab in the Guide, the play button beside the bell: its clip, what it can do, and first steps that lead to the right place. A guided tour walks through every tab, and opens once on a new installation.
- Has its first steps on Home, checked as you do them: see what each tool does, choose who writes your summaries, record, mark Quick start, allow Accessibility, and pair a device.
- Updates in place, on the kind of updates you choose: Stable, or Beta for new features first. Choosing Stable again goes back to the newest stable version and keeps your data.
- Shows its category on its card in Tools. Tools groups the cards by category, by state, or by last use, and can show only the tools that are on. Pinned cards always show.

<br>

## How it works

<table>
  <tr>
    <td width="33%" valign="top">
      <h3>1 · Open</h3>
      <p>Click the wind-up key in your menu bar. Home shows active tools, recent meetings, open tasks and online devices.</p>
    </td>
    <td width="33%" valign="top">
      <h3>2 · Start</h3>
      <p>Open a tool from the sidebar or use Quick start to run your selected tools together.</p>
    </td>
    <td width="33%" valign="top">
      <h3>3 · Close</h3>
      <p>Close the panel. Tools keep running until you stop them or quit Lazy Worker.</p>
    </td>
  </tr>
</table>

<br>

## Features

Every tool gets the same support from the toolbox.

<table>
  <tr>
    <td width="33%" valign="top"><strong>Menu bar control</strong><br>Start and stop tools from the wind-up key. The panel can stay closed.</td>
    <td width="33%" valign="top"><strong>Quick start</strong><br>Select your usual tools once. Start them together with one click.</td>
    <td width="33%" valign="top"><strong>Starts with your Mac</strong><br>Open Lazy Worker at login and let it run Quick start for you.</td>
  </tr>
  <tr>
    <td valign="top"><strong>Hidden while sharing</strong><br>The icon and the panel disappear when you share your screen. Meetings can also hide while the screen is recorded.</td>
    <td valign="top"><strong>Your look and language</strong><br>Light or dark. English or Spanish. Or follow your system.</td>
    <td valign="top"><strong>Updates in place</strong><br>A new version appears in the menu. Restart to install it. Choose Stable or Beta.</td>
  </tr>
  <tr>
    <td valign="top"><strong>Notifications</strong><br>A bell shows what is new, with a soft sound and a macOS notification if you want them.</td>
    <td valign="top"><strong>A panel your size</strong><br>Make the panel larger, widen the sidebar, or fold it into icons. Lazy Worker remembers it.</td>
    <td valign="top"><strong>A guide inside</strong><br>The play button beside the bell shows each tool moving, what it can do, and its first steps.</td>
  </tr>
</table>

<br>

## Install

You need no technical knowledge. Follow these four steps.

1. **Find out which Mac you have.** Click the Apple logo in the top left corner of the screen and choose **About This Mac**.
   - If you see **Chip** and a name that starts with **Apple**, such as Apple M1, you have **Apple silicon**.
   - If you see **Processor** and a name with **Intel**, you have **Intel**.
2. **Download the installer for your Mac.**
   - [Download for Apple silicon](https://github.com/rendis/lazy-worker/releases/latest/download/Lazy-Worker-apple-silicon.dmg)
   - [Download for Intel](https://github.com/rendis/lazy-worker/releases/latest/download/Lazy-Worker-intel.dmg)
3. **Install it.** Open the file you downloaded. A window shows Lazy Worker and the Applications folder. Drag **Lazy Worker** onto **Applications**.
4. **Open it.** Open **Lazy Worker** from Applications. A short setup guide asks for your language and your look, and shows each tool. After that, the wind-up key in the menu bar opens the panel.

The wrong installer does no harm. macOS tells you that it cannot open the app, and you download the other one.

### Install or update from the Terminal

One command finds the build for your Mac, checks it, installs it, and opens it. Run the same command again to update.

```bash
curl -fsSL https://raw.githubusercontent.com/rendis/lazy-worker/main/scripts/install.sh | sh
```

For the newest beta:

```bash
curl -fsSL https://raw.githubusercontent.com/rendis/lazy-worker/main/scripts/install.sh | sh -s -- --beta
```

It checks that the download matches the checksum of its release and that Apple notarized it, quits a running Lazy Worker, and keeps your settings and data. `--dry-run` checks everything and installs nothing. The [script](scripts/install.sh) is short; read it before you run it.

### Let an AI agent install it

If you use an AI agent that can run commands on your Mac, such as Claude Code or Codex, give it this prompt:

```text
Install Lazy Worker on this Mac.

1. Run `uname -m`. `arm64` means Apple silicon. `x86_64` means Intel.
2. Download the installer for that Mac to a temporary folder:
   - Apple silicon: https://github.com/rendis/lazy-worker/releases/latest/download/Lazy-Worker-apple-silicon.dmg
   - Intel: https://github.com/rendis/lazy-worker/releases/latest/download/Lazy-Worker-intel.dmg
3. Run `spctl -a -t open --context context:primary-signature -vv <file>`. Go on only if the answer says "Notarized Developer ID".
4. Mount the file with `hdiutil attach`, copy "Lazy Worker.app" to /Applications with `ditto`, and unmount it with `hdiutil detach`.
5. Open the app with `open -a "Lazy Worker"`.

Tell me when the setup guide is on screen. Do not grant any permission for me.
```

Lazy Worker runs on macOS 12 or later. Meetings needs an Apple silicon chip and macOS 14.2 or later. Appear active and Hide while sharing need the Accessibility permission. The [user guide](docs/user-guide.md#accessibility) shows how to grant it.

<br>

## Privacy

- **No account.** Your settings stay on your Mac.
- **No keystrokes.** Appear active reads how long your Mac has been idle. It records nothing you type.
- **Your meetings stay on this device.** Meetings keeps no audio, encrypts everything it keeps, and sends only text to the AI engine you choose. It downloads its models only when you ask.
- **Your devices talk only to each other.** Everything between two paired devices goes over SSH, encrypted end to end, with no server of ours in between. Each device decides what the other may do, and keeps a log of what it asked.
- **Your traffic, your network.** Lazy Worker contacts GitHub Releases to check for updates. Shared internet carries traffic only while you run it, and only for the paired devices whose access level allows it, over SSH.

<br>

## Contributing

Bug reports, ideas for new tools, and pull requests are welcome. [Contributing](CONTRIBUTING.md) explains the workflow, the checks, and how to add a tool.

<br>

## Learn more

- [User guide](docs/user-guide.md) — Every tool, Quick start, permissions, and updates.
- [System design](docs/design/README.md) — Device boundaries, meeting processing, voice matching and storage.
- [Development guide](docs/development.md) — Project layout, local runs, builds, and releases.
- [Contributing](CONTRIBUTING.md) — Workflow, guidelines, and the checklist for a new tool.
- [Issues](https://github.com/rendis/lazy-worker/issues) — Report a problem or ask for a tool.

<br>

<p align="center"><sub>Released under the <a href="LICENSE">MIT License</a>.</sub></p>
