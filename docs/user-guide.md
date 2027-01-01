# User guide

- [Get started](#get-started)
- [Lazy Worker on Windows](#lazy-worker-on-windows)
- [Lazy Worker on Ubuntu](#lazy-worker-on-ubuntu)
- [Menu bar](#menu-bar)
- [Quick launcher](#quick-launcher)
- [Home](#home)
- [Boards](#boards)
  - [Annotate the screen](#annotate-the-screen)
- [Appear active](#appear-active)
- [Keep awake](#keep-awake)
- [AI apps](#ai-apps)
- [Meetings](#meetings)
- [Devices](#devices)
- [Security](#security)
- [Notifications](#notifications)
- [Hide while sharing](#hide-while-sharing)
- [Permissions and privacy](#permissions-and-privacy)
- [Updates](#updates)

## Get started

On first launch a short setup opens, one subject a step. The first step asks for your language and appearance, offers **Open Lazy Worker at login** (off for a new installation), shows the shortcut of the **Quick launcher** (`⌥Space` by default) with its keys: press it and the block answers that it works (change or remove it in **Settings → General**, no Accessibility needed, with suggested shortcuts and a check for conflicts), and on a beta says at its foot that you will also get the test versions (change it in **Settings → About**). Select **Continue** for **Meetings**, on a device that has it: **Tell me when a meeting starts** and **Record it automatically** (both on; a card counts down first, and you can cancel), and **Ask for Touch ID to open Meetings** (off: your meetings are always encrypted, so turn it on only if other people use the device). Next is **Keep awake**: **Turn on when Lazy Worker opens** (on by default: Keep awake turns on when the setup closes and every time Lazy Worker opens; turn it off to only keep the choices below), **For how long** (**No limit** preselected), **Keep the screen on** (off), **Stay awake** (**On charger** preselected) and **Stay awake with the lid closed** (**On charger** preselected; it asks for your administrator password once, after an explanation). Your choices are applied to **Awake** when the setup closes. The last step is **Permissions**: one row each for the microphone, system audio, screen recording, Accessibility and notifications, with what it is for and **Allowed** once it is. **Allow** lets macOS ask at once, since the row already says what it is for; nothing is asked by itself, **Continue** is always on, and you can do it later in **Settings → Permissions and privacy**. **Home** opens after it. Permissions you skipped are asked again where a tool needs them, such as the microphone and screen at the first meeting, and [Accessibility](#accessibility) when **Appear active** or **Hide Lazy Worker** asks for it.

On supported devices, the first screen has one row, **Tell me when a meeting starts**, on by default: Lazy Worker only asks and never records by itself. Turn it off there, or later in **Meetings**, and Lazy Worker keeps that choice when it opens again. Choose which tools turn on when Lazy Worker opens with the **At open** bolt in each row of **Home** (it is filled when it is on; the power switch at the edge of the row is the only switch), and start **Appear active** or **Keep awake** with a duration from their own views. No tour starts by itself: select the **Guide** button when you want one.

**Help**, in the sidebar above **Settings**, explains every task of every tool step by step, with pictures of the app that ring where to click. Search by keyword or expand a topic to see its articles. Select the topic again to collapse it. Inside an article, select a step heading to collapse or expand that step. Each article ends with what to do if something fails, related articles, and a button that takes you to that part of the app. Select **?** next to a view’s title to open its article, or type a few words in the **Quick launcher** to find one. Help opens on the last article you read.

The **Guide** (the play button beside the bell, in the title bar) is a short visit of the toolbox. It has one tab for **Meetings**, **Awake**, **AI apps**, **Devices**, **Quick launcher**, and **Boards**. Each tab plays the clip, says in one sentence what the tool is for, offers its first step, and shows three things it does, each with **Read more** to its Help article. **See everything in Help** opens Help. **Guided tour** walks through the tabs in order with **Back** and **Next**, and shows how far you are.

**Home** lists your first steps and checks each one when you have really done it: see what each tool does, choose who writes your meeting summaries, record your first meeting, mark what turns on when Lazy Worker opens, allow Accessibility, and pair another device. Select a step to go to its place. The list folds away when all are done, or when you select **Hide first steps**.

Drag an edge or a corner to resize the panel. Lazy Worker remembers the size you choose for the next launch. Drag the right edge of the sidebar to make it wider. Select the sidebar button next to the window controls to fold it into a rail of icons, and select it again to open it. In the rail, point to an icon to see its name. A dot on an icon still shows a tool that runs. You can also focus the sidebar edge with Tab and use the Left and Right arrow keys, Home, End, or Return. Lazy Worker remembers the width and whether the sidebar is folded.

In **Settings**, choose Light or Dark and English or Spanish, or leave either setting on System. For language, System uses your first supported preferred language and falls back to English.

## Lazy Worker on Windows

The Windows version is for Windows 11, and it is still being tested. [Download it here](../README.md#windows-11): most PCs take the **x64** installer, and a PC with an ARM processor takes **ARM64**. It installs for you only, with no administrator, and updates itself. This guide describes the Mac. On Windows the same tools work the same way, with the differences below.

**How far it has been tested.** Only on virtual machines so far: Windows 11 on ARM64, and the x64 version under the emulation of that same Windows. Nobody has run it on a physical PC yet, so several screens, a pen, sleep and a laptop battery are unknown. Opening Claude and Codex was tried without a real account, and with a stand-in for the provider. If you try it, [tell us what fails](https://github.com/rendis/lazy-worker/issues).

**When Windows warns or blocks it.** The installer has no Windows certificate yet. If Windows says that it protected your PC, select **More info**, then **Run anyway**, only if you downloaded it from the project. If **Smart App Control** is on, Windows blocks it and gives no way to allow a single app; do not turn it off just for Lazy Worker.

It keeps the device awake, opens Claude and Codex with your own providers, draws on the screen, and shares tools, actions, terminal, mailbox and internet with your devices. The screen, the files and the app windows of a device, and recording meetings, are not there yet. [What works on each system](platforms.md) lists every feature.

Every feature on each system, with what is still pending, is in [What works on each system](platforms.md), and in the app in **Help → What works on each system**.

Why it leaves something out, and what to do instead:

- **Being controlled.** See [Control a Windows device from a Mac](#control-a-windows-device-from-a-mac). A Windows device cannot control another Windows device yet.
- **Actions and Terminal.** They run in PowerShell there.
- **Screen, files and app windows.** They use parts of macOS on both sides. To send a file to a Mac, use the **Mailbox**.
- **Meetings.** You can record and transcribe calls on Mac and Ubuntu.
- **The lid.** Windows decides what closing the lid does: **Control Panel → Power Options → Choose what closing the lid does**.
- **The SSH client.** Lazy Worker connects with the SSH client of Windows. Most devices have it. Where it is missing, **Connect a device** explains it and installs it from Windows Update, and Windows asks for an administrator.
- **A shared screen.** The windows of Lazy Worker stay out of a recording or a shared screen, but your drawings and boards show in it.

To uninstall it, open **Settings → Apps → Installed apps** in Windows, find Lazy Worker and choose **Uninstall**. Your settings, boards and paired devices stay for the next time, unless you mark **Delete the application data**.

Shortcuts on Windows: `Alt+Shift+Space` opens the Quick launcher, `Ctrl+K` searches in the panel, and `Alt+Shift+D` draws on the screen. In the drawing bar, hold `Alt` to see the letter of each button.

In the app, **Help → Lazy Worker on Windows** tells how to use it there, and **Help → What Windows does not do yet** lists the rest.

### Control a Windows device from a Mac

It feels the same as controlling another Mac. The difference is who connects: the Windows device opens the link to the Mac and keeps it open. So remote access is turned on at the Mac, and nothing is turned on at Windows.

1. On the Mac, open **Devices → This device → Access** and select **Turn on remote access**. If you skip it, **Connect a device** offers it.
2. On Windows, open **Devices**, select **Connect a device** and choose **Let another control this one**. It shows a code, and beside it **What it may do here**, to change what the Mac may do.
3. On the Mac, select **Connect a device**, choose the Windows device and type the code. Both must be on the same network this first time.

It works while Lazy Worker is open on Windows and the Mac is within reach, and it comes back by itself after a cut. If you turn off remote access on the Mac, the Windows device goes offline; its page on the Mac says so, with a button to turn it on again. In the app, **Help → Control a Windows device** has the same steps with pictures.

## Lazy Worker on Ubuntu

The Ubuntu version is for Ubuntu 26.04 with its own desktop, and it is still being tested. [Download it here](../README.md#ubuntu-2604): most PCs take the **x64** package, and a PC with an ARM processor takes **ARM64**. This guide describes the Mac. On Ubuntu the same tools work the same way, and an Ubuntu device and a Mac control each other in both directions. Where something differs, its own section says so under **On Ubuntu**.

**How far it has been tested.** Only on a virtual machine so far, on ARM64. The x64 package is built and installed automatically, and nobody has used it yet. A physical device, a graphics card, several screens, a touch screen, a pen and a real laptop lid are unknown. If you try it, [tell us what fails](https://github.com/rendis/lazy-worker/issues).

- **Updates.** Lazy Worker installs them itself, only when they carry the signature of the project, and asks for no password. Going back from a beta to an older stable version asks for it.
- **Remote access.** **Turn on remote access** installs the SSH server of Ubuntu when it is missing, lets in only the devices that you pair, and asks for your password.
- **Passwords and keys.** They are kept in the keyring of Ubuntu. With an account that signs in by itself, the keyring stays locked until you type its password, and Lazy Worker asks for it.
- **A shared screen.** The desktop has no way to leave a window out of a capture, so the Quick launcher and the drawing bar show in it.
- **Meetings** can transcribe calls without a graphics card. The extra check for overlapping voices after recording is available on Mac.

Shortcuts on Ubuntu: `Ctrl+K` searches in the panel, and the desktop asks once before it gives Lazy Worker the shortcut of the Quick launcher and the one that draws on the screen. **Settings** shows both.

To uninstall it, first turn off **Remote access** in **Devices**, **This device**, if you turned it on: the SSH server belongs to Ubuntu and would stay on. Then quit Lazy Worker from its icon in the top bar, open **Terminal** and run `sudo apt remove lazy-worker`: App Center lists only the packages of Ubuntu's own catalog, so Lazy Worker is not under **Manage**. Your settings, boards, meetings and paired devices stay for the next time.

## Menu bar

Use the wind-up key in the menu bar to open the panel, open the **Quick launcher**, turn on or off the selected tools (**Turn On Selected**, **Turn Off Selected**), or turn individual tools on and off. A tool that runs on a timer shows the time left beside its name, such as **Turn Off Keep awake · 47 min left**, and the line changes once a minute. A tool that could not start says **needs attention**: open the panel to see why. The key turns terracotta while a tool is running. A dot beside it means you have unread notifications. Menu actions use saved settings. Close the panel to leave Lazy Worker running in the menu bar. Opening Lazy Worker again brings back the existing panel. Choose **Quit** from the menu to exit and release its active sessions.

## Quick launcher

<img src="images/launcher.gif" width="560" alt="Without Quick launcher, Miga looks for a folder on a full shelf until the time runs out. With Quick launcher, she types a few letters, steps through three results and opens the folder.">

Press **⌥Space** (Option + Space) from any app or full-screen Space to open the floating **Quick launcher** without bringing the Lazy Worker panel forward. You can also open it from the menu bar menu. **Keep awake**, when it is off, also shows **30 min** and **1 h** beside **Turn on**: one press turns it on for that long, and it does not change the settings you saved in Awake.

- **Search and execute directly:** type a name such as `Teams` or `Claude` to see matching items across Lazy Worker — remote applications on every connected Mac, AI apps (Claude App, Claude Code, Codex, and custom apps), local tools, provider servers, saved local or remote actions, paired devices, live recording controls, and unlocked meetings.
- **Inline actions & clear origin:** a row about another device names it, and rows about this device carry no label. Each row shows its available actions right beside it (for example **Open here**, **Open there**, and **Quit** on a running remote app, or **Open** and **Copy** on a CLI AI app). When a remote app is already in a window here, **Open here** brings that window back, also when it is minimized or behind others, and **Close here** closes it. Press **Tab** or **Shift+Tab** to move between actions and reveal the highlighted action’s name. Press **Return** to run it, or **⌘1 / ⌘2 / ⌘3** to trigger an action directly. An action that turns off, closes or stops something waits 3 seconds first: its button says **Cancel**, over a bar that fills. Press **Return** again to cancel it. If you close the search or run something else, it runs at once. The footer lists the keys.
- **Boards and screen annotations** have separate results. Type `board` or `pizarra` and press **Return** to open the [library](#boards). Type `screen` or `anotar pantalla` and press **Return** to [draw on the desktop](#annotate-the-screen) directly. A misspelled word such as `pizzarra` or `scren` is taken for the nearest one the launcher knows, and a line over the results says which.
- **Verb-aware search & smart ranking (EN & ES):** start with an action verb such as `open` / `abrir`, `use` / `usar`, `quit` / `cerrar`, `copy` / `copiar`, `turn on` / `encender`, `turn off` / `apagar`, `run` / `ejecutar`, `screen` / `pantalla`, `shell`, or `record` / `grabar`. Typing `open` lists apps ready to open; typing `cerrar teams` or `copiar claude` highlights that exact action for **Return**. Frequently used items rise automatically under **Frequent**, and **⌘Return**, or the arrow button on the highlighted row, shows the item in Lazy Worker at the exact tab and spotlights it.
- **Fast and private:** online paired devices are cached in memory and refreshed in the background (**⌘R** refreshes on demand). Dismissing with **Esc** returns keyboard focus to the app you were using, and clicking outside dismisses cleanly. The launcher does not require Accessibility, stays available while you share your screen (see [Hide while sharing](#hide-while-sharing)), never prompts Touch ID while Meetings is locked, and enforces the same local permission boundaries as the main panel.
- **Customize or remove the shortcut:** in **Settings → General → Interface**, turn the Quick launcher on or off, pick a suggested shortcut, or click the shortcut field to record any **Command**, **Option**, or **Control** combination (or **F1–F12**) — and click **×** (or press **Backspace** while recording) to remove it. Available in **Settings → General**, with live macOS and third-party conflict detection.

## Home

**Home** shows active tools, today’s meetings, open tasks and online devices. Select a count to explore it. **First steps** lists only what applies to your device and checks each step when you have really done it; every step takes you to its exact place, and **Skip** removes one you do not need. The list folds away when all are done, or when you select **Hide first steps**. For tools that support it, **At open** turns the tool on each time Lazy Worker opens. A tool waiting for a permission says so on its row with **Allow**. While **Keep awake** is off, its row offers **30 min** and **1 h**: one press turns it on for that long. **Record meeting** opens the audio checks. Under **To do**, tick a task to finish it or select its text to open the meeting. Select **Search and filter tools** to search, filter and group your tools. Use the star in a meeting to keep it in the sidebar. Select **Tasks to do** to open **Meetings → Tasks**. Locking the library clears meeting results, favorites and counts from the panel.

**Search** (⌘K, at the top of the sidebar) is the same search as the **Quick launcher**: the same rows, keys and actions, plus the places of the panel. Type a few letters and choose a result: Lazy Worker opens the view, the device, the tab or the window it is in and lights it for a moment, or, for a tool, app or action, runs it with **Return** (Return presses the filled button of the row, marked **↵**; **Tab** moves to another. A tool that is on has **Turn off** there. An action such as **Quit** is never chosen for you when the row has another one). **⌘Return** shows the item in Lazy Worker. It also finds your unlocked meetings and tasks and the articles of Help. A device name appears only on rows about another device.

Home opens without a cover by default. In **Settings** under **General**, turn on **Home cover** to add the image or choose **Full width** for more room.

In **Home**, go to **Your tools** and select the bolt beside each tool you want to include in **Turn on at open**. **Detect meetings** has no bolt, because it stays as you left it. **Turn on selected** starts the selected tools that are off, and **Turn off selected** stops the selected tools that are running. Home shows both actions when the selection has a mix of states. Use a row’s power button to start or stop that tool directly. The AI apps row opens the AI workspace. The **Boards** row opens the [library](#boards). Running sessions keep their original start time. Each module shows a session timer in its header. Turn on at open selections persist when the app closes or the device restarts.

**Settings** has four tabs. **General** covers language, appearance and login. **Notifications**, **Permissions and privacy** and **About** have their own tabs. The sections of each tab fold: press a title to open one, and the one that was open closes. A closed section says what it holds. A dot marks a tab, and the section in it, that needs your attention.

In **Settings**, turn on **Open Lazy Worker at login** to open the installed app when you sign in to macOS, including after a restart. It opens as its icon in the menu bar, with the window closed. Turn on **Turn on when Lazy Worker opens** to turn on the selected tools with their saved settings each time Lazy Worker starts. Open at login starts off. Turning on the marked tools is on by default. The setup guide offers both, and they work apart.

## Boards

<img src="images/whiteboard.gif" width="560" alt="Without Boards, Miga cannot show the people on a call what she means. With Boards, she draws two shapes joined by an arrow on a board, then draws a ring and an arrow directly over the call.">

Open **Home → Tools → Boards** or choose **Boards** in the sidebar. Select **New board** beside **New folder** to start an infinite canvas, or open an existing board by its thumbnail. Give it a title you can find later. Library search checks titles only. Use folders for projects, **Favorites** for boards you return to often and **Recents** to pick up where you left off.

Boards save automatically on this device. The library uses its own encryption key in macOS Keychain, independent of the Meetings vault. If access fails, unlock Keychain and try again. If the list of boards gets damaged, Lazy Worker rebuilds it from its previous copy and the boards themselves. If you lose the key, you need the original key or a previously exported copy to recover your work.

- **Export** an editable `.lwboard` file or a flat PNG image. Both files are unencrypted. Keep them somewhere private.
- **Import .lwboard…** in the library, or **⌘O** on a board, opens an editable copy of a board file.

### Draw and replay

Use **Paper** to choose a board background. The same drawing tools work on the board and over your apps. Switch between **Board** and **Screen** to keep each surface's marks separate.

- Press **P** for the pen, **D** for the pencil, **H** for the highlighter or **E** for the eraser. Use **⌘Z** to undo and **⌘⇧Z** to redo.
- Use **G** for shapes, **T** for text and **N** for notes. With **A**, drag an arrow between two edges. The anchor dots show where it will stay connected as you move the objects.
- Drag or paste an image, or open **Image** to choose a file or enter a direct public image URL. **Elements** offers stickers, emoji and GIFs.
- Press **V** and use a rectangular or freehand lasso to select objects. Right-click for actions on that selection. To convert handwriting, select the strokes and review the recognized text before replacing them. On the Mac this requires Tesseract installed; the Ubuntu package brings it.
- To replay a diagram, open the clapperboard and choose everything, a selection or an area. Playback draws the remaining objects in creation order and skips deleted objects. Use **+** to add areas. Separate areas play together and overlapping ones merge. Drag an area's number to move it or a corner to resize it. Adjust the speed, pause or turn off **Loop** to finish the current cycle. **Esc** exits without editing or recording anything.

### Annotate the screen

1. Choose **Annotate screen** in the library or press **⌥⇧D** from any app. Repeat the shortcut, or choose **Draw** or **Interact** on the bar, to switch between drawing and using your apps. **Esc** also goes from drawing back to your apps. Change the shortcut in **Settings → General → Annotate screen**.
2. Draw on the whole screen or open **More** (…) and choose **Draw only in an area** to mark a rectangle. Outside it, you can still use the app underneath.
3. Press **⌥⇧H** or click the eye to hide or show your marks without clearing them. Press **⌥⇧X** or click **Clear annotations** to remove them all: nothing asks, and **Undo** appears beside the bar for a few seconds. Both shortcuts work from any app and exist only while you annotate the screen.
4. To keep a picture, open **More** (…), choose **Capture** and choose the whole screen, the current area if one is set, or another area. Check the preview for private information before choosing **Copy**, **Save as** or **Share**. The first time, Lazy Worker explains why it needs Screen Recording and you choose **Request access**.
5. Choose **Finish screen annotation**, the X of the bar. If asked, select **Discard** to clear temporary marks or cancel to keep working. Screen marks never autosave to your library.

## Awake

**Awake** in the sidebar shows both tools on one page, each in its own card: one under the other, or side by side on a wide window. A card has its own power button, timer, and **Turn on at open** switch, a line under them that says in plain words what the tool does, and then its own **Session** and **Energy** blocks, so you always see which tool a setting belongs to. **Keep awake** (**Mantener despierto** in Spanish) stops the device from going to sleep, with the screen and the lid as you choose; the timer in its card head shows how long it has been on, or how much of a timer is left, and a line under **Session** says when it turns off by itself. **Appear active** moves the pointer now and then, so chat and meeting apps do not mark you away. Both may run at once. In Spanish the whole view is **Mantener activo**.

## Appear active

<img src="images/activity.gif" width="560" alt="Without Appear active, nobody touches the Mac and the chat status turns amber. With Appear active, Miga pushes the pointer and the status turns green again.">

Appear active needs the [Accessibility permission](#accessibility). When it is missing, select the **Accessibility** warning on **Home** to find the permission in **Settings → Permissions and privacy**. You can also select **Allow** beside **Appear active** and then **Request access** after the explanation.

- **For how long** has four choices, the same row as in Keep awake. **No limit** runs until you press the power button. **A set time** offers **30 min**, **1 h**, **2 h**, **4 h** and **Other…**, which opens a field for any time in minutes, hours or seconds. **While an app runs** waits for an app you choose by name from the apps that are open now; under **Advanced** you can enter a process number (PID) instead. **Schedule** runs every day between a start and an end time, while Lazy Worker is open. **Add time range** adds another stretch of the day, up to six: with 9:00 to 13:00 and 14:00 to 18:00, Appear active rests during lunch, and the row between them says **Inactive**. A range can span midnight.
- The power button starts or stops a session at once. With **Schedule**, it starts a session that ends at the next end time. Stopping a scheduled session skips the rest of that range, and the next one starts as usual. The header counts down for a timer or a schedule, and shows the time elapsed otherwise.
- A change to **For how long** saves at once and applies to a running session. A timer starts again from its new length. If the process you choose is not running, the session keeps its current end and Appear active says so.
- In **Also keep the device awake**, choose **On charger** to keep the Mac awake only while it is plugged in, or **Always** to keep it awake on battery too.

The macOS helper keeps the Mac awake as you chose while Appear active runs, and lets it sleep again when Appear active stops. It measures the system idle time and moves the pointer briefly only after 45 seconds without input, at most once per 45 seconds. Resumed input postpones the next movement. The helper reads an elapsed time counter and records no keystrokes. The activity indicator describes the local session. Presence in a third-party app depends on what that app observes.

## Keep awake

<img src="images/caffeinate.gif" width="560" alt="Without Keep awake, the Mac falls asleep in the middle of a download. With Keep awake, Miga offers it an espresso, it wakes up, and the download finishes.">

Keep awake keeps the Mac awake with the macOS `caffeinate` utility.

- **Keep the screen on** stops the screen from turning off. When it is off, the screen turns off, and locks, as you set in macOS, while the Mac stays awake. With **On charger**, the screen stays on only while the charger is connected; the command under **Advanced**, run by itself, would keep it on with the battery too.
- **Stay awake** says when. **On charger** keeps the Mac awake while the charger is connected, and lets it sleep as usual on battery. **Always** keeps it awake on battery too. A new installation starts with **On charger**.
- **Advanced** holds two rare options and the command that runs, with a button that copies it. **Keep the disk awake** is for an external hard disk that pauses when idle. **Turn the screen on at start** wakes the screen when Keep awake starts; without a timer its effect lasts five seconds.

**For how long** chooses to run with no limit, for a set time (30 min, 1 h, 2 h, 4 h, or a time of your own), or while an app stays open. Choose the app by name from the open apps; other programs follow under **Other processes**, and **Advanced** takes a PID. Choosing a time only selects it: the power button turns Keep awake on, and a change while it runs starts the time again. Stopping Keep awake releases the sleep assertions. The target process can finish independently. Valid changes save automatically after a short pause and apply to a running session. Turn on at open uses the saved settings. Saved command mode migrates to Until stopped and drops the old executable and arguments.

**Stay awake with the lid closed** decides what the Mac does when you close its lid with no screen connected. The sleep options above do not cover that case.

- **Never** leaves macOS as it is: the Mac sleeps.
- **On charger** keeps the Mac awake while the charger is connected. On battery, the Mac sleeps.
- **Always** keeps the Mac awake on battery too. A closed Mac inside a bag gets hot, so the row shows a warning.

The choice applies only while Keep awake is on. When Keep awake stops or Lazy Worker quits, the Mac sleeps as usual again. The first time you choose **On charger** or **Always**, macOS asks for an administrator password. Lazy Worker never sees it. The password installs one rule, `/etc/sudoers.d/lazy-worker-lid`, that lets your user run `pmset -a disablesleep` without a password. Delete that file to take the permission back.

If your Mac already stays awake with the lid closed, because of a setting you made before, the row shows **Always** and Lazy Worker leaves that setting alone. Choose **Never** or **On charger** to put Lazy Worker in charge of it.

## AI apps

<img src="images/proxy.gif" width="560" alt="Without AI apps, the Inspector blocks every request this device sends to its AI services. With AI apps, Miga throws a network cable to the other device, the requests reach the AI services through it, and the answers come back.">

Use AI apps when one computer cannot reach an AI service and another computer of yours can. The second computer shares its connection through **Shared internet**, and the AI tool on the first one sends its traffic through it, over SSH.

Use Shared internet only where you are allowed to. You are responsible for following the rules of any network, device or organization you use it with.

Pair the two computers first, in **Devices**. The second one must let the first one use its internet and its providers: **Recommended** does, or turn on **Use my internet** and **Use my providers** in **Its permissions here**. See [Pair a device](#pair-a-device).

On the computer that shares its connection:

1. Open **AI** and choose **Share**.
2. The tab has two sections, each with a short note: **What you lend your devices** and **Your providers**. In **What you lend your devices**, turn on the power button of **Shared internet**. Its card says under its name what it does, and when it is off it says **Off: your devices cannot use it**. Once on, it shows the session timer. The line above the cards names the two controls of every card: the bolt is Turn on at open, and the button at its end turns it on or off.

On the computer that uses the connection:

1. Open **AI**. It opens on **Open my apps**.
2. On the row of an app, select its **Connection** button. A list opens: **Direct connection** first, then **This device** with its servers, then a group for each paired computer, with its Shared internet first.
3. Choose the Shared internet of that computer, and select **Open**.

- The card keeps your choice, and every row shows it in words, such as **Connection: iMac del estudio · Shared internet**, without opening anything. The line under the name of the row says where the tool leaves from, such as **Leaves from iMac**. When the choice cannot work now, the line turns amber and says why, such as **MacBook Air is offline**, and **Open** stays off until it can.
- With no server anywhere, neither on this device nor on a paired computer, a banner offers **Add a provider** and **Pair a device**.
- To use a provider of your own, such as OpenRouter: open **Providers**, select **Add a provider**, choose it, paste your key and select **Save and turn on**. The window then says **OpenRouter is on** and offers **Use with Claude Code** (and one button for each other tool in the terminal that can use it). Select one, and Lazy Worker saves that connection on its row and opens the tool with it. Close the window instead to do it later, from the **Connection** button of a row.

- Shared internet listens on its own computer only. Another computer reaches it only over SSH, and only when **Use my internet** is on for it there. When the person there takes that away, or turns Shared internet off, the open connections end at once.
- Shared internet reaches the public internet only, on ports 443 (HTTPS) and 80 (HTTP). It never connects to its own computer or to its local network.
- The list shows every server. Only one that is on can be chosen. A choice that cannot be used now is dimmed, and its words say why: **Not allowed there**, **Off on iMac**, or **Offline**. **Not allowed there** goes away when the person there turns on **Use my internet** and **Use my providers** for this device, in **Its permissions here**. **Off** has a power button beside it, which turns that server on from here, when those permissions allow it. A computer whose person turned **Let other devices turn it on** off shows no power button.
- Some networks, often at work, inspect encrypted traffic: a security product there signs each site with its own certificate, which that computer trusts and this device does not. Lazy Worker checks this when Shared internet is on. It opens a secure connection to `api.anthropic.com` and `chatgpt.com` through it, sends nothing, and checks the certificate as this device would. A shield means the connection is verified. A warning means apps on this device will reject that connection, and that network can read what leaves through it. The choice stays available, and its note and the tip of **Open** name who signed. **Test again** runs the check anew. Lazy Worker only detects and explains this. It never goes around the controls of that network.
- A command-line tool, such as **Claude Code**, or a command of your own, gets its own proxy key for each launch, which only that tool has. It ends when the tool exits.
- The copy button of **Claude Code** gives a line for any terminal on this device, also one you open over SSH. An SSH session starts with the login Keychain of macOS locked, where Claude Code keeps your login, so the line asks for the password of the Mac when it needs it. The line carries the connection, never your Claude login: sign in once on this device with `/login`. It stops working after 30 minutes without use, or when Lazy Worker quits.
- A desktop app cannot send a key. Its proxy takes connections from this device without one, lists each one under **Activity**, the list icon in the header of **Share** (time, target, and result, never the content), and closes when the app quits. An app that is already open cannot take the proxy until it closes and opens again: use **Close and reopen**.
- A computer never lists its own Shared internet. It shows in the group of that computer on your other computers.
- The Shared internet card counts the computers that use it now, or the connections they keep open, such as **40 in use**. Its tip says both. The link to each computer carries up to 512 connections at once. When one gets near that, the count turns amber and its tip names the computer. Past it, new connections of that computer fail until some close. In the Shared internet window, **Connections in use** lists the busiest computers. **Activity** shows each request as it arrives: its time, the computer, the target, and the result. Select its icon in the header to open the list in a window over the view. The server keeps the last 200 in memory and clears them when it turns off.
- Apps are grouped by provider: a **Claude** card with a row for its **Desktop app** and a row for the tool **In the terminal**, and a **Codex** card with the same two. An app you add gets a card of its own. The rows are always in view. Each row has its own connection, Turn on at open, and models. Select the row to see its models and its **Command** row. The models show while the connection uses a provider. A tool that is not on this device shows **Not installed** and **How to install**, which opens its official install page, with no copy button and no connection to choose.
- A desktop app opens once, with the connection it has when it opens. If it is already open and its connection is this device, **Open** says it is open. If it is already open without the connection of its row, the row says **Opened outside · without this connection** and offers **Close and reopen**. Select it, and the row asks first: **Save your work first. Close it and reopen?** Confirm, and Lazy Worker asks the app to close as its own Quit does (it may ask you about unsaved work), then opens it again with the connection. Without **Force via Lazy Worker**, it never closes an app without that confirmation. A desktop app takes your own plan, from this device or through the Shared internet of another computer. A provider needs a command-line tool.
- A desktop app that leaves through another computer keeps working when Lazy Worker restarts, for an update or a reinstall. Lazy Worker remembers each app it opened and, when it starts again, brings its proxy back on the same port. If another program took that port, the row says **Connection lost. Close and reopen it.** and its button becomes **Close and reopen**. Select it, then confirm: Lazy Worker closes the app and opens it again on a new port.
- The row of a desktop app says **Opened by Lazy Worker** or **Opened outside**. **At open** opens the app when Lazy Worker opens; when its connection is offline, it waits for it. **Force via Lazy Worker** works with the Shared internet of another device: when the app is opened outside, Lazy Worker asks it to quit, opens it again through the connection and leaves a note in the bell. At login it waits up to a minute for the connection. After that it leaves the app open, because you may be working in it, and the bell tells you.
- A command-line tool or a copied command holds a key that lives only while Lazy Worker runs, so a restart ends its way out. Its card says **Lost its key at restart** while that session still runs. Close the session and open the tool again. A copied command disappears from the list: copy it again.
- A command-line tool needs a terminal for its interface, so it opens in Terminal, in your home folder. Each **Open** starts a new Terminal session, so you can open it as many times as you like.
- The **Command** row of a tool shows the exact line that its route runs. `•••` stands for a key, and `<port>` for a port that each launch gets. The built-in tools run as they ship, so their line cannot be edited. A command of your own can.
- The copy button, on the row of a command-line tool and in its **Command** row, copies that command, to run in any terminal. When the route leaves from this device with your own plan, it copies the plain command. Any other route needs a key: the copy gets a listener and a key of its own, and only the clipboard gets the full command, marked so that clipboard managers skip it. The **Command** row then lists it under the command, with the time, the command with its key hidden, and **Revoke the copied command**. Treat it like an API key: anyone with the command can use this route from this device until you revoke it, nothing uses it for 30 minutes, the route stops being shared or the computer is removed, or Lazy Worker quits. A desktop app cannot use a copied command.
- **Add another app** adds a tool of your own. Enter a name and the command that starts it. The command runs as you write it. Through Shared internet, it receives the connection by itself (in the `HTTPS_PROXY` variable). **Delete** asks before it removes the command.
- The Turn on at open switch works on the server and on each client. **Turn on selected** starts a marked server and opens each marked client. A desktop app that is open already stays as it is. **Turn off selected** stops the server and leaves the clients open.
- Before this version, a client could reach another computer by a typed proxy address. That address is gone. Such a client now leaves from this device, and the bell says so once.

### Share with the computers you control

The computer that controls others is the hub. What you turn on at the hub, its Shared internet and each provider server, goes to every computer it controls. There is nothing else to turn on. The other computer never connects back to the hub, and the hub needs no Remote Login for this. The hub opens the connections itself, over SSH, and keeps a few ready.

1. On the hub, turn it on in **AI**, under **Share**: Shared internet, or a provider server.
2. On the other computer, pick it: open **AI**, stay on **Open my apps**, and select the **Connection** button on the row of an app. A group named after the hub says **shares with this device**. It shows by itself once the hub's connections are up. Choose Shared internet or a provider server there, and select **Open**. **iMac is not ready yet** means no free connection waits for this device. Try again in a moment.

On the other computer, the window of a tool that leaves through the hub's Shared internet shows **Connections in use**, such as **37 of 512**. Near the limit its card says so in amber, and at the limit it says **All 512 connections in use**: close some tabs or windows of the app, and new connections work again.

In **Share**, check which services are on, how many computers receive them and which devices are online. Select an online device or **Share** to review what you share with it. A device that is offline says **Offline · you can still choose what to lend it**, and its row still opens **What you lend it** for that device, under **Its permissions here**: what you choose is kept and starts working when it is back. **Recent activity** lists each service once. Select a service to see its request count and results, including blocked connections, or **View history** to see all services. Copying the list respects the current filter. In the Shared internet window, **Internet access** turns Shared internet on or off for every computer the hub controls.

**Let other devices turn it on**, in the Shared internet window, lets a computer that may use your internet or your providers turn this device's Shared internet and provider servers on or off. It is on by default. Turn it off to keep that to yourself: such a request is refused and logged, and the other computer shows no power button. A computer the hub controls never turns the hub's services on or off.

To keep something from one computer, open **Devices** on the hub, open the computer, and select **Its permissions here**. Under **What you lend it** are two switches, for your internet and for your providers. **One by one** opens the list of each provider server and each service bridged from another computer. Each switch is for this computer only: on lends it, off keeps it back. A service that is off on the hub shows **Off here** and **Turn on in AI apps**, which opens AI apps. The state at the top right reads **Connected** when the connections wait, and **Connecting…** while the hub is still opening them. If that computer also controls the hub, its permissions hold those two switches, **Use my internet** and **Use my providers**, so there is one switch for each, and the list is **What you lend it, one by one**.

- Each change saves at once. When you turn something off at the hub, or keep it from a computer, its connections end at once.
- A provider server that you add later goes to every computer too, unless you keep it from one.
- A provider key never leaves the hub. The other computer only sends its requests through the connection.
- Only the hub changes what it shares. The other computer cannot turn these choices on or off.
- The other computer has nothing to turn on: it uses what the hub lends, or not, in **AI apps**. Only a computer that leaves the hub nothing but the mailbox (**Messages only**) gets nothing from it. When the person there changes to that, the connections end at once.

- Each use shows in the security log of the hub. The other computer logs a connection that it could not hand over.

### Use a server of another computer through the hub

The hub also passes on what the other computers it controls have on. For example, a laptop and an iMac are both controlled by a Mac Studio. A provider server that is on at the iMac shows on the laptop too, in the hub's group, as **iMac via Mac Studio**. Pick it and select **Open** as you do for the hub's own servers.

- The hub opens every connection, to the laptop and to the iMac. Neither of them connects to the hub or to the other one.
- The provider key stays on the iMac. The model names come from the iMac.
- The hub needs **Use my internet** or **Use my providers** in **Its permissions here** of the iMac, for what it takes from there. The laptop has nothing to turn on. When the iMac turns its permission off for the hub, or turns its server off, the laptop's connections to it end, and the security log of the hub says **A bridge to another device ended**.
- To keep it from one computer, open **Its permissions here** on the hub, open the list one by one, and turn its switch off. Each server of another computer shows there with **From iMac, through this device**.
- A computer never gets its own servers back through the hub.

## Meetings

<img src="images/meetings.gif" width="560" alt="Without Meetings, Miga writes down what each person on the call says, but they talk faster than she writes and the rest falls on the desk. With Meetings, she touches the call and its record light comes on, every phrase flies by itself into a floating window as a line of its speaker’s color, and a summary card gets its tasks checked.">

Meetings follows a meeting on this device and keeps a private record of it: who said what, the screens that were shared, and a summary whose items link to the lines they come from. The audio is never sent anywhere, and none is kept once the meeting is processed. Everything that is kept is encrypted on this device.

It needs <!-- meetings-needs -->Ubuntu 26.04, or a Mac with Apple silicon and macOS 14.2 or later<!-- /meetings-needs -->. On any other device the section says so and does nothing.

**You are responsible for how you record.** Many places require everyone in a meeting to agree before it is recorded, and some meeting services and workplaces have their own rules. Tell the others, and get their consent where the law or the rules require it. Lazy Worker asks you before it records and never starts by itself unless you choose that, but it cannot know the rules that apply to you. When you use your ChatGPT, Copilot or Claude plan as the AI engine, you are also responsible for following the terms of that plan.

### Set it up

On first launch, Lazy Worker downloads the speech, voice and search models in the background. **Home** and **Meetings** show the progress and tell you when you can record. Cohere Transcribe 2.0, the speech model, uses about 2.4 GB including language detection. The voice and search models download separately.

The first time, Meetings opens **Meetings prepares itself**, with one bar for the downloads and the two things that wait for you. Every row has an **i** beside its name that says in full what it does:

- **Write the summaries** starts unchosen, so nothing downloads for it. **Choose** opens one list: this device (it names its model; nothing leaves the device, summaries are simpler and slower, and it is the largest download), your ChatGPT, Copilot or Claude Code account (only the text is sent, never the audio; sign in from its row), or a provider with your own key, paid by what you use. A meeting recorded before you choose keeps its transcript and offers **Choose who writes it**.
- **Keep the shared slides** is a switch, off at first, and says what it would take. On, Meetings keeps a picture of each new slide shared in Zoom, Teams or Meet, with the meeting, and never of the people (see [Shared screens and voice names](#shared-screens-and-voice-names)). Turning it on starts a small download (the face check), and **Choose** beside it opens **AI models** on **For the slides**, where you pick a model that reads images: from your ChatGPT or Copilot plan, from a provider (OpenRouter suggests Claude Haiku 5.5 and Claude Sonnet 5.5), or from your own Ollama or LM Studio with a vision model. Until one is chosen the row says so and no frame is taken.

**Advanced mode** shows the size and status of the models for **Turn the voice into text**, **Tell who speaks** and **Find meetings by topic**. On Mac, **Tell who speaks** includes the models that check for overlapping voices.

Each row shows its progress and pauses, resumes or cancels its download, and the foot does the same for all; **Prepare** starts again what you cancelled. The **···** of a row deletes a model that is here and says what stops working. The app checks every download against its published hash.

A strip under the title of Meetings says what is still missing, every time you open Meetings, until nothing is: what downloads (with how far it is, and **Prepare**), **You can record now** or **You can record when this finishes**, the microphone by name when it is not allowed yet (**Microphone: not allowed yet** with **Allow**, or **Open System Settings** if macOS was refused before), and **Summaries: choose who writes them** with **Choose**. **Details** opens the same table as this section. Once nothing is missing the strip folds away and a status chip shows in the header: **Ready** with who writes the summaries, **Ready · summaries not chosen**, or **Needs attention**. Select it to open the same table. Record is the button of the view: the header shows a second one only while the vault is locked.

**Meetings settings** (the sliders in the header) has four tabs. **Voice** has the languages, your vocabulary, **Your voice**, **Your name in shared summaries**, and **Known voices**. **During the meeting** has how a recording starts and the floating window. **AI** has your accounts and providers, who does each job with its model and effort, **Correct the text during the meeting**, **Organize meetings automatically**, what a summary says and how often it updates, what happens when a plan runs low, how a cloud engine connects, and **Advanced mode** with the models on this device. **Live text**, **Summaries** and **Slides** each have a switch and a button that removes their model. With **Summaries** off, Meetings does not write titles, tags or folders either. **Privacy** has the protection of the store and what is kept.

Cohere Transcribe 2.0 transcribes speech on this device. In **Meetings settings → Voice → Spoken language**, **Automatic (Spanish and English)** detects which of the two you speak. You can also select just English or Spanish. For other languages, choose **Two languages** and select any two of Spanish, English, Portuguese, French, German, Italian, Dutch, Polish and Japanese. When you upgrade, Meetings verifies the new speech files before removing the old ones.

Optional: allow **Screen Recording** to keep shared screens and to read speaker names, and **Accessibility** to [hide Lazy Worker](#hide-while-sharing), live meetings included, while another app records the screen.

### Record a meeting

Select **Record meeting** in Home or **Record** in Meetings, or choose **Record Meeting** from the menu bar. With one call in progress, the recording starts at once: that call and your microphone. With no call in sight, or with several, a small window asks: it lists the calls found (the one you choose shows a check, and **Record** says why it is off until you choose), **What plays on this device and my microphone** (it can pick up notifications and other apps) and **My microphone only** for a meeting in person (chosen when it sees no call). The same window says what a recording still waits for, and there **Try the microphone** displays the input level without saving a sample (it needs no unlock, because it reads and writes nothing of the encrypted store) and **Take notes without recording** opens an encrypted document with no capture. Shared slides and voice names follow your settings. A strip at the top of Meetings says what is ready, shows the progress of what still downloads, and says **You can record now** when it is true; when nobody has chosen who writes the summaries it says so in one line with **Choose**. It folds away by itself when nothing is missing. While Meetings gets ready, **Record** says **Preparing…** until the live view opens, and the **Spoken language** stays as it was when the recording started: a change applies to the next one.

- Under the title of Meetings, **Detect meetings** turns watching for calls on or off, and it stays as you left it the next time the app opens. When Zoom, Meet or Teams opens the microphone, a card says so and counts down to record, or asks **Record** or **Not now**, as you chose. It shows nothing of the meeting, so it is safe on a shared screen. A question that nobody answers closes after 20 seconds as **Not now**. A video that only plays sound never asks. For a call in a browser, the notice adds that all the audio of that browser is heard.
- In **Meetings settings → During the meeting → When a meeting starts**, **Record automatically** (the default on a new device) shows a card that counts down from 5 and then records: **Cancel** drops it, with the seconds it heard. **Ask** waits for your answer instead. The first run has the same switch. An automatic recording starts even while Meetings is locked, and reading it still needs you. Make sure the other participants know before recording.
- Each call is its own meeting. When you go from one call to another, the first waits under **In progress** as **Paused** and the new one is recorded apart; go back and the first goes on. When Meetings is not sure that it is the same call, it keeps recording and asks. Two calls that sound at once in the same program are heard together. If two calls ended up in one meeting, **Separate in two** in its **…** menu separates them, and **Join with another** does the opposite.
- Only you, at this device, can start a recording. Another device never can.

macOS keeps showing its microphone and audio indicators while a recording runs. Meetings never hides them.

To try the floating window, open **Meetings settings → During the meeting → Floating window** and select **Try floating window**. The window shows **Test** and uses a sample meeting. It uses no microphone or screen capture. **End test** closes it without saving a meeting.

During a meeting, edit the title and take notes above the transcript and summary. You can leave and return through **Live**. The floating window leaves keyboard focus with your call until you click inside **Notes**. Write there, select text for bold or highlighting, or add a bulleted list. The main window and export keep this formatting as plain text with Markdown markers. Press Escape to return the keyboard to the call.

Open the **⋯** menu to choose the size (minimal, standard or expanded), the text size, the opacity of the window and **Fix the text as I record**. All three sizes keep Pause and Stop visible. Pause acts at once; Stop asks you to confirm in a small card beside the button (a question, **Stop** and a cross), and it cancels by itself if you leave it. In the standard size, switch between **Transcript**, **Summary** and **Notes** in the bar. The expanded size has the summary beside the transcript or the notes. You can mark a line from the transcript, refresh the running summary, and confirm or dismiss a suggested name with ✓ or ✕. The text is corrected once, when the meeting ends. **Fix the text as I record** does it while you record, with more requests and more credit. **aa | Aa** in the bar marks which text you see: as it was heard, or corrected once there is some.

If transcription stops, **Retry** resumes it for new speech. The app keeps no audio to replay once the meeting is processed. The transcript marks the missing audio where it happened, and a banner for a long gap can be dismissed. The final summary is written by itself unless more than 30 seconds or 5% of the meeting was lost. In that case, ask for it with **Regenerate summary**. Use **Stop** to end capture even if a save fails. **Recover notes** lets you retry or copy unsaved text before locking. After recording, choose **View my notes** or **Open meeting**. The page that follows keeps following the meeting for as long as it takes, at a slower pace after the first two minutes, until the summary is written; if it fails, it says so with **Try again**.

Pause stops the listening and keeps the meeting open, for a part that must not be recorded. With headphones the microphone and the meeting are kept apart, and in a call everything your microphone hears is yours: a person beside you who speaks into it is written as **You**. Without them, Meetings removes the echo of the speakers from your microphone.

### Read, search and organize

**Meetings** lists your documents. **Inbox**, above your folders, holds every meeting that is in no folder; it cannot be deleted. Inside a meeting, **All meetings** above the title goes back. With an AI for the summaries, the title that it suggests is the title of the meeting at once, marked **Suggested title**: ✓ keeps it, typing changes it, and closing the meeting keeps it too. Without one, Meetings offers the name of the call window, and you accept it or edit it. A meeting that repeats, such as a daily or a planning, carries its date and time in that title. Use filters for folders, tags, people and dates (typed in your language's order, empty until you set them; Esc folds the filters) and favorites. Open a row to read the document. Add a title or accept a suggestion. **Meetings → Tasks** groups open tasks by meeting. Search by task, owner or meeting and filter by status to see completed tasks too. Select a task to edit it, pick its owner from the meeting or from people you know, tick its box to finish it or select the meeting title to open the document. The task count in Home opens the same tab.

When a meeting ends, with **Organize meetings automatically** on (the default), the closing card says what Meetings did: it gave the meeting one type and as many tags as it needs, a title, and saved it in a folder, with **Undo**. It reuses your tags, never makes a type by itself and never moves a meeting you placed. With the switch off, the document offers each suggestion as one tap. **Types and tags** manages them, and **Reorganize** in the library first gives a type and tags to meetings that have none (shown in the proposal under **Type and tags**, each one can be skipped; the title it suggests is the meeting's at once, marked **Suggested title**, and never replaces one you typed or kept), so even a single meeting gets the folder of its type. It follows the app's **Base criteria**, plain rules shown folded to their first line: **Edit** opens them (your version is saved) and **Restore base criteria** brings ours back. **For this time (optional)** adds instructions for one run only, and they win where they conflict with the base criteria. It shows the cost, then a proposal, and applies nothing until you approve; if everything already fits, it says **Already organized** and there is nothing to apply. The last one can be undone.

The search box finds by meaning, so "when do we launch" finds "the launch is on January 15". A small model on this device builds the index, which stays inside the encrypted store. Filters for folder, tag, person and dates are behind the funnel icon.

A meeting opens as a document. Edit the title, the properties, and the summary like text. The header is compact: the title, the date, the length and a lock (the meeting is encrypted), the folder and how many people took part, and the few actions you use most. **Details** unfolds the rest in place: the people, the folder, type and tags, and what the meeting used. A name that still waits for a yes shows dashed with a "?" there, in the chips and in the participants window alike. The summary opens with the one or two lines that matter, and who was missing when someone mentions it. **For you** has your tasks, which you tick there, with their date, and what you wait on others for; its **+** adds one. **Everyone else** has a card for each person: what they did, their tasks, what they wait on and what they ask. Tasks that nobody has are together under **No owner**, with **Assign**. The three dots at the end of a task change who does it, and the task moves to their card, or remove it. **Decided and still open** lists each agreement, blocker and open question once, with who sees to it. **Detail by topic** is folded at the end: each topic shows who spoke in it. The type of the meeting changes what comes first after your part: the decisions in a planning or a refinement, the answers in an interview, the people in any other. With a client the cards are what was promised and asked for. Sentences name people by their first name (the whole name when two share it). Select a small circle at the end of a sentence to see the lines it comes from, with who said them and when. Jump to the transcript and return to the source, or open the transcript beside the document. Your notes are yours: the model never touches them. **Decided and still open** and **Detail by topic** fold with the chevron of their heading, and stay as you leave them in the next meeting. Under a point you see who answered it and how (*recommends*, *helps*, *proposes*, *objects*, *informs*; more than two fold as "3 contributions") and what came of it: **Agreed**, with who does it or **Assign** to make it a task, or **Open question**. **Regenerate summary**, beside the tabs of the summary, writes the summary again and keeps the type, tags and folder; **Process again**, in the **…** menu, also redoes the suggested title, the type, tags and folder, and both keep the transcript and your notes. They open one window: tick what is done again (the summary, the type, tags and folder, the suggested title; one that you kept or typed stays), choose the model and effort for this time only (the suggested one shows its effort), and see about what it uses (uses of your plan, dollars for a key, or no cost on this device). Your settings do not change, and the window warns when your edits to the summary are replaced. While it works, its steps show above the summary and on the page after a meeting ends: **Sent**, **Thinking**, **Writing**, **Classifying**, **Done**. The **…** menu also copies the summary, exports it, moves the meeting, deletes its transcript (the summary and your notes stay), or deletes the meeting. **Usage** lists what each job of the meeting used, by provider and model: requests, tokens read and written, and credits where the service reports them. The last two ask in place and cannot be undone. Export writes a Markdown file and says that the file leaves the encrypted store. The copy button beside the tabs copies the open one, the summary or the transcript.

### Shared screens and voice names

With **Keep the shared slides** on, Meetings keeps a picture of what is shared, cut to its area, each time it changes. To find the shared area, it sends a small copy of the window (at most 512 pixels on a side) to the model you chose **For the slides**, with every face and person it finds covered on this device first; it sends one only when the window really changed. It never keeps the people: it drops camera tiles, the speaker view, the gallery, a share that shows the meeting app, and any frame it is unsure of, and a face check on this device looks at every picture again before it is kept. It works in calls of Microsoft Teams and Zoom (in their app or in a browser) and of Google Meet (in a browser): Chrome, Safari, Firefox, Edge, Brave, Arc, Opera or Vivaldi. In a call of any other program (Slack, Discord, Webex, FaceTime, Skype) the meeting is recorded, transcribed and summarized the same, with no pictures. In Teams it keeps only the stage and drops any frame that shows the chat or the people list. The kept pictures are encrypted with the meeting. The transcript says how many were kept, or why none was, and a look that fails is tried again. This needs Screen Recording and a model that reads images.

**On Ubuntu**, the desktop asks which window Lazy Worker may see each time a recording starts: choose the one of the call and press **Share**. With no window the meeting is recorded with no pictures and no names, and **Choose the window**, under the live transcript, asks again. A browser in full screen shows no address, so its pictures wait until you leave the full screen.

In the main window, use **Participants** during a meeting or in a saved one. The list is available from both **Summary** and **Transcript**. Each person includes an example of what it said, and counts once: when the app heard somebody as two voices, the other voice is under their name until you confirm it. In the transcript, the first line of a voice whose name is only suggested shows ✓ and ✕: ✓ confirms the name and ✕ rejects it, right there, also in the floating window. When another voice already has that confirmed name, a question at the button offers to merge the two. Select a voice to confirm a suggestion, search saved voices, or enter a new name and choose **Assign**. **That’s me** moves the lines to **You** in this meeting only, without changing your microphone voiceprint. You can also select the speaker’s name directly in the transcript.

If one person appears twice, confirm their name on one voice first. On the other voice, select the confirmed name marked **Merge**. Review the names before confirming. This combines their lines in this meeting and cannot be undone. When voiceprints are available, the app learns from both samples on this device. In later meetings a voice takes a saved name only when it is clearly that person and no other, and the name still waits for you to confirm it; if you correct a name, the app forgets what it learned from that voice. When the call window shows another name than the voice, the list offers both.

On Mac, after you stop recording, Meetings checks the call audio for voices that spoke at the same time. It can separate two voices and transcribe each one in any supported language. If it cannot tell who spoke, a passage can remain anonymous. If the review fails or loses too many words, Meetings reads the original mix again.

An unnamed voice appears as **Person 1**. With **Suggest voice names** on, Meetings can use the name highlighted in Teams, Meet or Zoom while someone speaks. A suggested name leaves the audio tracks unchanged. Meetings can withhold the suggestion when voices overlap or the evidence disagrees. Select the speaker in the transcript to review the suggestion and examples of what they said. Choose **Yes, it’s Ana** (with the name it suggests) to accept, **No** to dismiss, or search for another name.

To review saved names, open **Meetings settings → Voice → Known voices → Manage**. You can rename or delete a saved voice there. Voiceprints stay encrypted on this device.

### Choose the AI engine

Transcription always runs on this device. The engine only gets the text of the meeting, never the audio and never a picture.

- **With your plan:** ChatGPT or Copilot. You sign in inside Lazy Worker. The session is kept in the Keychain and renewed by itself. A plan is not an official API, and the provider can change or block it. Right after you sign in, and from **Change** in the row of a job at any time, you choose the model that writes and its effort, for the summaries and for the live text apart. The list comes from the service, with what each model costs, and a mark on the suggested one. The heading of Meetings shows how much of the plan is left and when it renews. Under **When a plan runs low** you choose what happens: nothing, a warning in the bell, or **Stop using it**, and then a summary waits until the plan has room again.
- **With your Claude plan:** the summaries only, through **Claude Code**, Anthropic's own program, on this device. In the list, its row has one button for what is missing: **Install**, **Update**, **Sign in** or **Use**. The first three open Anthropic's own installer, update and sign-in in the terminal; finish there and come back, and the window moves on by itself. Then choose **Haiku**, **Sonnet** (suggested) or **Opus**. Lazy Worker never sees your password and does not keep your session, so you sign out in Claude Code, not here. It gives Claude Code only the text of the meeting: no tools, no files and none of your Claude Code settings. The summaries leave through the way out of Meetings; the installation and the sign-in use the internet of this device. Claude Code does not say how much of the plan is left, so **When a plan runs low** does not apply. If it uses an API key instead of a plan, its row says **Pay by use**. When the session ends, the summaries wait, a strip in Meetings offers **Sign in**, and they are written once you do. When your Claude plan reaches its limit they wait too, and Meetings tries again every half hour. If your organization manages Claude Code and its settings send it another way than the device that Meetings leaves through, nothing is sent and the summary says so.
- **Your providers:** the same list as [AI apps](#ai-apps), and a custom service that speaks the OpenAI API. The key stays in the Keychain. The model list loads from the service after the key is checked.
- **Your own server:** Ollama or LM Studio, with the model you load. Nothing leaves the device. Lazy Worker recommends no model: the list shows how much each one reads, and a model that reads too little for a job, or does not write text, says why and cannot be chosen. With **Turn your model server on and off** (on by default), the app turns the server on when it is off and turns it off after 5 minutes without use. It never turns off a server you turned on, or one that another app is using.

**Change** in the row of a job opens the **AI models** page. At the top you pick the job (live text or summaries) and the service, with what is left of your plan or your OpenRouter credits. Below, a search and the filters the service's list allows: **Free**, **Included** (in your Copilot plan), **With effort**, or **Work for summaries** on your own server. The list shows what each model reads and costs, ordered by price when the service says prices, and the chosen model shows in full beside it: what it is, what it reads, its price, zero data retention, its effort, and what a 30-minute meeting would cost. What you choose is saved at once, and **Undo** takes it back, one step at a time.

With **OpenRouter**, **Only zero data retention** stays on once you turn it on: OpenRouter then sends your meetings only to servers that keep nothing, and the other models are hidden. On OpenRouter, **Suggested** marks the recommended models: GPT Sol, Claude Sonnet and Claude Haiku for summaries, and Claude Haiku and GPT Luna for the live text. A suggestion, there and on a plan, is always the newest version of its family in the list that costs no more; a job left on the suggested model moves to it by itself, on a plan or on OpenRouter, and the bell tells you.

Until you choose an engine, Meetings still records and transcribes, and a line in Meetings says who should write the summaries. The meetings that waited are summarized once you choose.

To compare engines on a meeting you already have, press **Regenerate summary**, pick another model and tick **Keep it as a trial**. The new summary shows beside the current one: **Use this one** replaces it, **Discard** keeps the current one.

With a cloud engine, the meeting text goes to that provider. The connection indicator beside **Record** in Meetings (and **Meetings settings → AI → Way out**) says where everything Meetings sends to the internet leaves from: the AI, the ChatGPT and Copilot sign-in and its renewals, and the model downloads. Ollama and LM Studio stay on this device, and the audio never leaves it.

- Select the connection button beside **Record** or **Connection: This device** in settings to open the list. **This device** uses its own internet. Each paired device you control shows whether its **Shared internet** is on (with a power button where you may turn it on), and any **Shared internet** received from a Hub—directly or bridged via another device—appears right in the same list even when this device controls no other Mac (only the Hub turns its own share on or off).
- Once you choose a device or Hub, the header indicator shows its live availability (neutral gray for **This device**, green **Via {device}** when ready, amber **Connecting…** while checking, red **{device} · Offline** when unreachable), and every cloud job in the AI tab ends with **Via {device}**. Your keys stay on this device and travel encrypted: the other device only sees which service you reach.
- When the chosen device or Hub is offline, revoked, or its Shared internet is off, nothing leaves through this device's internet. Summaries wait and finish by themselves when it is back, and a line in Meetings says why. **Use this device** asks first, then sends everything through this device from then on.

In **Meetings settings → AI → How often**, choose an interval or select **Custom** for any interval from 30 seconds to 4 hours. **Off** updates the summary on request and at the end of the meeting. Each cloud update uses your plan or key.

### Keep it private

- Meetings live in one encrypted store on this device. The key is in the Keychain. No transcript, picture or note is written anywhere else, and none appears in a notification, a window title or a log.
- **Ask for Touch ID to open Meetings** (off by default; the first setup offers it too) keeps them closed on a device that other people use. The meetings are encrypted with or without it. Choose **Ask again** when the screen locks or after 10 minutes idle. Turning it off while they are locked asks first. An earlier version had it on by itself: it goes off the next time you unlock Meetings, once, and a notification takes you here if you want it back. While you record, the store stays open for the recording; if it was locked when the recording started, it stays locked for reading until you unlock it.
- **Recovery phrase** gives you 24 words. Without them, if you lose this device you lose the meetings. They are shown once.
- **Keep transcripts** keeps them always, or for 30 or 7 days. After that, only the summary stays: the transcript, the pictures and the voiceprints of that meeting are erased and the store is written again with a new key. A meeting that has no summary yet keeps its transcript. It runs when the store is open, never while you record.
- Live meetings hide while the screen is recorded or shared, as **Settings → Permissions and privacy → While sharing the screen → Hide Lazy Worker** says. The first moments of a capture can appear before they hide. While Meetings reads shared screens, it cannot detect another app capturing the screen at the same time, so the cover stays off.
- Another device can read your meetings only if you give it the **Meetings** permission, and it never sees a live transcript.

## Devices

<img src="images/devices.gif" width="560" alt="Without Devices, the folder Miga needs is on her other device: she walks there for it, the Inspector stops her halfway, and she comes back with empty hands. With Devices, the two devices show the same code of three shapes and a padlock links them, her screen shows the other device, she turns it on from her place and takes the folder through the lock.">

Devices lets you control one device from another. It is not a tool, so it has no power button. Use it to start a tool, open an application, or run a saved action on a device that is not in front of you. Both devices need Lazy Worker. They talk over SSH, the secure connection that macOS already has. Every device decides what the other one may do.

Open **Devices** in the sidebar. **Paired** lists each device once, whoever controls whom: **Mutual control**, **You control it**, **It controls this one**, or **Messages only**. Beside it are its state (**Online**, or its last access when it only controls this one) and the count of unread mailbox messages. **This device** is under them. Select a device to see its page alongside the list. In smaller windows, use the back button to return to the list.

The header of a device you control has **Screen**, **Files**, **Terminal** and **Mailbox**, and **Open its Lazy Worker**, which opens its whole window. Each is off when that device did not allow it or is offline, and its tip says why. The **…** menu beside them checks the connection, copies the terminal command, asks for what is off, and forgets the device. A device that refused this one cannot open, so these two show on its row: **Check this device now** and **Forget**.

Each page has tabs on one line. A device that you control has **Tools**, **Applications** and **Actions**, and at the end **Its permissions here**: what that device may do on this one, and **What you lend it** one by one, as described under [Proxy](#share-with-the-computers-you-control). A device that only controls this one has no tabs: its page is its permissions, with **Control it too**. **This device** has **Access** (remote access, who can come in, the screen and app settings, and **Remove all access**), **Actions**, and **Log**. In **Access**, each device that can come in has one line with what it may do in short, and the line opens its page. See [What a device may do](#what-a-device-may-do). A provider server that is off is used by nobody, here or on another device, until someone turns it on. A small badge after the name of a tab shows its state, for example **1/3** tools on, the number of applications that are open, or the number of actions. The tabs fill the available height. A tab with more rows than fit scrolls inside. The title of the view and **Connect a device** stay at the top while the devices scroll. **Applications** lists your pinned applications first, then the ones you opened last from here, and a count that opens the rest. **Actions** has a search field. Use the arrow keys, **Home**, and **End** to move between tabs. Each device remembers its last tab.

Each device you control shows if it is online. Lazy Worker checks every few seconds while Devices is open, and when you come back to the window. Open the page of the device and select **Check this device now** in its **…** menu to check at once and read its state again. An offline device keeps its page and says so once, in an amber notice under its header, with **Try again**: what needs the link (its tools, applications, actions, screen and files) waits, and **Its permissions here** stay editable. Its Lazy Worker version shows beside its state in the device’s header; while the device is offline, it is the last version it reported. When it is older than this device’s, the version is amber with an **Update** link that updates just that device, and the list shows a small amber dot beside **Online**.

### Turn on remote access

Do this on each device that others will control.

1. Under **This device**, select **Turn on remote access**. If macOS already has remote login on without this protection, so that any password can try to log in, the button says **Protect remote access** instead, and it does the same.
2. Enter your administrator password when macOS asks. Lazy Worker never sees it.

On a Windows device there is nothing to turn on: it connects by itself to the devices that you allow. That is why the Mac that controls it needs its own remote access on. See [Control a Windows device from a Mac](#control-a-windows-device-from-a-mac).

This turns on Remote Login for your user and limits it to keys. Nobody can log in with a password. The row then shows the real state, for example **Protected: only the devices you paired can get in**.

If macOS does not let Lazy Worker turn it on, a guide opens. Follow its steps: select **Open Sharing settings**, turn on **Remote Login**, and make sure your user is allowed. Lazy Worker checks again by itself when you close the window.

To turn it off, select **Turn off remote access** and confirm in the card that opens beside the button. macOS asks for your administrator password again, because only an administrator can change the system's remote login, in either direction. The devices that control this one cannot connect until you turn it on again. The page of each one says so, with a button to turn it on, and its permissions stay locked until then. Lazy Worker keeps its key-only setting, so remote login is protected again whenever it is back on.

If remote access is off when you choose **Let another control this one**, the window asks to turn it on first. The code shows by itself once it is on.

### Pair a device

Pairing links two devices with a code that works once. **Connect a device** asks what you want: **Control another device**, or **Let another control this one**. Each answer opens its own screen, with a button to go back. Start on the device you want to control.

1. On that device, open **Devices**, select **Connect a device** and choose **Let another control this one**. For 10 minutes it shows a 6-digit code, with a button beside it that copies it in one click. Under it are the account and the address of this device, to enter there if the other one does not find it.
2. Beside the code, **What it may do here** has everything the new device gets, with two shortcuts. **Recommended** is for a device of yours: everything except reading meetings, apps in a window, Files and Terminal. It is chosen until you pick the other. **Messages only** is for someone else's device: the mailbox and nothing else. Under them is every permission with its switch, and **Files** and **Terminal** under **Sensitive**, which you turn on yourself. You can change it while the code waits, and only you, here, choose it: the other device never does. The device that pairs gets your last choice: the permissions at once, and Files and Terminal from this device right after the pairing worked.
3. On the other device, open **Devices**, select **Connect a device** and choose **Control another device**.
4. Choose the device in the list. The ones that show a code come first, marked **Shows a code**. The others on the network that have Remote Login on come after them, and you can choose them too: a device may show its code without this one seeing it. If the device is not there, select **Enter an address**. Use this for a device on a VPN such as Tailscale, for example `studio.local` or `100.64.0.5`. Add `:port` if the port is not 22.
5. On the same network, the user name of a device that shows a code fills in by itself. Over a VPN or with an address you typed, enter the user name. Then enter the code. Pairing starts when you type the last digit. **Pair** is there too, for a code that you pasted before the user name.

The code is not sent over the network. Three wrong codes close the window, and a code works once. If a code does not match, the window says so and that the device accepts 3 tries per code, then it needs a new one. When the pairing is done, the result stays open until you close it with **Done**. On the device that showed the code it offers **Adjust what it may do**, which opens the page of the new device. Close the pairing window with **Close pairing** if you change your mind.

#### Mutual control

Pairing lets one device control the other. If you want to work from either one, turn on **Mutual control** in the result, on the device where you typed the code. There is no second code. It starts off, and it needs remote access on at this device.

When you turn it on, the other device connects to this one, and you choose what it may do here with the same two shortcuts, starting at **Recommended**. Each device keeps deciding its own permissions, and Files and Terminal stay off in both until you turn them on. If the other device cannot connect, nothing changes. Turn the same switch off to take the access back. A device that was already here with **Messages only** shows the switch off: turning it on lets it control this one, and turning it off leaves it with its messages.

Mutual control works for 10 minutes after the code. Later, or when the other device has an earlier version of Lazy Worker, pair in the other direction with a code: **Let it control this one too** in **Its permissions here**.

### What a device may do

Each device that can control this one has its permissions, and two sensitive ones. Only you, at this device, change them, in one place: the page of that device, under **Its permissions here**. Every change applies at once. There is no Save.

- **Messages only**: the two devices see each other and use the mailbox. Nothing else, so it also turns off Files and Terminal.
- **Recommended**: for a device of yours. Everything except reading meetings, apps in a window, Files and Terminal.
- **Custom · 7 of 10 on**: what it says when you changed any switch by yourself. Something a later version adds stays off until you turn it on there. A device that had every permission in an earlier version keeps it, and says **All of them, and any added later**.

A shortcut only turns these switches on or off, and you can change any of them:

- **Adjust the tools**: see the tools and their state, and change their settings.
- **Keep it active**: turn Appear active and Keep awake on or off, turn Keep awake on for 30 min or 1 h, and choose how long they run.
- **Open apps**: see the apps on this device and open them, Terminal too. It cannot type into them.
- **Run actions**: run and schedule the actions saved here, and see what they print. It cannot change them.
- **Use the mailbox**: leave texts, files, and folders here, and pick up what you send it. It cannot see your folders.
- **Control the screen**: open this screen from Lazy Worker, to see it and to use it. macOS still asks for this account's password.
- **Use my internet** and **Use my providers**: use the Shared internet of this device, and its AI servers with their models (the key stays here). For a device that you also control it is the same permission as in **What you lend it**: off in one place is off in the other.
- **Read my meetings**: read the meetings saved here.
- **Use apps in a window**: use an app of this device in a window, so it sees it, clicks, and types in it, and can do whatever that app can. A terminal app is used that way only while **Terminal** is also on for that device. Turning it on turns **Open apps** on too, because it needs the list.

When a change takes something away, what used it ends at once: a link to Shared internet or an AI server, the hub's connections, the device's schedules, or what waits in its mailbox. It asks first when the mailbox still holds something.

**Files** and **Terminal** are not part of the shortcuts. They sit under **Sensitive**, below the other permissions, each with its own switch and its own time. Only you turn them on, at this device: a remote window cannot.

- **Files** lets it open the folders you choose, see and copy files, and, if you allow it, add, replace, and delete them. Its line says what it reaches, for example **Documents, Downloads · can change files**, with **Change folders**.
- **Terminal** lets it open a full terminal on this device. While it is on, its line warns in amber that the device can run any command and leave itself permanent access.

Turning a switch on gives the permission at once, for the time you chose last for it (**For today** the first time). The time then shows beside the switch: select it to choose **1 hour**, **For today**, **Until 18:00** (a full hour later today), or **No limit**, without turning the permission off. Turning the switch off takes the permission back at once. When the time ends, the switch goes off by itself, its line says **Ended today at 18:00. Turn it on to give it again.**, and the bell says so, in one notice for each device. Select it to open the page of that device. The notice goes once you see it or give the permission again.

A control that is off because only that device can turn it on, such as **Terminal**, **Files** or **Screen**, can be asked for: **Ask for access** is beside **Applications** and **Actions**, and in the **…** menu of the header for the others. When **Mailbox** is on for you there, it leaves a short fixed note naming what you need, and only the person at that device decides: in the note's conversation, the shield opens that device's permissions. Without **Mailbox**, its tip says to ask the person at that device. A note never changes a permission.

Some settings stay with the person at the device, with any permission. Examples are starting the proxy server, its address lists, and turning on Turn on at open. The remote window shows these controls as off and says to do them on that device.

### Use the remote window

Select **Open its Lazy Worker** in the header of a device. A window of Lazy Worker opens for that device. A banner at the top names it.

- Every action in the window runs on that device, and that device checks it.
- The banner turns amber when the link is down. The window connects again by itself.
- If the two devices run different versions, the banner offers **Update** for that device.
- A device that is about to update itself says so a minute ahead: the banner reads **<device> updates in 1 min**. The window connects again once it is back.
- The language and the theme stay yours. They always come from the device in front of you.
- A control that the device does not allow is off, with the reason. Either the device did not allow it, or only the person at that device can do it.

When a device you control runs an older version than this one, or has an update waiting, the list shows a line with **Update all**, or **Update** when it is only one. Press it and confirm: each of those devices installs the update and restarts Lazy Worker, all at once. A line per device says **Updating…**, **Restarting…** and then **Updated to <version>**. A device that could not update says why and offers **Try again**, and a device that is offline is listed as offline. A device that was already installing the update by itself, or that already runs this version, shows as updated. Lazy Worker restarts there, never the device itself, and a device that is recording a meeting refuses until the meeting ends.

In the **Tools** tab of a device you control, each tool shows its state. You can turn a tool on or off there.

### Applications

With **Applications** allowed, a device shows its installed applications in its **Applications** tab. The tab lists all of them under a search field, and each shows whether it is open. Select the pin of a row to keep that application at the top of the list. An application whose icon shows a count in the Dock of that device, such as unread messages, shows the same count in its row; this needs **Accessibility** allowed there. Select **Open** to open an application on that device. A device opens only applications from its own list.

### Use an application of another device

With **Use applications** allowed, each application in that tab has **Use here**. It opens the application on that device if it is closed, and shows it in a window of its own on this one. You click, type, scroll, and drag in it as in any window. The button says **Opening…** until the window shows, and the window says so until the first picture arrives.

While you use an application, its row says **In use here** and the button is **View**, which brings that window to the front. Close the window to stop. The application stays open on the other device, and its window goes back to where it was there. The **More** button of a row has **Open there**, which only opens it on that device, and **Close here**.

Select the bolt of a row to mark the application to open with Lazy Worker. Lazy Worker then opens its window when it starts, or when that device comes online, behind what you are using. A device shows four applications at once, so it takes four marks.

On a slow connection the picture skips frames to stay current, so it never falls behind what you do, and the quality lowers by itself while the connection stays slow. The **Quality** menu of the window shows the level in use with a check, and the one you picked with a dash while it is lower. Pick **Balanced** or **Light** there to keep a lower level.

Minimize the window to keep the application at hand in the Dock; the other device stops sending the picture until you bring the window back. The Dock icon is named after the application and the device, such as **Mail - iMac**, and shows the count that the application shows there. The window opens centered and whole on the screen, smaller when the application is larger than the screen. Once you move or resize it, it opens where you left it.

A window that you did not close opens again by itself after an update of Lazy Worker, a restart of this device, or a lost connection. When the other device restarts, the window waits for it and comes back with it. After a restart of this device, turn on **Open Lazy Worker at login** so that Lazy Worker opens first. The window opens behind what you are using. While the person at the other device is using that application, or its screen is locked, the window waits. When it is locked, the bell says so: a locked device shows no application until someone unlocks it. It does not come back when you close it, when the person there stops the screen capture from the system's own menu, when it closed because nobody used it, when the application quits on the other device, or when you quit Lazy Worker. If the other device no longer allows it, the bell says why.

The window gives way to the person at the other device. When they move the pointer, click, or type there, the application goes back to their screen, where they had it, so they can use it at once. Here the window shows **In use on iMac** (the name of that device) with **Resume**, and nothing is sent until you resume, which brings the application back to this window. With **Close unused app windows** on, it also ends by itself after the time you chose, and says why.

The window ends by itself when the application quits on the other device or closes its last window. An application that keeps running with no window, as some do after their window is closed, is asked for a window first. An application that does not answer Accessibility cannot be moved to a display of its own, so it is shown where it is on the other device, and it comes to the front there while you use it.

The Claude and Codex desktop apps open there as **Open** of **Open my apps** there opens them, with the settings saved on that device, such as the device whose internet they use. Their row says **Uses the connection you chose in AI apps**, and its tip says whose internet it uses. One that is already open is shown as it is, with the connection it was opened with, and its row says so: Lazy Worker cannot tell how someone opened it there. Choose **Quit there** and use it again, and it opens with those settings. When Shared internet of that device is off, the row says so and nothing opens.

**Quit there**, in the **More** menu of an open application, asks it to quit on that device, as its own Quit command does, after asking in a card beside the button. An application with unsaved work may ask about it there first. Lazy Worker itself is never quit this way.

A terminal runs commands on the other device, so its **Use here** is off until **Terminal** is on there. The person at that device turns it on in **Devices**, in the page of this device, under **Its permissions here**, and the row says so. In full screen the picture keeps its shape, with bars at two sides. When you leave the window with a key held, that key is let go on the other device.

The device that shares needs two macOS permissions: **Screen Recording** and **Accessibility**. The person there allows them in **Devices**, **This device**, **Access**, on the **Use applications** row. Lazy Worker explains each one before macOS asks. Until then, **Use here** says which permission is missing and on which device. It needs macOS 12.3 or later there.

**Prioritize smoothness when using applications** pauses AirDrop, Handoff, and Universal Control while such a window is open, and brings them back when it closes. Their radio interrupts Wi-Fi for an instant about twice a second, which shows as small pauses. It is off by default, it works when both devices have it on, and macOS asks for an administrator password the first time on each one. On the device that shares, its switch is in **Devices**, **This device**, **Access**.

If a Mac that shares its applications freezes when you connect a monitor, update Lazy Worker on it and open it. Earlier versions left a display in macOS for each application they shared, and neither a restart nor removing Lazy Worker takes them out. When there are enough of them to freeze the Mac, a window offers the repair: select **Repair** and type the password of an administrator. It takes out only displays of Lazy Worker that are not connected; yours stay as they are.

**On Ubuntu**, a few things are different:

- To share, select **Request access** on the same **Use applications** row. The desktop asks once in its **Remote Desktop** window: turn on **Allow Remote Interaction**, keep **Remember This Selection**, and press **Share**. Lazy Worker also turns on its own small extension of GNOME, which moves the application to a screen of its own. After the first installation you sign out and back in once, and the row says so.
- The other device sees only that application, and the top bar shows the mark of a shared screen meanwhile. Someone at Ubuntu who moves the pointer or types gets the application back at once.
- Between a Mac and Ubuntu the keys follow the device in front of you: Command C on the Mac copies in an application of Ubuntu, and Ctrl C on Ubuntu copies in an application of the Mac. In a terminal, Ctrl C still stops what runs.
- Prioritize smoothness is only for a Mac.

Both this and **Close unused app windows** are your own settings and apply to the applications of every device. In the **Applications** tab of a device you control, they sit behind the **Application settings** button at the end of the search line.

### Actions and schedules

An action is a named shell command that you save on a device. Each device keeps its own actions. You create, change, and delete an action only at that device. The command runs as your user, with your permissions. Add only commands you trust.

- In the **Actions** tab of **This device**, select **Add action**. Give it a name, a command, and a time limit. You can add a short description that shows under the name. The search field looks in names and descriptions. A device that controls this one can read the description, but never the command. The action stops by itself when the time passes.
- Next to the command, **Test in my terminal** runs the text you typed in your own terminal, the same way the action runs, before you save it. **Copy command** copies the line that does it, to paste in any terminal. Both work only at the device that owns the action.
- A device with **Actions** allowed can run your actions and stop them. It can also follow the output. It cannot read the command.
- Select **Schedule** next to an action to schedule it: once, daily, or weekly. The action runs on the device that owns it, while Lazy Worker is open there. If that time passes while the app is closed, Lazy Worker skips it and does not run late.
- Turn on **Flag it if it fails** to see a failed run in the row until a run works.
- Two actions run at the same time at most.
- A schedule belongs to the one who set it. A device can add a schedule to an action that has none, and it can change or clear its own. It cannot change one that you or another device set. You can change any schedule here.
- When you remove a device, turn off its **Actions**, or cut all access, its schedules go and the runs it started stop. A schedule of a device that lost **Actions** never runs, and the log says it was removed.

### Terminal

A full terminal lets another device run any command on this device, as your user. Only you can allow it, only at this device.

1. In **Devices**, open the page of the other device and go to **Its permissions here**.
2. Under **Sensitive**, turn **Terminal** on. It is on at once, for the time you chose last (**For today** the first time). Select the time beside the switch to change it.

On the other device, **Terminal** in the header of this one then opens it in your terminal app, and the **…** menu copies the command.

The amber line says that, while Terminal is on, the other device can leave itself permanent access, for example by adding a key. Turning Terminal off does not undo that. Lazy Worker watches `~/.ssh/authorized_keys` while a terminal session is open. It tells you when that file changes. Check it then.

Terminal turns off by itself when the time ends. Turn its switch off to end it sooner. This also ends open sessions.

### Files

Files lets another device open folders on this device and move files in both directions. Everything goes through the same SSH connection as the rest of Devices. It adds no network service and no sharing in System Settings. Only you can allow it, only at this device.

1. In **Devices**, open the page of the other device and go to **Its permissions here**.
2. Under **Sensitive**, turn **Files** on. The first time, a window asks where. It starts with the safe choice: the folder **~/Lazy Worker**, **Read only**. To share that, select **Share files**. Lazy Worker creates the folder the first time you share it, and only your user can open it there. After that, Files shares what you chose last, at once.
3. To share something else, select **Change folders** on its line. Under **Where**, choose **Chosen folders**, **My home folder**, or **Whole disk**. For folders, use **Add folder…** and pick each folder. You can share up to 16 folders. **My home folder** shares your whole home folder, and the window shows its exact path, for example `/Users/alex`. **Whole disk** shares `/`. Under **Permission**, choose **Read only** or **Read and write**. The time stays as it is; change it beside the switch.

**My home folder** and **Whole disk** show a warning in a red box, with an alert icon and a bold first sentence. The home folder includes Desktop, Documents, Downloads, and iCloud Drive. The whole disk includes the system and connected drives. macOS still keeps other users' private files closed. Choose them only for a device you trust. Lazy Worker's own data and your SSH keys are never shared, with any choice. A grant that was saved as **Whole disk** before keeps that meaning.

**Answer the macOS questions now.** The first time an app reads Desktop, Documents, Downloads, iCloud Drive, a removable drive, or a network drive, macOS asks you. If the other device were first to read them, nobody would be here to answer. So when you select **Share files**, Lazy Worker reads each of these places inside what you shared, one by one, on this device. The window says that macOS may ask for access to your folders. Answer each question while you are here. Then it lists each place as **Allowed**, **Not allowed**, **No answer yet**, or **Could not read**. A place that is closed stays closed for the other device. Its explorer says "macOS on that device did not allow this folder." Allow it in Privacy & Security, under Files and Folders, on this device.

**Full Disk Access** skips the questions. With **My home folder** and **Whole disk**, the window recommends it. **Open Full Disk Access** opens Privacy & Security at that list. Switch Lazy Worker on there yourself. Lazy Worker changes nothing in Settings.

The row then shows a mark such as **Files · until 17:00** or **Files · no limit**. A row that is too narrow shows the time alone, then only the icon. Hover a mark for its full text. Turn the switch off to stop sharing. Stopping, or the end of the time, takes effect on the next request and ends the transfers in progress. An upload that did not finish leaves no partial file.

On the other device, select **Files** in the header of this one to open the explorer. The tip of the button says what is shared, for example **2 shared folders · read and write**, **Home folder · read only**, or **Whole disk · read only**:

- The shared folders are on the left. The path is above the list. Select **Name** to sort. Double-click a folder to open it. Backspace goes up.
- **Send files here** picks files on your device and sends them to the open folder. You can also drag files from Finder onto the window. A file that has the same name is replaced, and the toolbar asks first: **Replace {name}?**
- **New folder** makes a folder in the open one.
- Select a row to select it. The bar above the list says what is selected, and holds the actions for it. Each button says why it is off. Use Shift or Command to select more than one.
- **Save a copy on this device** saves the selected files. One file asks where to save it, starting in Downloads. Several ask for a folder, and a name that is taken gets a number. Folders cannot be saved yet.
- **Open** saves a copy of the selected file in a private folder of Lazy Worker on this device, then opens it with its default app. Any change you make stays on this device. Lazy Worker removes these copies after a day.
- **Rename** (read and write only) turns the name into a field in its row. Press Enter to save and Escape to cancel. A name that is empty, has a `/`, or is already taken is refused, and the bar says why. A rename never replaces another item and never moves it to another folder.
- **Delete** (read and write only) asks in the bar before it deletes. A folder is deleted with everything in it. A folder with more than 10,000 items is refused.
- **Refresh** reads the folder again.
- The bar at the bottom shows the transfer in progress, with **Stop this transfer**. Several transfers wait in line.

With **Read only**, the buttons that change files are off, and their tip says why. Files larger than 4 GB are refused. You cannot drag files out of the window to Finder yet. Use **Save a copy on this device**.

### Screen sharing

Screen sharing uses the Screen Sharing that macOS already has. macOS asks for the password of the account on the other device and decides who gets in. Lazy Worker adds one permission, **Control the screen**: **Recommended** turns it on, and **Messages only** does not. Without it, the other device cannot see the state of screen sharing or open the screen from Lazy Worker, and its **Screen** button is off and says why. Only the device itself can turn screen sharing on.

To share a screen, do this on the device that is shared:

1. Under **This device**, in **Access**, select **Turn on screen sharing**.
2. Enter your administrator password when macOS asks. Lazy Worker never sees it.

The row then says that it is on, and that other devices on your network need the password of this account. It also offers the next step. With one device that controls this one, select **Allow <name> to open it** to turn on its **Control the screen** permission. With more, select **Choose who may open it** to see them, and turn on **Control the screen** in the page of each one you want. If macOS does not let Lazy Worker turn it on, a guide opens with the steps: select **Open Sharing settings**, turn on **Screen Sharing**, and make sure your user is allowed. macOS may ask for your password there. The guide has no picture yet.

To open the screen of a device you control, once it turned on **Control the screen** for this one, open it in **Devices** and select **Screen** in its header. The button works only while screen sharing is on there, and its tip says so. Screen Sharing opens, and macOS asks for the password of the account. The screen travels inside the encrypted SSH connection between the two devices, so Screen Sharing connects to an address on your own device (`127.0.0.1` and a port) and never straight to the other device. The other device checks that permission on every connection. Lazy Worker closes the way in a short time after you close the screen, and at once when the device loses the permission.

**On Ubuntu**, the screen that is shared works a little differently:

- **Turn on screen sharing** makes the desktop ask once, in a window called **Remote Desktop**. Turn on **Allow Remote Interaction**, keep **Remember This Selection**, and press **Share**. **Turn off** in the same row takes it back.
- Lazy Worker shows the screen itself, only inside the encrypted connection, so no port opens on your network and the other device asks for no password. The top bar shows a mark while a screen is open, and you can stop it there.
- The screen opens only while the device is unlocked, and it closes when it locks. With more than one screen, the other device sees the one you chose.
- A screen you open from Ubuntu shows in Remmina, which comes with Ubuntu. For the screen of a Mac, it asks for the password of the account there.

### Mailbox

The mailbox passes texts, files, and folders between two paired devices, in both directions, like a chat. It does not open any folder of the other device. Only the device that receives turns it on.

It is on in both shortcuts. To turn it on or off, open the page of that device and use **Use the mailbox** in **Its permissions here**. It gives nothing else: only the device that controls connects, unless control is mutual.

To open a mailbox:

- On the device that controls, select **Mailbox** in the header of the other device. The button is off until the other device turns on **Mailbox**, and its tip says how.
- On the device that is controlled, select **Mailbox** in the page of the other device.
- In a conversation with a device that controls this one, the shield, **Its permissions here**, opens what it may do, for example after it asked for access.

The window shows your messages on the right and the other device's on the left. Write in the field and press **Enter** to send. **Shift+Enter** starts a new line. Use **Files** or **Folder**, or drop files and folders on the window, to send them. A folder is always compressed to a `.zip` first. You can also paste in the field: files and folders copied in Finder go as files, and a copied picture, such as a screenshot, goes as a PNG file. A secret takes text only.

What you send goes at once from the device that controls. What the controlled device sends waits in its outbox until the other device picks it up. The device that controls asks every minute, and every 10 seconds while its mailbox window is open. Each item says where it is: **Compressing**, **Waiting to send**, **Sending** with a bar under the file, **Waiting for … to pick it up**, **Delivered**, or **Not sent** with the reason and **Try again**. A file that is still arriving shows faded with its bar, and becomes available when it is complete.

The header says whether the other device is reachable and whether its mailbox is on. When it is not, a note says why in plain words, when it was checked, and offers **Check now**. **Check this device now**, in the **…** menu of the device, checks the mailbox too.

A web link in a message opens in your browser when you select it.

To send a secret, such as an API key, select the lock beside **Send** before you write. The field hides what you type, and the lock turns off after each secret. A secret is never saved to disk on either device, never shows in a notification or in the bell (they say only who sent it), and never shows in the window: it shows as **Secret** with dots. Select the copy button to put it on the clipboard, marked so that clipboard managers skip it. It expires 10 minutes after it arrives, when you remove it, or when Lazy Worker quits, and then nothing of it is kept. A device with an older version of Lazy Worker does not receive secrets.

Where things go:

- Received files go to **Downloads/Lazy Worker/<device name>**. Select **Change…** at the bottom of the window to pick another folder. A name that is taken gets a number, for example **report 2.pdf**. macOS checks a received file the first time you open it.
- Lazy Worker keeps no copy of a received file. If you move or delete it, its message stays and says **No longer in the folder**.
- A file you send from the device that controls is read from where it is. What the controlled device sends waits as a copy in Lazy Worker's own folder. The copy goes when it is delivered, or after 7 days if nobody picks it up.
- A conversation keeps its last 200 items or 30 days, whichever comes first. It keeps text and file details only, never the files. **Clear conversation** empties it after you confirm; files already saved stay where they are.

Limits: a text has up to 8 KB, a file up to 4 GB, and up to 20 items can wait for one device. Turning **Mailbox** off asks first when items are waiting, then deletes them. Removing a device, **Remove all access**, and **Forget** delete its conversation.

### The log

Open the **Log** tab of **This device** to see what other devices asked of this one. It scrolls inside the tab. Each line shows the time, the device, the request in words, and the result. It shows requests, changes, and refusals. It does not show what was inside a request. It does not list a read that worked.

The log keeps security events apart from the rest: pairing, removing a device, Terminal and files turned on or off, terminal sessions, changes to the keys file, files received, sent, and deleted (the path inside the shared folder and the size, never the content), and runs of actions. Each group keeps its last 1000 lines, so a device that sends many refused requests cannot push a security event out. A refusal that repeats within one minute is one line with a count, for example **×7**.

### Remove a device

- To stop a device from controlling this one, select **Remove access** next to it. The next request from that device is refused, also on a connection that is open.
- **Remove all access** removes every device at once and closes any open pairing window. Lazy Worker asks you to confirm first. It does not turn off Remote Login. The **Remote access** row then says that Remote Login is still on, with keys only. If you do not need it, turn it off in Sharing settings.
- To stop using a device, open its **More for this device** menu and select **Forget**. It ends both ways: your access there, and its access to this device if it had it. Its mailbox conversation is deleted. To take away only what it can do here, use **Remove access** at the end of **Its permissions here**. When the device is online, it removes your access there at once. When it is offline, it shows **Removal pending** and removes your access the next time both devices are connected, on the same network or through Tailscale. Until then, **Undo** controls it again as before (its access to this device does not come back), and **Remove now** stops waiting: then remove this device by hand on the other device. An older version of Lazy Worker on the other device keeps your key until you remove the access there, and Lazy Worker reminds you.

### Troubleshooting

- **Remote access is off.** The other device cannot connect. Turn on remote access on the device you want to control. The row says what is wrong. Its permissions wait, dimmed, on its page. What you lend to a device that you also control still works, and you can change it there.
- **“<name> no longer accepts this device.”** The other device removed your access, or its pairing data changed. Pair the two devices again.
- **“That device has a different identity than before.”** Stop. Lazy Worker saved the identity of the device when you paired. A different one can mean another device is pretending. Check the address. Check that the device was not reset. Do not continue until you are sure. Then forget the device and pair again.
- **macOS asks to find devices on the local network.** Allow it. Lazy Worker needs it to list the devices on this network. Without it, use **Enter an address**.
- **Cannot reach the device.** Check that the device is on and awake. Check that your firewall and your VPN let port 22 through. Lazy Worker accepts connections only from private networks, link-local addresses, and the Tailscale range. When both devices use Tailscale, Lazy Worker learns the Tailscale address of the device while it reaches the device, and tries that address when the two devices are on different networks. If the device signs in to Tailscale again, its Tailscale address can change: put the two devices on the same network once, so Lazy Worker learns the new one.
- **A device says “Removed this device”.** Someone removed this device on that device, or its data was deleted. It stays in the list, and cannot open, until you decide: **Pair again** opens **Control another device**, and the button beside it forgets it at once. A device whose Lazy Worker data was deleted pairs as a new one, so forget the old one after that.
- **A device says “Remote access off there”.** That device is on the network, but its remote access is off. The device closes until it is on again. Turn it on there.
- **That device shows no code now.** On it, open **Connect a device**, choose **Let another control this one**, and try again within 10 minutes.

## Security

Devices lets other devices act on yours, so it is built to be safe by default.

### What is safe by default

- Nothing is reachable until you turn on remote access.
- Lazy Worker sets SSH to accept keys only.
- A new device gets **Recommended** unless you pick **Messages only** or change its permissions one by one before it pairs. **Files** and **Terminal** are never part of a shortcut.
- **Mutual control** is off until the person at the device that gives the access turns it on there. It works only right after a code that matched, the other device proves who it is again before it is let in, and the permissions are always chosen at the device that gives them.
- A device never gets something that a later version adds until you turn it on, unless it says **All of them, and any added later**.
- Lazy Worker checks each request again, on the device that receives it, against the permissions it has at that moment. Removing a device works at once.
- Files are shared only in the folders you choose (or your home folder, or the whole disk), for a time. Each path is resolved on this device and must stay inside its shared folder. A link that leaves it, a device file, a socket, and a pipe are refused. Lazy Worker's data and your SSH keys are never shared, also with **My home folder** and **Whole disk**.
- **Mailbox** is a permission that only the device that receives sets. Received files are marked so that macOS checks them before they open, and Lazy Worker keeps no copy.
- A device never sends the text of its saved commands to another device.
- Names and text from another device show as plain text. They cannot run anything.
- The pairing code is not sent. Three wrong codes close the window.
- While a pairing window is open, and only then, the device announces its user name and device id on your local network, so the other device can fill in the user name. The announcement never holds the code. The 6-digit code that SPAKE2 checks is still needed to pair, so a forged announcement cannot pair a device. At most it fills in a wrong user name.

### What is up to you

- Commands you save as actions, and commands you write for AI apps, run as your user. Save only what you trust.
- Allowing **Terminal** gives the other device the same power as you. Allow it only for a time you choose, and only to a device you trust.
- **Files** with **Read and write** lets the other device change and delete files in the shared folders. **Whole disk** shares everything this account can open. macOS still decides what Lazy Worker may read, so some folders, such as Mail, can ask for permission or stay closed. Lazy Worker asks macOS for Desktop, Documents, Downloads, iCloud Drive, and the drives when you share, while you are at the device.
- Using your AI servers (**Use my providers**, which **Recommended** turns on) spends your provider account.
 The key never leaves this device, and each use goes in the Log.
- **Allow full disk access for remote users** in Sharing is not needed and is safer off. If it is on, Terminal can read all files, including Mail and Messages.

### Risks that remain

- A program that runs as your user on the same device can act as you. It can also use the same local socket that remote requests use.
- The SSH server of macOS stays reachable on your networks while remote access is on. Only keys can log in.
- If someone takes an unlocked device, that device keeps its permissions on your other devices. Remove it there, and use **Remove all access** if needed.
- The pairing key in the app is public on purpose. It opens only the pairing step, and only while a pairing window is open. The 6-digit code is the secret.
- The code check uses the SPAKE2 method. The library that does it has not had an independent audit.
- Terminal can leave permanent access. Lazy Worker warns you, and it cannot undo it.
- A device with **Mailbox** can send large files until your disk is full. Turn it on only for a device you trust.

## Notifications

The bell at the right of the title bar shows what is new or waiting for you: messages and files from the mailbox, problems that a view reports, remote access that accepts passwords, permissions of a device that ended, and a new version. Its badge counts them. Under **For your information** it shows in one line what asks nothing of you: how far the downloads of Meetings are, that Meetings can record (only the first time), a job that moved to a newer suggested model, a desktop app that was reopened, or a device that stopped controlling this one. That part is not counted and lasts a day. The menu bar icon shows a dot at its top right, and its menu has a line that opens the bell. While a tool runs, the key of the icon turns terracotta.

The bell is not a history: it shows how things are now, and you never need to clear it. News goes away once you have seen it, when you close the bell, or when you open its place (for example the mailbox of that device). A new notice about the same thing takes the place of the one before, and a notice goes by itself when what it says is no longer so: a secret that expired, an app that opened after all, a permission you gave again. Something that is still true stays until it ends: a problem goes when it is fixed, and a new version has one item, for the newest version, which goes once you update. **Clear all** empties the bell after you confirm.

Choose how Lazy Worker tells you in **Settings → Notifications**:

- **Off**: only the bell.
- **In the app**: the bell and a sound.
- **Also in macOS**: the bell, a sound, and a macOS notification. Select the notification to open its place in the panel.

The **Sound** line turns the sound on or off and picks **Tink**, **Pop**, or **Glass**. The play button lets you hear it.

macOS asks once whether Lazy Worker may show notifications. If nobody answered, **Settings** shows **Allow notifications** to ask again. If you said no, macOS does not ask again: **Settings** says that macOS is blocking the notifications, and **Open Notification Settings** opens the place to allow them.

## Hide while sharing

**Settings → Permissions and privacy → While sharing the screen → Hide Lazy Worker** defaults to on once [Accessibility](#accessibility) is granted. Without permission, the switch stays off and the row says **Permission missing** with an **Allow** button beside it.

Lazy Worker hides the menu bar icon and panel when it detects screen sharing, including window sharing. It restores the icon when the share ends or the picker is canceled. The panel returns if it was open. Live meetings hide too. Running tools continue during the share. Detection depends on the app and macOS version, and some apps only expose a signal after sharing starts.

What you ask for keeps working. Each of the two **Exceptions** is on by default, and one that you turn off hides too:

- **Quick launcher:** opens with its shortcut, and opens your remote apps and screens. Lazy Worker asks macOS to keep it out of the capture, which some recorders ignore.
- **Drawing and boards:** your marks and boards show in the capture, and a board that was open stays open. The annotation bar is kept out of it, with the same limit.

**On Ubuntu** it needs no permission. The desktop has no way to leave a window out of a capture, so the launcher and the annotation bar show in it while you use them, and so does everything in a still picture that the desktop takes.

A result that needs the main window does not open while it is hidden. The launcher says so, and **Turn off and open** turns **Hide Lazy Worker** off and opens it. With the switch off, the whole app stays visible.

## Permissions and privacy

**Settings → Permissions and privacy** lists everything macOS can ask this device for, one row each, in sections by what it is for that open from their title. Nothing asks when you open the tab: a row shows **Allowed** or **Missing** only where macOS tells without asking.

- **While sharing the screen:** the **Hide Lazy Worker** switch, which stays off until Accessibility is allowed, and its exceptions.
- **Meetings:** **Microphone**, **System audio** and **Screen recording**.
- **Keep active and privacy:** **Accessibility**.
- **Your other devices:** **Local network**, **Remote access**, **Screen Sharing** and **Files and folders**.
- **General:** **Notifications**.

Select **Allow** on a row that says **Missing**. A window says what Lazy Worker needs it for and what macOS shows next; **Request access** asks, and closing the window asks nothing. If you refused before, macOS does not ask again, and the button reads **Open System Settings**.

macOS cannot report **System audio**, **Local network** or **Files and folders** without trying them, so those rows show no state, only what each is for and **Open System Settings**. **System audio** has **Allow**: a window explains it, macOS asks once, and afterwards the row says **Already asked** with **Open System Settings**; it never says **Allowed** or **Missing**. If a recording comes out silent, its message tells you to turn on Lazy Worker under **Screen & System Audio Recording** and has a button that opens it.

When Lazy Worker opens a privacy pane of System Settings for its own permission (Accessibility, Screen recording, Full Disk Access, Microphone, Notifications or System audio), a small guide floats beside the System Settings window and says **Turn on Lazy Worker**. For Accessibility, Screen recording and Full Disk Access it also shows a Lazy Worker tile to drag into the list if the app is not listed; elsewhere it says to find Lazy Worker and turn its switch on. The guide closes with its cross, when System Settings closes, or when the permission turns on (Accessibility and Screen recording).

Where a tool needs a permission, the tool itself says **Permission missing** with an **Allow** button: Appear active (Accessibility) in **Home** and **Awake**, and Meetings (microphone) in the strip under its title.

### Accessibility

Appear active and Hide while sharing need it.

1. Select **Allow** on the **Accessibility** row, or beside **Permission missing**. After the explanation, it opens the macOS privacy pane. On Monterey, the pane is under **System Preferences → Security & Privacy → Privacy → Accessibility**.
2. Enable Lazy Worker in the system list.
3. Return to the panel and start Appear active again.

If Appear active still reports a permission error while Lazy Worker is enabled, select its entry in the list and click **−**. Click **+**, choose `/Applications/Lazy Worker.app`, and enable it again.

## Report a problem or an idea

**Settings → About → Report a problem or an idea** opens a window with your words and nothing else. Choose **Problem** or **Idea**, write, and select **Continue on GitHub**: your browser opens a new issue, filled in, and you send it there with your account. Anyone can read an issue. Without an account, the copy button gives you the same report as text.

For a problem, **Include the internal record** adds what the app did, when, and what failed. It is off until you turn it on, and **See what it says** shows all of it first. The record holds fixed words of the app and numbers: operations, error codes, durations and places in our source. It holds no names, texts, files, addresses or keys, because the code that writes it accepts none. It stays on this device for 7 days at most, and its times count back from the report, so with the date of the issue they say when each thing happened.

After a crash, the bell says **Lazy Worker closed by itself** and leads to the same window. The record then says what the app was doing, and on Mac also where in the app it failed.

## Updates

Lazy Worker checks GitHub Releases at launch and every hour. It also checks when you open the panel and the last check is older than 15 minutes. After a check that fails, for example with no network, it tries again in five minutes. **Settings › About** shows the time of the last check, and its arrows button checks at once. After an update, **What’s new** shows the changes once. **What’s new** in Settings opens the changes of the version you run, and **Every version on GitHub** opens the notes of every version in your browser. A new version appears in the menu and in the panel. Choose **Later** to keep working and find the update again in Settings: the notice of that version does not come back on its own, and a newer version shows again. **Restart to update** looks for a newer version once more, so one restart always reaches the latest. It downloads and verifies the package, then replaces and restarts Lazy Worker. The restart stops the tools that are on, and the new version starts them again with their saved settings. Their sessions start from zero. A Proxy server drops its open connections for the restart, and the clients you opened stay open.

**Channel** in **Settings › About** chooses what you get. **Stable** brings only final versions. A new installation starts on the channel of the version you installed: a beta on **Beta**, a final version on **Stable**; the first step of the setup says so on a beta. **Beta** brings new features first, before they are fully tested, so some parts may not work; you also get every stable version. To leave a beta, choose **Stable**: Lazy Worker looks at once and offers the newest stable version as an update, also when it is older than the beta. The update says so, and its button reads **Restart and go back**. Nothing changes until you press it. The tools that are on stop for the restart. Your data stays, your meetings included. Features and settings that only the beta has are lost, and such a setting goes back to its default. Choosing **Beta** again before the restart takes the offer away, unless a newer beta exists.

**Update automatically** in **Settings › About** is on by default. With it on, Lazy Worker installs a new version by itself once nobody needs it: it waits while a meeting is recorded or its transcript is finished, while a file moves between devices, and while a terminal session is open, and it waits until nobody has used this device for 5 minutes. If someone keeps using it for a whole day, it shows **Lazy Worker updates in 1 min** and updates anyway; a recording is never interrupted. Devices that control this one see the same minute of notice in their banner. Only the app restarts, never the device. The window opens again only if it was open; otherwise Lazy Worker comes back as its icon in the menu bar. If an install fails, the update stays in the bell and Lazy Worker tries again an hour later. Turn it off to update only when you press **Restart to update**.
