// host: one app, captured on a display of its own (ScreenCaptureKit), encoded as H.264 with low latency
// (VideoToolbox) and written to the wire. The input that comes back is applied in Input.swift.

import AppKit
import ApplicationServices
import ScreenCaptureKit
import VideoToolbox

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
    var stream: SCStream?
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
        let stream = SCStream(filter: filter, configuration: config, delegate: self)
        try stream.addStreamOutput(self, type: .screen, sampleHandlerQueue: frames)
        try await stream.startCapture()
        self.stream = stream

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
        if kill(pid, 0) != 0, errno == ESRCH { finish("the application quit") }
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
        if goneTicks >= 12 { finish("the application has no window any more") }
    }

    /// What the Dock there shows on the application's icon goes to the viewer, which shows it on its own icon.
    /// Runs on the scan queue, every four seconds.
    func badge() {
        guard live, readsBadge, let bundle = NSRunningApplication(processIdentifier: pid)?.bundleIdentifier else { return }
        let label = dockBadges()[bundle] ?? ""
        guard label != lastBadge else { return }
        lastBadge = label
        wire.send(.badge, Data(label.utf8))
    }

    func finish(_ why: String) -> Never {
        note(why)
        cleanUp()
        exit(0)
    }

    /// The name and icon of the app and the name of this device, for the mirror's title bar.
    func info() {
        let app = NSRunningApplication(processIdentifier: pid)
        let about: [String: Any] = ["name": app?.localizedName ?? "", "device": Foundation.Host.current().localizedName ?? ""]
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
    func watchMove() {
        guard let fixed, let element, !handed, CGEventSource.buttonState(.combinedSessionState, button: .left) else { return }
        var point = CGPoint.zero
        guard let place = attribute(element, kAXPositionAttribute) else { return }
        AXValueGetValue(place as! AXValue, .cgPoint, &point)
        guard abs(point.x - fixed.minX) > 1 || abs(point.y - fixed.minY) > 1 else { return }
        handed = true
        if let here = CGEvent(source: nil)?.location {
            CGEvent(mouseEventSource: nil, mouseType: .leftMouseUp, mouseCursorPosition: here, mouseButton: .left)?.post(tap: .cghidEventTap)
        }
        var back = fixed.origin
        if let value = AXValueCreate(.cgPoint, &back) { AXUIElementSetAttributeValue(element, kAXPositionAttribute as CFString, value) }
        wire.send(.moved, Data([0]))
        note("a drag moved the window; handed to the viewer")
    }

    /// Puts the window back at its place and size once the button is up.
    func pin() {
        guard let fixed, let element = axWindow(), CGEventSource.buttonState(.combinedSessionState, button: .left) == false else { return }
        var point = CGPoint.zero, size = CGSize.zero
        guard let place = attribute(element, kAXPositionAttribute), let extent = attribute(element, kAXSizeAttribute) else { return }
        AXValueGetValue(place as! AXValue, .cgPoint, &point)
        AXValueGetValue(extent as! AXValue, .cgSize, &size)
        if abs(point.x - fixed.minX) > 1 || abs(point.y - fixed.minY) > 1 {
            var back = fixed.origin
            if let value = AXValueCreate(.cgPoint, &back) { AXUIElementSetAttributeValue(element, kAXPositionAttribute as CFString, value) }
        }
        if abs(size.width - fixed.width) > 1 || abs(size.height - fixed.height) > 1 {
            var whole = fixed.size
            if let value = AXValueCreate(.cgSize, &whole) { AXUIElementSetAttributeValue(element, kAXSizeAttribute as CFString, value) }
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
        fail("capture stopped: \(error.localizedDescription)")
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer buffer: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen,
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
        guard shown else { return }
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
