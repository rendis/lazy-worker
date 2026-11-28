# P5: window pictures and the privacy cover

Test tool: `main.swift`, built as `build/P5Capture.app` (bundle id `com.rendis.lazyworker.p5capture`, ad-hoc signed, macOS 14 target) by `build.sh`. `run.sh <scratch dir> [watch|cover|hide|sharing|all]` runs every test. Pictures stay in memory; `watch` and `record` write at most a few PNGs to the scratch dir for a visual check. Delete that dir after the check.

| Subcommand | What it does |
| --- | --- |
| `access` | `CGPreflightScreenCaptureAccess`, then `CGRequestScreenCaptureAccess` |
| `windows` | `SCShareableContent` windows: id, owner, bundle, title length only |
| `target` | a window of another process whose "slide" changes every N s, with a small ticking clock (a change that must not keep a picture) |
| `watch` | `SCStream` on `SCContentFilter(desktopIndependentWindow:)`, 1 fps, BGRA sRGB. Counts complete and idle frames. Change score: share of cells of a 64x36 gray grid that moved more than 6 levels; keeps a PNG in memory when the score passes 0.015. Reports CPU (`getrusage`), callback time, bytes kept. Shows our own non-activating floating `NSPanel` (magenta, `P5PANEL-QZX7`) over the watched window, counts marker pixels in every window frame, and takes one display screenshot as the control (the panel must show there). |
| `cover` | a magenta marker window with a cover view. Polls every 50 ms: new `CGWindowListCopyWindowInfo` windows of Control Center at menu bar level, and the Control Center menu extras through Accessibility (reduced copy of `Presentation.swift`). Logs every new window, detection time and cover time (mach clock, shared by processes). `--mode hide` orders the window out instead. `--sharing none` sets `sharingType = .none`. |
| `record` | a second instance: `SCStream` of the main display at 30 fps, plus one `SCScreenshotManager` shot. Counts marker pixels per frame with the frame's display time, so frames before the cover are counted. |

## MacBook Pro M2 Max, macOS 26.6.2, lid closed, external main display (2026-11-28)

**Blocked: Screen Recording is not granted for `com.rendis.lazyworker.p5capture`.** `access` returned `preflight: false, request: false`. `windows` failed with "The user declined TCCs for application, window, display capture". Polling for a grant for 5 minutes did not see one.

| Q | Question | Answer |
| --- | --- | --- |
| a | One window by id, only on change, cheaply? | Not measured (blocked). Built: SCK delivers `idle` frames when the window does not change, and the grid score filters small changes such as a clock. |
| b | What macOS shows and asks | Measured: without a grant, `CGRequestScreenCaptureAccess` returns false at once and SCK refuses; macOS sends the user to System Settings > Privacy & Security > Screen & System Audio Recording. Capture indicator: not measured. Repeated prompt: not measurable in one session; reported as monthly on macOS 15 (sources below). |
| c | Our floating window never in the window pictures? | Not measured (blocked). Test built, with the display screenshot as control. |
| d | Cover before a frame leaks? | Not measured (blocked). Measured without capture: one `CGWindowList` poll costs 0.79 ms mean (83 polls), no false signal in 4 s. The Accessibility signal needs Accessibility for this bundle too (`AXIsProcessTrusted` false, so that path was idle). |
| e | `sharingType = .none` against SCK on macOS 26? | Not measured (blocked). Apple DTS says there is no public API to prevent capture (forum thread below); reports say SCK ignores it from 15.4. |

Other findings:
- No public API tells an app that another process captures the screen. SDK 27.2 headers have `SCStream.isCapturing` (macOS 27) and `streamDidBecomeActive` (15.2), but both are about our own stream. `CGDisplayIsCaptured` is about exclusive display capture, not recording. So the cover can only rely on indirect signals (the indicator window, Accessibility), and it polls.
- A rebuild of an ad-hoc signed bundle changes its code hash, so a grant can stop matching. Do not run `build.sh` between the grant and the runs.

## Run 2, with Screen Recording granted (2026-11-28)

The grant held only after the test app was signed with a stable identity (`Apple Development`, see `build.sh`). With an ad-hoc signature the designated requirement is one `cdhash`, and macOS kept refusing and asking again although the app was on in System Settings. Release builds use Developer ID, so this affects test builds only.

