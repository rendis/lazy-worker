// mirror: shows one app of a Mac in a window on another Mac.
//
//   mirror status                              one JSON line: permissions and support, no prompt
//   mirror badges                              one JSON line: the Dock label of each open application, by bundle id
//   mirror displays                            one JSON line: the UUIDs of the displays that macOS still keeps and no version makes again
//   mirror request screenRecording|accessibility   asks macOS for that permission, then prints the status
//   mirror host --bundle <id> [--size WxH]     captures the app and applies input; frames over stdin and stdout.
//                                              With --automatic yes it leaves an app that the person here uses now
//   mirror view --title <text>                 shows the frames in a window; input goes out on stdout
//
// Standard output carries frames and nothing else; diagnostics are one line each on standard error,
// prefixed "mirror:". The exit code of each end says why it ended (`Exit` in Support.swift): 0 is that standard input
// closed or a host ended by itself, and a viewer gives its own code when the person, the system or the host ended it.

import AppKit
import ApplicationServices
import ScreenCaptureKit

/// ScreenCaptureKit needs macOS 12.3, and the virtual display is a private class that must be there.
func supported() -> Bool {
    guard #available(macOS 12.3, *) else { return false }
    return VirtualScreen.available
}

func printStatus() {
    let status: [String: Bool] = [
        "screenRecording": CGPreflightScreenCaptureAccess(),
        "accessibility": AXIsProcessTrusted(),
        "supported": supported(),
    ]
    let json = try! JSONSerialization.data(withJSONObject: status, options: [.sortedKeys])
    FileHandle.standardOutput.write(json + Data("\n".utf8))
}

/// Asks macOS for one permission, which shows its own prompt once, then prints the status like `status`.
func request(_ permission: String) {
    switch permission {
    case "screenRecording": _ = CGRequestScreenCaptureAccess()
    case "accessibility":
        let key = kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String
        _ = AXIsProcessTrustedWithOptions([key: true] as CFDictionary)
    default: usage()
    }
    printStatus()
}

