// host: one app, captured on a display of its own (ScreenCaptureKit), encoded as H.264 with low latency
// (VideoToolbox) and written to the wire. The input that comes back is applied in Input.swift.

import AppKit
import ApplicationServices
import ScreenCaptureKit
import VideoToolbox

/// Two frames within a point of each other: Accessibility rounds what it reports.
func same(_ a: CGRect, _ b: CGRect) -> Bool {
    abs(a.minX - b.minX) <= 1 && abs(a.minY - b.minY) <= 1 && abs(a.width - b.width) <= 1 && abs(a.height - b.height) <= 1
}

/// A window of the app or of one of its helper processes, as the window server lists it.
struct Spot {
    let pid: pid_t
    let id: CGWindowID
    let frame: CGRect
}

@available(macOS 12.3, *)
final class HostSession: NSObject, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
    let window: SCWindow
    /// The window in the mirror now: the one it started with, or the one that took its place.
    var shownID: CGWindowID
    /// How many checks in a row found no window of the application.
    var goneTicks = 0
    /// The quality changed the scale of the picture: the capture is set up again, and the size in points stays.
    var rescale = false
    /// How long a step up of the quality waits; it doubles each time the step did not hold.
    var stepUpWaitNs: UInt64 = 30_000_000_000
    var lastStepUpNs: UInt64 = 0
    /// The frame of the window out of full screen, when the mirror took it out.
    var windowed: CGRect?
    var lastRaiseNs: UInt64 = 0
    let pid: pid_t
    let wire: Wire
    /// The quality the viewer asked for ("sharp" until it says otherwise).
    var bitrate = 40_000_000
    /// The coarsest step the encoder may use: a lower number keeps text sharp and costs bits while the picture changes.
    var maxQP = 22
    var scale = 2.0
    /// How many times the last frame was encoded again since it came, so a still picture ends sharp.
    var refined = 0
    /// Set once the display is captured: from then on the viewer gets the picture.
    var live = false
    /// False while the window of the viewer is minimized: no frame is encoded or sent.
    var shown = true
    var lastBadge = ""
    /// The viewer said that it reads `badge` frames. An older one ends on a frame it does not know.
    var readsBadge = false
    /// The flags below are set on one queue and read on others, so they are read and written under `flagLock`.
    private let flagLock = NSLock()
    private var flags = (readsState: false, readsReason: false, paused: false, closeAfterMinutes: 0)
    private func flag<T>(_ read: (inout (readsState: Bool, readsReason: Bool, paused: Bool, closeAfterMinutes: Int)) -> T) -> T {
        flagLock.lock(); defer { flagLock.unlock() }
        return read(&flags)
    }
    /// Read on `frames`, by the ticker.
    var viewer = ViewerWatch()
    /// Minutes of idleness before the mirror ends by itself (`0` = never, the default).
    var closeAfterMinutes: Int { get { flag { $0.closeAfterMinutes } } set { flag { $0.closeAfterMinutes = newValue } } }
    /// The viewer said that it reads `state` frames ("in use there"). One that does not is resumed by its own input.
    var readsState: Bool { get { flag { $0.readsState } } set { flag { $0.readsState = newValue } } }
    /// The viewer said that it reads `reason` frames (why the host ended the mirror).
    var readsReason: Bool { get { flag { $0.readsReason } } set { flag { $0.readsReason = newValue } } }
    /// The person at this device is using it: the mirror gave the window back to them, stopped the capture, and
    /// waits for the viewer to ask to resume. It never fights the person who is here.
    var paused: Bool { get { flag { $0.paused } } set { flag { $0.paused = newValue } } }
    /// When the viewer last sent input, and when it last said that someone looks at it (the host's own clock). Under `heldLock`.
    var lastRemoteNs: UInt64 = 0
    var lastPresentNs: UInt64 = 0
    /// Since when the viewer window cannot be seen (minimized or covered), 0 while it can.
    var hiddenSinceNs: UInt64 = 0
    /// What `pin` saw at its last check, whether that check wrote, and how many writes in a row did not take.
    var pinSeen: CGRect?
    var pinWrote = false
    var pinWrites = 0
    /// When the present minute of write-backs started, and how many `pin` made in it.
    var pinMinuteNs: UInt64 = 0
    var pinMinuteWrites = 0
    /// A window in place moved to another display, and the capture is moving there.
    var moving = false
    /// A drag of the app's top bar was handed to the viewer.
    var handed = false
    var moveWatch: DispatchSourceTimer?
    var ticker: DispatchSourceTimer?
    var refiner: DispatchSourceTimer?
    var beat: DispatchSourceTimer?
    var lastEncodeNs: UInt64 = 0
    let frames = DispatchQueue(label: "mirror.frames")
    let inputQueue = DispatchQueue(label: "mirror.input")
    let scanQueue = DispatchQueue(label: "mirror.scan")
    /// The capture, none while the mirror gives way.
    var stream: SCStream?
    /// What the display's capture shows, to start it again on a resume.
    var captured: SCContentFilter?
    var session: VTCompressionSession?
    var encodedSize = (0, 0)
    var needKey = true
    let config = SCStreamConfiguration()
    var lastSize = CGSize.zero
    var lastOrigin = CGPoint.zero
    var ticks = 0
    var element: AXUIElement?
    /// The last complete frame, sent again to a viewer that needs one while nothing changes.
    var last: CVPixelBuffer?
    var lastTime = CMTime.zero
    /// The windows of the app and its helpers that are on screen, front to back.
    var family: [Spot] = []
    let familyLock = NSLock()
    var pids: Set<pid_t> = []
    var lastButtonNs: UInt64 = 0
    /// When the app last could not be brought to the front.
    var lastFrontFailNs: UInt64 = 0
    /// The keys and buttons that went down in the app and have not come up yet.
    var heldKeys: Set<UInt16> = []
    var heldButtons: Set<Int> = []
    let heldLock = NSLock()
    /// What the mirror took the window out of, to put it back at the end.
    var wasFullScreen = false
    var wasMinimized = false
    /// The quality the person picked (0 sharp, 1 balanced, 2 light), and how many steps a slow connection took off it.
    var chosen = 0
    var lowered = 0
    var lastSkipNs: UInt64 = 0
    var skippingSinceNs: UInt64 = 0
    var lastStepNs: UInt64 = 0
    /// The most bytes that may wait to be written before frames are skipped: a fifth of a second of the picture at
    /// its present quality, so the wait is short at any speed once the quality fits the connection.
    var backlogLimit: Int { max(bitrate / 40, 150_000) }
    /// The window is where the person here has it, not on the mirror's display. Used on `inputQueue` only.
    var givenBack = false
    /// The other windows of the application that the mirror gave back: where each was on the mirror's display (from its
    /// corner), and where the person here has it. Used on `inputQueue` only.
    var companions: [(window: AXUIElement, there: CGRect, here: CGRect)] = []
    /// The viewer asked to resume, and the window is on its way. Used on `frames` only.
    var resuming = false
    /// Where the window was before the mirror moved it.
    var original: CGRect?
    /// The virtual display that the window fills.
    var ownScreen: CGRect?
    /// The frame of the display the picture is cut from.
    var area: CGRect?
    /// Where the window must stay on its display.
    var fixed: CGRect?
    /// The application does not answer Accessibility, so its window cannot be moved: it is shown where the
    /// person there has it, and it comes to the front there when it is used.
    var inPlace = false
    var appURL: URL?
    /// The displays stay alive as long as the session does.
    var screens: [VirtualScreen] = []
    let source = CGEventSource(stateID: .hidSystemState)

    init(window: SCWindow, wire: Wire) {
        self.window = window
        self.shownID = window.windowID
        self.pid = window.owningApplication?.processID ?? 0
        self.wire = wire
    }

    /// Starts a capture. It is the current one before it runs, so its first frame counts: a still window sends no other.
    func capture(_ filter: SCContentFilter) async throws {
        // `stream` and `config` are used on `frames`, whose timers run while a resume starts a capture.
        let made = try frames.sync {
            let made = SCStream(filter: filter, configuration: config, delegate: self)
            try made.addStreamOutput(self, type: .screen, sampleHandlerQueue: frames)
            stream = made
            return made
        }
        try await made.startCapture()
    }

    func start(fps: Int32) async throws {
        lastSize = window.frame.size
        config.width = Int(window.frame.width * scale)
        config.height = Int(window.frame.height * scale)
        config.minimumFrameInterval = CMTime(value: 1, timescale: fps)
        config.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
        config.queueDepth = 4
        config.showsCursor = false
        if #available(macOS 14.0, *) { config.ignoreShadowsSingleWindow = true }
        let filter = SCContentFilter(desktopIndependentWindow: window)
        try await capture(filter)

        let moveWatch = DispatchSource.makeTimerSource(queue: frames)
        moveWatch.schedule(deadline: .now() + 0.25, repeating: .milliseconds(16), leeway: .milliseconds(2))
        moveWatch.setEventHandler { [weak self] in self?.watchMove() }
        moveWatch.resume()
        self.moveWatch = moveWatch

        let ticker = DispatchSource.makeTimerSource(queue: frames)
        ticker.schedule(deadline: .now() + 0.25, repeating: 0.25)
        ticker.setEventHandler { [weak self] in
            guard let self else { return }
            self.watchApp()
            self.followDisplay()
            self.faster()
            self.follow()
            self.followPlace()
            self.watchLocal()
            // A window that could not go back at once, or that appears there later, does so now.
            if self.paused, !self.resuming, self.ticks % 4 == 0 { self.inputQueue.async { self.giveBack() } }
            self.watchIdle()
            if self.viewer.gone(heard: self.wire.heardPulse()) { self.finish("the viewer went silent") }
            self.pin()
            let tick = self.ticks
            self.scanQueue.async {
                self.scan(tick)
                if tick % 16 == 0 { self.badge() }
            }
            self.ticks += 1
        }
        ticker.resume()
        self.ticker = ticker

        // The capture gives a frame only when the window changes, so the last one would keep the quality
        // it got in the rush. While nothing changes, it is encoded again a few times.
        let refiner = DispatchSource.makeTimerSource(queue: frames)
        refiner.schedule(deadline: .now() + 0.05, repeating: .milliseconds(8), leeway: .milliseconds(1))
        refiner.setEventHandler { [weak self] in
            guard let self, self.live, let last = self.last else { return }
            let now = nowNs(), since = now - min(now, self.lastEncodeNs)
            if self.refined < 4, since > 70_000_000 {
                self.refined += 1
                self.encode(last, at: CMClockGetTime(CMClockGetHostTimeClock()), again: true)
            }
        }
        refiner.resume()
        self.refiner = refiner
    }

    /// The viewer is there: tell it the size and the app, and send the picture at once.
    func connect() {
        live = true
        needKey = true
        refined = 0
        touchRemote()
        touchPresent()
        geometry()
        info()
        beat = pulse(wire, on: frames)
        if let last { encode(last, at: lastTime) }
        note("viewer ready")
    }

    /// The three levels a person picks from in the mirror. A pick starts again from that level.
    func quality(_ level: String) {
        chosen = ["sharp", "balanced", "light"].firstIndex(of: level) ?? 0
        lowered = 0
        stepUpWaitNs = 30_000_000_000
        apply(chosen)
    }

    /// A connection slower than the picture takes one step off the quality, at most once a second, and gets it
    /// back after half a minute with no frame skipped. One large frame on a fast connection is no reason: frames
    /// must have been skipped for a while without a break. A step up that did not hold doubles the wait for the
    /// next one (up to 8 minutes), so a connection that stays slow keeps a steady picture.
    func slower() {
        let now = nowNs()
        lastSkipNs = now
        if skippingSinceNs == 0 { skippingSinceNs = now }
        guard now &- skippingSinceNs > 300_000_000 else { return }
        guard chosen + lowered < 2, now &- lastStepNs > 1_000_000_000 else { return }
        if lastStepUpNs != 0, now &- lastStepUpNs < 15_000_000_000 { stepUpWaitNs = min(stepUpWaitNs * 2, 480_000_000_000) }
        lowered += 1
        lastStepNs = now
        apply(chosen + lowered)
        note("the connection is slower than the picture: quality step \(chosen + lowered)")
    }

    func faster() {
        let now = nowNs()
        guard lowered > 0, now &- lastSkipNs > stepUpWaitNs, now &- lastStepNs > stepUpWaitNs else { return }
        lowered -= 1
        lastStepNs = now
        lastStepUpNs = now
        apply(chosen + lowered)
        note("the connection keeps up: quality step \(chosen + lowered)")
    }

    func apply(_ step: Int) {
        let (rate, cap, factor): (Int, Int, Double)
        switch step {
        case 2: (rate, cap, factor) = (4_000_000, 38, 1)
        case 1: (rate, cap, factor) = (12_000_000, 30, 2)
        default: (rate, cap, factor) = (40_000_000, 22, 2)
        }
        bitrate = rate
        maxQP = cap
        if let session {
            VTSessionSetProperty(session, key: kVTCompressionPropertyKey_AverageBitRate, value: rate as CFNumber)
            VTSessionSetProperty(session, key: kVTCompressionPropertyKey_MaxAllowedFrameQP, value: cap as CFNumber)
        }
        if factor != scale {
            scale = factor
            rescale = true
        }
        refined = 0
        // The viewer shows the level in use in its menu, also when it is not the one the person picked.
        if live { wire.send(.level, Data([UInt8(step)])) }
    }

    /// The application quit, or its window closed: the mirror shows the window that took its place, or ends.
    /// A window that was minimized or hidden from the mirror comes back, because nobody could bring it back from here.
    func watchApp() {
        guard live else { return }
        if kill(pid, 0) != 0, errno == ESRCH { finish("the application quit", reason: .over) }
        // While the person here has the window, what they hide, minimize, close or take to another Space is theirs:
        // a resume finds the window again (`takeAgain`), and only then does one that is gone end the mirror.
        if paused {
            goneTicks = 0
            return
        }
        let shown = (CGWindowListCopyWindowInfo([.optionIncludingWindow], shownID) as? [[String: Any]])?.first
        if shown?[kCGWindowIsOnscreen as String] as? Bool == true {
            goneTicks = 0
            return
        }
        if shown != nil {
            if let app = NSRunningApplication(processIdentifier: pid), app.isHidden {
                app.unhide()
                return
            }
            if let element, attribute(element, kAXMinimizedAttribute) as? Bool == true {
                AXUIElementSetAttributeValue(element, kAXMinimizedAttribute as CFString, kCFBooleanFalse)
                return
            }
        }
        let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
        var next: (CGWindowID, CGFloat)?
        for entry in list {
            guard entry[kCGWindowOwnerPID as String] as? pid_t == pid, entry[kCGWindowLayer as String] as? Int == 0,
                  let id = entry[kCGWindowNumber as String] as? CGWindowID,
                  let raw = entry[kCGWindowBounds as String], let frame = CGRect(dictionaryRepresentation: raw as! CFDictionary),
                  frame.width > 200, frame.height > 150
            else { continue }
            if next == nil || frame.width * frame.height > next!.1 { next = (id, frame.width * frame.height) }
        }
        if let next {
            shownID = next.0
            inputQueue.async { self.element = nil }
            goneTicks = 0
            note("the window closed; another window of the application takes its place")
            return
        }
        goneTicks += 1
        if goneTicks >= 12 { finish("the application has no window any more", reason: .over) }
    }

    /// What the Dock there shows on the application's icon goes to the viewer, which shows it on its own icon.
    /// Runs on the scan queue, every four seconds.
    func badge() {
        guard live, readsBadge, let bundle = NSRunningApplication(processIdentifier: pid)?.bundleIdentifier else { return }
        let label = dockBadges()[bundle] ?? ""
        guard label != lastBadge else { return }
        lastBadge = label
        // A viewer that reads `state` frames also reads an empty one, which clears the badge. An older viewer ends on
        // an empty frame, so it gets one space, which it shows as a badge with no text: it has no way to clear one.
        wire.send(.badge, Data((label.isEmpty && !readsState ? " " : label).utf8))
    }

    /// Ends the mirror. A viewer that reads `reason` frames is told why first (`code`, see `Reason`, with the
    /// configured minutes in bytes 1..2 for viewers that read them), and the frame is written before the program
    /// ends, waiting one second at most for a viewer that no longer reads.
    func finish(_ why: String, reason code: Reason? = nil, minutes: Int? = nil) -> Never {
        note(why)
        if let code, readsReason {
            var payload = Data([code.rawValue])
            if let minutes, minutes > 0 { payload.append(be(UInt16(min(minutes, Int(UInt16.max))))) }
            wire.send(.reason, payload)
            wire.flush(within: 1)
        }
        cleanUp()
        exit(0)
    }

    /// The name and icon of the app and the name of this device, for the mirror's title bar.
    func info() {
        let app = NSRunningApplication(processIdentifier: pid)
        // `why`: this version says when the application is over, so an end with no reason is a lost connection.
        let about: [String: Any] = ["name": app?.localizedName ?? "", "device": Foundation.Host.current().localizedName ?? "", "why": true]
        guard let json = try? JSONSerialization.data(withJSONObject: about) else { return }
        var body = be(UInt32(json.count))
        body.append(json)
        if let icon = app?.icon {
            let side = 256
            if let bitmap = NSBitmapImageRep(
                bitmapDataPlanes: nil, pixelsWide: side, pixelsHigh: side, bitsPerSample: 8, samplesPerPixel: 4,
                hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) {
                NSGraphicsContext.saveGraphicsState()
                NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
                icon.draw(in: NSRect(x: 0, y: 0, width: side, height: side))
                NSGraphicsContext.restoreGraphicsState()
                if let png = bitmap.representation(using: .png, properties: [:]) { body.append(png) }
            }
        }
        wire.send(.info, body)
    }

    func geometry() {
        guard let body = try? JSONSerialization.data(withJSONObject: ["w": Double(lastSize.width), "h": Double(lastSize.height)]) else { return }
        wire.send(.geometry, body)
    }

    /// The app has a display of its own and nobody looks at it: capture the part of the display under the window,
    /// so that what the app opens over it (menus, dialogs, popovers, other windows) is in the picture.
    ///
    /// A window that could not be moved (`inPlace`) is captured on the display where it is, and still only the
    /// windows of its application: the person's other windows are never in the picture.
    func captureDisplay() async throws {
        // Only the first capture of a window in place must succeed. Later ones follow the window, and a window
        // that is for a moment nowhere (dragged past the edge of every display) keeps the picture it had.
        let first = area == nil
        guard let frame = bounds(), frame.width > 1 else {
            if inPlace, first { fail("the window has no place") }
            return
        }
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        guard let display = content.displays.first(where: { $0.frame.contains(CGPoint(x: frame.midX, y: frame.midY)) }) else {
            if inPlace, first { fail("no display under the window") }
            note("no display under the window")
            return
        }
        // Only the display made for this application is ever captured: a window that did not move there stays
        // on a display with the person's other windows.
        if !inPlace {
            guard let ownScreen, display.frame.intersects(ownScreen), display.frame.size == ownScreen.size else {
                fail("the window did not move to its own display")
            }
        }
        area = display.frame
        lastSize = frame.size
        lastOrigin = frame.origin
        config.sourceRect = frame.offsetBy(dx: -display.frame.minX, dy: -display.frame.minY)
        config.width = Int(frame.width * scale)
        config.height = Int(frame.height * scale)
        // Only the app and its helper processes: another app that has a window on this display stays out.
        let bundle = NSRunningApplication(processIdentifier: pid)?.bundleIdentifier ?? "-"
        let own = content.applications.filter { $0.processID == pid || $0.bundleIdentifier.hasPrefix(bundle + ".") }
        guard !own.isEmpty else {
            if inPlace, !first { return }
            fail("the application has no window on its display")
        }
        let filter = SCContentFilter(display: display, including: own, exceptingWindows: [])
        captured = filter
        try await stream?.updateContentFilter(filter)
        try await stream?.updateConfiguration(config)
        // A window in place keeps the place the person or the application gives it, and the picture follows it.
        if !inPlace { fixed = frame }
        note("capturing display \(display.displayID) under the window, \(config.sourceRect)")
    }

    /// On a display of its own the window stays where the mirror shows it: a drag of its title bar, which the
    /// person means for the mirror, would move it inside that display and uncover what lies behind.
    /// A press that starts to move the window (the app's own top bar) is not for the app: the press is let go there,
    /// the window goes back, and the viewer moves its own window with that drag instead.
    /// Only a press that came from the viewer counts: a drag by the person at this device is theirs, and is never
    /// let go or undone (`pin` sees the move and the mirror gives way).
    func watchMove() {
        guard !paused, let fixed, let element, !handed else { return }
        heldLock.lock(); let remote = heldButtons.contains(0); heldLock.unlock()
        guard remote, CGEventSource.buttonState(.combinedSessionState, button: .left) else { return }
        var point = CGPoint.zero
        guard let place = attribute(element, kAXPositionAttribute) else { return }
        AXValueGetValue(place as! AXValue, .cgPoint, &point)
        guard abs(point.x - fixed.minX) > 1 || abs(point.y - fixed.minY) > 1 else { return }
        handed = true
        heldLock.lock(); heldButtons.remove(0); heldLock.unlock()
        if let here = CGEvent(source: nil)?.location {
            postHID(CGEvent(mouseEventSource: nil, mouseType: .leftMouseUp, mouseCursorPosition: here, mouseButton: .left))
        }
        var back = fixed.origin
        if let value = AXValueCreate(.cgPoint, &back) { AXUIElementSetAttributeValue(element, kAXPositionAttribute as CFString, value) }
        wire.send(.moved, Data([0]))
        note("a drag moved the window; handed to the viewer")
    }

    /// Puts the window back at its place and size once the button is up.
    ///
    /// The person here never reaches this: their input pauses the mirror first (`watchLocal`), which gives them the
    /// window. So a change seen here is the viewer's or the application's own: a full screen
    /// is undone (on its own display the window stays windowed, as `control` keeps it), and a frame is written back.
    /// A frame that stays as the application made it after our own write (a size it clamps) is written back three
    /// times at most, then left; and an application that keeps moving its own window gets at most
    /// `pinWritesPerMinute` write-backs a minute, then keeps the frame it chose until the minute ends.
    func pin() {
        guard !paused, let fixed, let element = axWindow(), CGEventSource.buttonState(.combinedSessionState, button: .left) == false else { return }
        var point = CGPoint.zero, size = CGSize.zero
        guard let place = attribute(element, kAXPositionAttribute), let extent = attribute(element, kAXSizeAttribute) else { return }
        AXValueGetValue(place as! AXValue, .cgPoint, &point)
        AXValueGetValue(extent as! AXValue, .cgSize, &size)
        let now = CGRect(origin: point, size: size)
        if same(now, fixed) {
            pinSeen = now
            pinWrote = false
            pinWrites = 0
            return
        }
        if attribute(element, "AXFullScreen") as? Bool == true {
            // Full screen that the viewer asked for (the green button or a shortcut in the picture).
            AXUIElementSetAttributeValue(element, "AXFullScreen" as CFString, kCFBooleanFalse)
            pinSeen = nil
            return
        }
        // What the application made of our own write is judged at the next check.
        if pinWrote {
            pinSeen = now
            pinWrote = false
            return
        }
        if let seen = pinSeen, !same(now, seen) { pinWrites = 0 }
        guard pinWrites < 3 else { return }
        let tick = nowNs()
        if tick &- pinMinuteNs > 60_000_000_000 { (pinMinuteNs, pinMinuteWrites) = (tick, 0) }
        guard pinMinuteWrites < Self.pinWritesPerMinute else { return }
        pinMinuteWrites += 1
        if pinMinuteWrites == Self.pinWritesPerMinute { note("the application keeps moving its window; it stays as it is for the rest of the minute") }
        if abs(point.x - fixed.minX) > 1 || abs(point.y - fixed.minY) > 1 {
            var back = fixed.origin
            if let value = AXValueCreate(.cgPoint, &back) { AXUIElementSetAttributeValue(element, kAXPositionAttribute as CFString, value) }
        }
        if abs(size.width - fixed.width) > 1 || abs(size.height - fixed.height) > 1 {
            var whole = fixed.size
            if let value = AXValueCreate(.cgSize, &whole) { AXUIElementSetAttributeValue(element, kAXSizeAttribute as CFString, value) }
        }
        pinWrites += 1
        pinWrote = true
        pinSeen = now
    }

    // MARK: the person at this device, and how long a mirror may sit unused

    /// The most times `pin` writes the window back in a minute.
    static let pinWritesPerMinute = 12
    /// Input here that is newer than the last input from the viewer by this much was not caused by it.
    static let localMargin = 0.15

    func touchRemote() { heldLock.lock(); lastRemoteNs = nowNs(); heldLock.unlock() }
    func touchPresent() { heldLock.lock(); lastPresentNs = nowNs(); heldLock.unlock() }

    /// Seconds since the viewer last sent input.
    func remoteAge() -> Double {
        heldLock.lock(); defer { heldLock.unlock() }
        return Double(nowNs() &- lastRemoteNs) / 1e9
    }

    /// The mirror yields to the person here: it lets go of what the viewer holds down, gives them the window where
    /// they had it, and stops the capture, so the system no longer says that the window is shared. A viewer that
    /// reads it is told, and shows "In use" and a way to resume.
    func giveWay(_ why: String) {
        guard !paused else { return }
        paused = true
        note("\(why); the mirror yields and waits")
        if readsState { wire.send(.state, Data([1])) }
        inputQueue.async {
            self.letGo()
            self.giveBack()
        }
        let running = stream
        stream = nil
        last = nil
        running?.stopCapture { error in
            if let error { note("the capture did not stop: \(error.localizedDescription)") }
        }
    }

    /// Whether the person here used the pointer or the keyboard in the last `seconds`: input that no Lazy Worker
    /// helper posted. The system's idle counters count posted events too, so input newer than the last that any
    /// mirror or Keep Active helper of this user posted (`Posted`, shared by all of them) or that this viewer sent
    /// is what counts. Reading the counters needs no permission. Input that another program posts (Screen Sharing,
    /// automation) still counts.
    func localInput(within seconds: Double) -> Bool {
        Posted.isLocalInput(idle: inputIdle(), within: seconds, remoteAge: remoteAge(), postedAge: Posted.age(), margin: Self.localMargin)
    }

    /// Input at this device that no mirror sent. Not for a window in place, which the person here is expected to use.
    func watchLocal() {
        guard live, !paused, !inPlace, fixed != nil, localInput(within: 0.5) else { return }
        giveWay("the person here is using this device")
    }

    /// Updates the idle auto-close timeout from the viewer (`0` = never). Changing to a positive limit starts the
    /// countdown from now on `frames` (where `watchIdle` runs) so an already-idle or hidden window never closes
    /// immediately from a stale timestamp.
    func setCloseAfter(_ raw: Any?) {
        guard let value = number(raw, within: 24 * 60) else { return }
        let minutes = max(0, Int(value.rounded()))
        frames.async {
            let previous = self.closeAfterMinutes
            if minutes > 0, minutes != previous {
                self.touchRemote()
                if !self.shown { self.hiddenSinceNs = nowNs() }
            }
            self.closeAfterMinutes = minutes
        }
    }

    /// A mirror closes and puts the window back only when the viewer configured an idle timeout (`closeAfterMinutes > 0`)
    /// and nobody used or looked at it for that long (whether open or minimized/covered).
    /// Only for a viewer that negotiated `reason` or `state`: an older one would see the end as a lost connection.
    func watchIdle() {
        let minutes = closeAfterMinutes
        guard live, readsReason || readsState, minutes > 0 else { return }
        heldLock.lock()
        let last = max(lastRemoteNs, lastPresentNs)
        let now = nowNs()
        heldLock.unlock()
        switch Posted.idleClose(minutes: minutes, shown: shown, hiddenSinceNs: hiddenSinceNs, lastActiveNs: last, now: now) {
        case .hidden: finish("the viewer has been out of sight for \(minutes) minutes", reason: .hidden, minutes: minutes)
        case .idle: finish("nobody has used the mirror for \(minutes) minutes", reason: .idle, minutes: minutes)
        case nil: break
        }
    }

    /// The viewer asks to take the window back: it is placed on its display again and the picture goes on. A viewer
    /// that asks again meanwhile (an older one asks with each input) changes nothing.
    func resume() {
        guard paused, !resuming, let captured else { return }
        resuming = true
        touchRemote()
        inputQueue.async {
            self.takeAgain()
            Task {
                var refused: Error?
                do { try await self.capture(captured) } catch { refused = error }
                self.frames.async {
                    self.resuming = false
                    // The system refused the capture, or stopped it at once: the person here keeps the window, and
                    // the viewer, which still shows "In use", may ask again.
                    guard refused == nil, self.stream != nil else {
                        note("the capture did not start again: \(refused?.localizedDescription ?? "it stopped")")
                        self.stream = nil
                        self.last = nil
                        self.inputQueue.async { self.giveBack() }
                        return
                    }
                    self.paused = false
                    self.pinSeen = nil
                    self.pinWrote = false
                    self.pinWrites = 0
                    self.needKey = true
                    if self.readsState { self.wire.send(.state, Data([0])) }
                    // The first frame may have come while the mirror was still paused.
                    if let last = self.last { self.encode(last, at: self.lastTime, again: true) }
                    note("resumed")
                }
            }
        }
    }

    /// Another mirror that starts or ends moves the displays: the window and the picture follow their own display.
    /// A window in place that the person there took to another display is captured there.
    func followPlace() {
        guard inPlace, !moving, let area, let frame = bounds(), frame.width > 1,
              !area.contains(CGPoint(x: frame.midX, y: frame.midY))
        else { return }
        moving = true
        Task {
            try? await self.captureDisplay()
            self.moving = false
        }
    }

    func followDisplay() {
        guard let own = screens.last, let was = ownScreen else { return }
        let now = own.bounds
        guard now.width > 1, now != was else { return }
        let (dx, dy) = (now.minX - was.minX, now.minY - was.minY)
        ownScreen = now
        fixed = fixed?.offsetBy(dx: dx, dy: dy)
        pinSeen = pinSeen?.offsetBy(dx: dx, dy: dy)
        pinWrites = 0
        area = area?.offsetBy(dx: dx, dy: dy)
        lastOrigin = CGPoint(x: lastOrigin.x + dx, y: lastOrigin.y + dy)
        note("the displays moved; following by \(Int(dx)), \(Int(dy))")
    }

    /// The capture takes the size of the window whenever it changes (and when the quality changes the scale).
    func follow() {
        guard let frame = bounds(), frame.width > 1 else { return }
        if let area, frame.origin != lastOrigin, frame.size == lastSize {
            lastOrigin = frame.origin
            config.sourceRect = frame.offsetBy(dx: -area.minX, dy: -area.minY)
            stream?.updateConfiguration(config) { _ in }
        }
        let resized = frame.size != lastSize
        guard resized || rescale else { return }
        rescale = false
        lastSize = frame.size
        lastOrigin = frame.origin
        if let area { config.sourceRect = frame.offsetBy(dx: -area.minX, dy: -area.minY) }
        config.width = Int(frame.width * scale)
        config.height = Int(frame.height * scale)
        stream?.updateConfiguration(config) { error in
            if let error { note("resize failed: \(error.localizedDescription)") }
        }
        // The size in points is the same after a change of scale, and the viewer's window keeps the size it has.
        if resized { geometry() }
    }

    /// Lists the windows of the app and of its helpers (a web view draws and takes input in a helper's window).
    func scan(_ ticks: Int) {
        if pids.isEmpty || ticks % 8 == 0 {
            let bundle = NSRunningApplication(processIdentifier: pid)?.bundleIdentifier ?? "-"
            pids = [pid]
            for app in NSWorkspace.shared.runningApplications where app.bundleIdentifier?.hasPrefix(bundle + ".") == true { pids.insert(app.processIdentifier) }
        }
        let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
        var found: [Spot] = []
        for entry in list {
            guard let owner = entry[kCGWindowOwnerPID as String] as? pid_t, pids.contains(owner),
                  let id = entry[kCGWindowNumber as String] as? CGWindowID,
                  let raw = entry[kCGWindowBounds as String], let frame = CGRect(dictionaryRepresentation: raw as! CFDictionary),
                  frame.width > 4, frame.height > 4
            else { continue }
            found.append(Spot(pid: owner, id: id, frame: frame))
        }
        familyLock.lock(); family = found; familyLock.unlock()
    }

    /// The window of the family that a point of the screen falls on; the shown window when none does.
    func target(at point: CGPoint) -> Spot {
        familyLock.lock(); defer { familyLock.unlock() }
        if let hit = family.first(where: { $0.frame.contains(point) }) { return hit }
        return Spot(pid: pid, id: shownID, frame: bounds() ?? .zero)
    }

    func bounds() -> CGRect? {
        // With the display captured, the mirror is that part of the display, whatever window is there.
        if let fixed { return fixed }
        guard let list = CGWindowListCopyWindowInfo([.optionIncludingWindow], shownID) as? [[String: Any]],
              let raw = list.first?[kCGWindowBounds as String]
        else { return nil }
        return CGRect(dictionaryRepresentation: raw as! CFDictionary)
    }

    // MARK: capture and encode

    func stream(_ stream: SCStream, didStopWithError error: Error) {
        frames.async {
            // One that the mirror stopped itself, to give way, is not the current one any more.
            guard stream === self.stream else { return }
            // One that a resume is starting is for `resume` to tell.
            if self.resuming { self.stream = nil; return }
            let why = "capture stopped: \(error.localizedDescription)"
            // The person here stopped it in the menu of the system, so the viewer does not open again by itself. After any
            // other stop (a locked screen, sleep, the system) it does.
            let known = error as NSError
            if known.domain == SCStreamErrorDomain, known.code == SCStreamError.Code.userStopped.rawValue { self.finish(why, reason: .stopped) }
            fail(why)
        }
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer buffer: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen, stream === self.stream,
              let attachments = CMSampleBufferGetSampleAttachmentsArray(buffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
              let raw = attachments.first?[.status] as? Int,
              SCFrameStatus(rawValue: raw) == .complete, let pixels = buffer.imageBuffer
        else { return }
        last = pixels
        lastTime = buffer.presentationTimeStamp
        refined = 0
        guard live else { return }
        encode(pixels, at: buffer.presentationTimeStamp)
    }

    func encode(_ pixels: CVPixelBuffer, at time: CMTime, again: Bool = false) {
        guard shown, !paused else { return }
        // The other end is slower than the picture: this frame is skipped, so the mirror shows what is there now
        // and not what was there seconds ago. The newest one is encoded again once the wait is over.
        guard wire.backlog < backlogLimit else {
            refined = 0
            slower()
            return
        }
        let size = (CVPixelBufferGetWidth(pixels), CVPixelBufferGetHeight(pixels))
        if session == nil || size != encodedSize {
            if let session { VTCompressionSessionInvalidate(session) }
            session = makeSession(size.0, size.1)
            encodedSize = size
            needKey = true
        }
        guard let session else { return }
        skippingSinceNs = 0
        lastEncodeNs = nowNs()
        let properties = needKey ? [kVTEncodeFrameOptionKey_ForceKeyFrame: true] as CFDictionary : nil
        needKey = false
        VTCompressionSessionEncodeFrame(
            session, imageBuffer: pixels, presentationTimeStamp: time, duration: .invalid,
            frameProperties: properties, infoFlagsOut: nil
        ) { [weak self] status, _, sample in
            guard status == noErr, let sample else { return }
            self?.frames.async { self?.emit(sample, again: again) }
        }
    }

    func makeSession(_ width: Int, _ height: Int) -> VTCompressionSession? {
        var made: VTCompressionSession?
        // Low latency rate control first; a size it refuses falls back to the plain encoder.
        let specs: [CFDictionary?] = [[kVTVideoEncoderSpecification_EnableLowLatencyRateControl: true] as CFDictionary, nil]
        for spec in specs {
            let status = VTCompressionSessionCreate(
                allocator: nil, width: Int32(width), height: Int32(height), codecType: kCMVideoCodecType_H264,
                encoderSpecification: spec, imageBufferAttributes: nil, compressedDataAllocator: nil,
                outputCallback: nil, refcon: nil, compressionSessionOut: &made)
            if status == noErr, made != nil { break }
        }
        guard let made else { return nil }
        VTSessionSetProperty(made, key: kVTCompressionPropertyKey_RealTime, value: kCFBooleanTrue)
        VTSessionSetProperty(made, key: kVTCompressionPropertyKey_AllowFrameReordering, value: kCFBooleanFalse)
        VTSessionSetProperty(made, key: kVTCompressionPropertyKey_ProfileLevel, value: kVTProfileLevel_H264_High_AutoLevel)
        VTSessionSetProperty(made, key: kVTCompressionPropertyKey_AverageBitRate, value: bitrate as CFNumber)
        VTSessionSetProperty(made, key: kVTCompressionPropertyKey_MaxAllowedFrameQP, value: maxQP as CFNumber)
        // Key frames only when a viewer needs one: a periodic one shows as a pulse in the picture.
        VTSessionSetProperty(made, key: kVTCompressionPropertyKey_MaxKeyFrameInterval, value: 1_000_000 as CFNumber)
        VTSessionSetProperty(made, key: kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration, value: 0 as CFNumber)
        VTCompressionSessionPrepareToEncodeFrames(made)
        return made
    }

    /// Nanoseconds of a frame time, never a crash on an invalid one.
    private func ns(_ time: CMTime) -> UInt64 {
        let seconds = time.seconds
        return seconds.isFinite && seconds > 0 ? UInt64(seconds * 1e9) : 0
    }

    func emit(_ sample: CMSampleBuffer, again: Bool) {
        guard let block = sample.dataBuffer, let format = sample.formatDescription else { return }
        let notSync = (CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false) as? [[CFString: Any]])?
            .first?[kCMSampleAttachmentKey_NotSync] as? Bool ?? false
        if !notSync {
            var count = 0
            CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                format, parameterSetIndex: 0, parameterSetPointerOut: nil, parameterSetSizeOut: nil,
                parameterSetCountOut: &count, nalUnitHeaderLengthOut: nil)
            var sets = Data([UInt8(count)])
            for i in 0..<count {
                var pointer: UnsafePointer<UInt8>?
                var size = 0
                CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                    format, parameterSetIndex: i, parameterSetPointerOut: &pointer, parameterSetSizeOut: &size,
                    parameterSetCountOut: nil, nalUnitHeaderLengthOut: nil)
                guard let pointer else { return }
                sets.append(be(UInt16(size)))
                sets.append(pointer, count: size)
            }
            wire.send(.format, sets)
        }
        let length = CMBlockBufferGetDataLength(block)
        var bytes = Data(count: length)
        bytes.withUnsafeMutableBytes { _ = CMBlockBufferCopyDataBytes(block, atOffset: 0, dataLength: length, destination: $0.baseAddress!) }
        var payload = be(ns(sample.presentationTimeStamp))
        payload.append(be(nowNs()))
        payload.append((notSync ? 0 : 1) | (again ? 2 : 0))
        payload.append(bytes)
        // A picture over the bound is dropped; the next frame starts again from a key frame.
        if !wire.send(.frame, payload) { needKey = true }
    }
}
