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

## To run when the owner has granted the permission

1. System Settings > Privacy & Security > Screen & System Audio Recording: turn on **P5Capture** (`build/P5Capture.app` in this folder). Add it with **+** if it is not listed. For the Accessibility signal, also turn it on under Accessibility.
2. `sh run.sh <scratch dir> all`, without rebuilding.
3. Look at the PNGs: `watch-*.png` must not show `P5PANEL-QZX7`, `control-display.png` must show it; `record-*.png` show any leaked frame.

## Sources

- Monthly prompt: [9to5Mac](https://9to5mac.com/2024/08/14/macos-sequoia-screen-recording-prompt-monthly/), [TidBITS](https://tidbits.com/2024/08/19/apple-reduces-excessive-sequoia-permission-requests-shifts-to-monthly), [MacRumors](https://www.macrumors.com/2024/08/15/macos-sequoia-screen-recording-app-permissions/).
- `sharingType = .none` captured by SCK on 15.4+: [Apple Developer Forums 792152](https://developer.apple.com/forums/thread/792152), [760234](https://developer.apple.com/forums/thread/760234).