/// The app is the copy at `path`, which the device's own scan found for this bundle id; no path ever comes from the
/// wire. Without a path the system says where the app is. With `automatic` nobody asked for the app now, so it stays with
/// the person here while they use it.
@available(macOS 12.3, *)
func runHost(bundle: String, path: String?, size: (Int, Int), automatic: Bool) {
    guard CGPreflightScreenCaptureAccess() else { fail("screen recording is not allowed", code: Exit.permission) }
    guard AXIsProcessTrusted() else { fail("accessibility is not allowed", code: Exit.permission) }
    // The host has no window and must never be the app in front: real keys go to the app in front.
    NSApplication.shared.setActivationPolicy(.accessory)
    _ = NSApplication.shared // a window server connection, which the capture needs
    if screenLocked() { fail("the screen is locked", code: Exit.locked) }
    if automatic, inUseHere(bundle) { fail("the person here is using the application", code: Exit.inUse) }
    let wire = Wire()
    wire.start() // standard input closing ends the program, also while the app opens
    wire.endOnTerminate()
    var session: HostSession?
    Task { @MainActor in
        do {
            // The app opens behind what the person there has in front, and its largest window is the one shown.
            let listed = path.map { URL(fileURLWithPath: $0) }
            if let listed, Bundle(url: listed)?.bundleIdentifier != bundle { fail("the app at that path is not \(bundle)") }
            guard let url = listed ?? NSWorkspace.shared.urlForApplication(withBundleIdentifier: bundle) else { fail("no app \(bundle)") }
            let opening = NSWorkspace.OpenConfiguration()
            opening.activates = false
            _ = try await NSWorkspace.shared.openApplication(at: url, configuration: opening)
            // Only a window that the person there could see counts. An application also keeps windows that never
            // show (an overlay as large as the display, a closed main window): such a window cannot be moved, and
            // the picture under it would be whatever else is on that display.
            var found: SCWindow?
            for turn in 0..<120 where found == nil {
                try await Task.sleep(nanoseconds: 250_000_000)
                let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: false)
                let own = content.windows
                    .filter { $0.owningApplication?.bundleIdentifier == bundle && $0.windowLayer == 0 && $0.frame.width > 200 && $0.frame.height > 150 }
                let largest: ([SCWindow]) -> SCWindow? = { $0.max { $0.frame.width * $0.frame.height < $1.frame.width * $1.frame.height } }
                found = largest(own.filter { $0.isOnScreen })
                guard found == nil, let app = NSRunningApplication.runningApplications(withBundleIdentifier: bundle).first else { continue }
                if turn == 20 {
                    // It has run for five seconds with no window on screen, so it is not just starting: bring it
                    // back from hidden, and ask it for a window as a click on its Dock icon does.
                    if app.isHidden { app.unhide() }
                    opening.activates = true
                    _ = try? await NSWorkspace.shared.openApplication(at: url, configuration: opening)
                    note("the application shows no window; asked it for one")
                }
                if turn >= 12 {
                    // A hidden application shows again first: its windows are listed, and none would be seen.
                    if app.isHidden { app.unhide() }
                    // A window that is minimized or on another Space is not on screen, and Accessibility lists it.
                    let listed = attribute(AXUIElementCreateApplication(app.processIdentifier), kAXWindowsAttribute) as? [AXUIElement] ?? []
                    let ids = Set(listed.compactMap { element -> CGWindowID? in
                        var id: CGWindowID = 0
                        return axWindowID(element, &id) == .success ? id : nil
                    })
                    found = largest(own.filter { ids.contains($0.windowID) })
                }
            }
            guard let window = found else { fail("\(bundle) has no window", code: screenLocked() ? Exit.locked : Exit.failed) }
            let made = HostSession(window: window, wire: wire)
            // Where the person there has the window, read before any display is made.
            made.original = window.frame
            // Until the picture is ready the viewer's messages are dropped, except what it says it reads.
            wire.onFrame { kind, body in
                guard kind == .input, let message = try? JSONSerialization.jsonObject(with: body) as? [String: Any] else { return }
                made.greet(message)
            }
            try await made.start(fps: 60)

            // An application that does not answer Accessibility cannot be moved to a display of its own. It is
            // shown where it is, and only its own windows are captured.
            let asked = AXUIElementCreateApplication(made.pid)
            AXUIElementSetMessagingTimeout(asked, 3)
            var listedWindows: AnyObject?
            var answer = AXUIElementCopyAttributeValue(asked, kAXWindowsAttribute as CFString, &listedWindows)
            // An application that is still starting, or busy, does not answer in time: it is asked again before
            // that counts. One that refuses Accessibility says so at once.
            var asks = 1
            AXUIElementSetMessagingTimeout(asked, 1)
            while answer == .cannotComplete, asks < 4 {
                try await Task.sleep(nanoseconds: 1_000_000_000)
                answer = AXUIElementCopyAttributeValue(asked, kAXWindowsAttribute as CFString, &listedWindows)
                asks += 1
            }
            if answer == .apiDisabled || answer == .cannotComplete || answer == .notImplemented {
                made.inPlace = true
                made.appURL = url
                note("Accessibility does not answer for the application (\(answer.rawValue)); it is shown where it is")
                onCleanup { made.letGo() }
                try await made.captureDisplay()
            } else {
                // One host per process. Keep the lock through window restoration and process exit.
                let directory = try FileManager.default.url(for: .applicationSupportDirectory, in: .userDomainMask,
                                                            appropriateFor: nil, create: true)
                    .appendingPathComponent("com.rendis.lazyworker.mirror-slots", isDirectory: true)
                try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true,
                                                        attributes: [.posixPermissions: 0o700])
                let pair = directory.path.withCString { LWReserveHostDisplays($0) }
                guard pair.fd >= 0 else { fail("no available virtual display pair") }
                var screen = try await VirtualScreen.make(width: size.0, height: size.1, serial: pair.primary)
                guard screen != nil else { fail("no virtual display") }
                try await Task.sleep(nanoseconds: 1_000_000_000)
                var online: UInt32 = 0
                guard CGGetOnlineDisplayList(0, nil, &online) == .success, online > 0 else { fail("cannot count displays") }
                if online == 1 {
                    // A device with no screen: the first display takes the place of the main one, with the Spaces
                    // that were there, and the app gets a second one with a Space of its own.
                    made.screens.append(screen!)
                    guard let second = try await VirtualScreen.make(width: size.0, height: size.1, serial: pair.desk) else { fail("no second virtual display") }
                    screen = second
                    try await Task.sleep(nanoseconds: 1_000_000_000)
                    note("no screen here, a desk display was made")
                }
                made.screens.append(screen!)
                try await Task.sleep(nanoseconds: 500_000_000)
                let area = screen!.bounds
                made.ownScreen = area
                // The window fills its own screen, under that screen's menu bar.
                made.inputQueue.sync { made.leaveFullScreen() }
                // When the mirror ends, held keys are let go and the window goes back where the person there had it.
                // The keys come up at once, whatever the input queue waits for; the window has a second to go back.
                onCleanup {
                    made.letGo()
                    let done = DispatchSemaphore(value: 0)
                    made.inputQueue.async {
                        // Nothing pins the window from here on. The other windows of the app go back with it.
                        made.fixed = nil
                        made.giveBack()
                        done.signal()
                    }
                    _ = done.wait(timeout: .now() + 1)
                }
                made.inputQueue.async {
                    made.control(["x": Double(area.minX), "y": Double(area.minY) + 30, "w": Double(area.width), "h": Double(area.height) - 30])
                }
                try await Task.sleep(nanoseconds: 2_500_000_000)
                try await made.captureDisplay()
            }

            wire.onFrame { kind, body in
                switch kind {
                case .input: made.inputQueue.async { made.input(body) }
                case .pulse where body.count == 8:
                    var answer = body
                    answer.append(be(nowNs()))
                    wire.send(.pulse, answer)
                default: break
                }
            }
            made.frames.async { made.connect() }
            session = made
        } catch { fail("\(error.localizedDescription)") }
    }
    // The application loop, not a bare run loop: it takes the window server's events, and only then does this
    // program hear that the displays were arranged again (another mirror started or ended).
    NSApplication.shared.run()
    _ = session
}