| Question | Result |
| --- | --- |
| (a) One window, only on change | Pass. 31 frames at 1 fps in 31 s; 7 pictures kept (first frame plus the 6 slide changes; the small clock tick never kept one); 0.18 s CPU in our process; 107 KB kept in memory. `replayd` used 0.39 s CPU. |
| (b) What macOS shows and asks | Granting needs System Settings; the in-app request only returns false. The capture indicator and the monthly prompt were not observed in this run. |
| (c) Our floating window in the pictures | Pass. Our marker panel over the watched window: 0 frames with the marker in the window capture; the display control screenshot shows it (3017 marker pixels). |
| (d) Cover before a frame leaks | **Fail.** A second app captured the whole display at 30 fps. The window-list poll (mean 1.4 to 2.5 ms per poll, about 290 polls) never detected it, and no Control Center window appeared during the capture. 193 of 193 frames (cover mode) and 136 of 136 (hide mode) show the marker uncovered. Accessibility was not granted, so the Accessibility signal used by `Presentation.swift` was not tried. |
| (e) `sharingType = .none` on macOS 26.6.2 | It held for this path: 0 of 137 display frames from another app's `SCStream` show the marker, while the same window with sharing on showed it in every frame. Only this capture path was tested (not `screencapture`, not other tools). |

What it means for the design:
- Window pictures by window id, only on change, cost almost nothing and never include our floating window.
- On macOS 26 there is no window-list signal that another app captures the screen. The cover cannot rely on it. Next: grant Accessibility and test the menu bar capture indicator signal; if that fails too, the cover can only react to our own known cases (our screen share, an incoming Lazy Worker Screen session) plus a manual "hide now".
- Set `sharingType = .none` on meeting windows anyway: it worked here, it costs nothing, and hiding stays the main defense because reports say other paths ignore it.
- Test screenshots of the full display show the user's real screen. Delete them right after the check (done).

## Run 4, with Accessibility granted (2026-11-28)

Accessibility, like Screen Recording, held only after the entry was removed and added again for the stable signature.

| Mode | Detected by | Detected after the capture started | Covered or hidden after | First captured frame after | Frames with the marker |
| --- | --- | --- | --- | --- | --- |
| cover | Accessibility: Control Center item "Screen Recording is in use" | 70 ms | 75 ms | 31 ms | 2 of 36 |
| hide | same | 61 ms | 68 ms | 31 ms | 3 of 33 |

A poll of the Accessibility signal costs about 5 ms; the poll ran about every 48 ms.

What it means:
- The menu bar indicator, read through Accessibility, is a reliable signal on macOS 26. The window list is not.
- The cover reacts in about 70 ms, but the first frames are already taken at about 31 ms. So 2 or 3 frames leak. A faster poll can shorten this but never reach zero, because macOS shows the indicator after the capture has started.
- So the cover limits exposure; it cannot promise none. For content that must never be captured, keep it hidden until the user asks to see it, or rely on the user's own "hide now". State this limit to the user.

## To run when the owner has granted the permission

1. System Settings > Privacy & Security > Screen & System Audio Recording: turn on **P5Capture** (`build/P5Capture.app` in this folder). Add it with **+** if it is not listed. For the Accessibility signal, also turn it on under Accessibility.
2. `sh run.sh <scratch dir> all`, without rebuilding.
3. Look at the PNGs: `watch-*.png` must not show `P5PANEL-QZX7`, `control-display.png` must show it; `record-*.png` show any leaked frame.

## Sources

- Monthly prompt: [9to5Mac](https://9to5mac.com/2024/08/14/macos-sequoia-screen-recording-prompt-monthly/), [TidBITS](https://tidbits.com/2024/08/19/apple-reduces-excessive-sequoia-permission-requests-shifts-to-monthly), [MacRumors](https://www.macrumors.com/2024/08/15/macos-sequoia-screen-recording-app-permissions/).
- `sharingType = .none` captured by SCK on 15.4+: [Apple Developer Forums 792152](https://developer.apple.com/forums/thread/792152), [760234](https://developer.apple.com/forums/thread/760234).