func runView(title: String?, waiting: String?, spanish: Bool, closeAfter: Int, place: URL?, quiet: Bool) {
    // The mirror forwards input as it comes: the system must not put its timers together while it is in the background.
    let awake = ProcessInfo.processInfo.beginActivity(options: [.userInitiated, .latencyCritical], reason: "mirror")
    let app = NSApplication.shared
    app.setActivationPolicy(.regular)
    let viewer = Viewer(wire: Wire(), title: title, waiting: waiting, spanish: spanish, closeAfter: closeAfter, place: place, quiet: quiet)
    app.delegate = viewer
    app.run()
    _ = awake
}

func usage() -> Never {
    fail("""
    usage: mirror status | mirror badges | mirror displays | mirror request screenRecording|accessibility | mirror host --bundle <bundle id> [--path <absolute path>] [--size WxH] [--automatic yes] | mirror view [--title <text>] [--waiting <text>] [--language en|es] [--close-after <minutes>] [--place <file>] [--quiet yes]
    """, code: 2)
}

// A closed pipe (the app that reads standard error or output is gone) is an answer, never a reason to die by a signal.
signal(SIGPIPE, SIG_IGN)

switch CommandLine.arguments.dropFirst().first {
case "status":
    printStatus()
case "badges":
    // The Dock may not answer: the read ends by itself, and the list goes without labels.
    alarm(3)
    let json = try! JSONSerialization.data(withJSONObject: dockBadges(), options: [.sortedKeys])
    FileHandle.standardOutput.write(json + Data("\n".utf8))
case "displays":
    // 191 old displays take 4 s, and more while every app asks at once. The read still ends by itself.
    alarm(60)
    guard let online = onlineDisplays() else { fail("cannot read the displays") }
    let json = try! JSONSerialization.data(withJSONObject: oldDisplays(in: displayProfiles, registered: registeredDisplays(), online: online))
    FileHandle.standardOutput.write(json + Data("\n".utf8))
case "request":
    guard CommandLine.arguments.count == 3 else { usage() }
    request(CommandLine.arguments[2])
case "host":
    guard let bundle = arg("bundle"), !bundle.isEmpty, bundle.range(of: "^[A-Za-z0-9.-]+$", options: .regularExpression) != nil else { usage() }
    var size = (1440, 900)
    if let text = arg("size") {
        guard let parsed = parseSize(text) else { usage() }
        size = parsed
    }
    guard #available(macOS 12.3, *), VirtualScreen.available else { fail("unsupported", code: Exit.unsupported) }
    let path = arg("path")
    if let path, !path.hasPrefix("/") { usage() }
    runHost(bundle: bundle, path: path, size: size, automatic: arg("automatic") == "yes")
case "view":
    // The app says its language; alone, the system's first language decides.
    let spanish = arg("language").map { $0 == "es" } ?? (Locale.preferredLanguages.first?.hasPrefix("es") ?? false)
    let closeAfter = min(max(arg("close-after").flatMap(Int.init) ?? 0, 0), 24 * 60)
    runView(title: arg("title"), waiting: arg("waiting"), spanish: spanish, closeAfter: closeAfter, place: arg("place").map(URL.init(fileURLWithPath:)), quiet: arg("quiet") == "yes")
default:
    usage()
}
