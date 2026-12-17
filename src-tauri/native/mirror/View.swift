// view: decodes the picture that the host sends, shows it in a window, and sends the mouse, keys and scroll back.

import AppKit
import VideoToolbox

final class MirrorView: NSView {
    var send: (([String: Any]) -> Void)?
    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    /// The size of the picture, in points of the other device.
    var picture = NSSize.zero
    /// The keys that went down in this window and have not come up yet.
    var held: Set<UInt16> = []

    /// The part of the view that the picture takes: all of it, or less with bars at two sides (full screen).
    var pictureArea: NSRect {
        guard picture.width > 0, picture.height > 0, bounds.width > 0, bounds.height > 0 else { return bounds }
        let scale = min(bounds.width / picture.width, bounds.height / picture.height)
        let size = NSSize(width: picture.width * scale, height: picture.height * scale)
        return NSRect(x: bounds.midX - size.width / 2, y: bounds.midY - size.height / 2, width: size.width, height: size.height)
    }

    func at(_ event: NSEvent) -> (Double, Double) {
        let point = convert(event.locationInWindow, from: nil)
        let area = pictureArea
        return (Double((point.x - area.minX) / area.width), Double(1 - (point.y - area.minY) / area.height))
    }

    /// The window stops taking keys: every key that went down here comes up on the other device, which would
    /// never hear its release otherwise.
    func releaseAll() {
        for key in held { send?(["t": "key", "c": Int(key), "d": false, "f": 0]) }
        held = []
    }

    func mouse(_ kind: String, _ button: Int, _ event: NSEvent) {
        let (x, y) = at(event)
        send?(["t": "mouse", "k": kind, "b": button, "x": x, "y": y, "n": kind == "move" ? 0 : event.clickCount, "f": flags(event)])
    }

    func flags(_ event: NSEvent) -> UInt64 {
        UInt64(event.modifierFlags.intersection(.deviceIndependentFlagsMask).rawValue)
    }

    var lastDown: NSEvent?
    override func mouseDown(with event: NSEvent) { lastDown = event; mouse("down", 0, event) }
    override func mouseUp(with event: NSEvent) { mouse("up", 0, event) }
    override func mouseDragged(with event: NSEvent) { mouse("drag", 0, event) }
    override func rightMouseDown(with event: NSEvent) { mouse("down", 1, event) }
    override func rightMouseUp(with event: NSEvent) { mouse("up", 1, event) }
    override func rightMouseDragged(with event: NSEvent) { mouse("drag", 1, event) }
    override func otherMouseDown(with event: NSEvent) { mouse("down", 2, event) }
    override func otherMouseUp(with event: NSEvent) { mouse("up", 2, event) }
    override func otherMouseDragged(with event: NSEvent) { mouse("drag", 2, event) }
    override func mouseMoved(with event: NSEvent) {
        guard pictureArea.contains(convert(event.locationInWindow, from: nil)) else { return }
        mouse("move", 0, event)
    }

    override func scrollWheel(with event: NSEvent) {
        let (x, y) = at(event)
        var message: [String: Any] = [
            "t": "scroll", "dx": Double(event.scrollingDeltaX), "dy": Double(event.scrollingDeltaY),
            "x": x, "y": y, "p": event.hasPreciseScrollingDeltas, "f": flags(event),
        ]
        // AppKit and Core Graphics number the phases of a gesture differently.
        let phases: [UInt: Int] = [1: 1, 4: 2, 8: 4, 16: 8, 32: 128]
        let momentum: [UInt: Int] = [1: 1, 4: 2, 8: 3]
        if let phase = phases[event.phase.rawValue] { message["ph"] = phase }
        if let phase = momentum[event.momentumPhase.rawValue] { message["mp"] = phase }
        send?(message)
    }

    override func keyDown(with event: NSEvent) {
        held.insert(event.keyCode)
        send?(["t": "key", "c": Int(event.keyCode), "d": true, "f": flags(event)])
    }
    override func keyUp(with event: NSEvent) {
        held.remove(event.keyCode)
        send?(["t": "key", "c": Int(event.keyCode), "d": false, "f": flags(event)])
    }
    override func flagsChanged(with event: NSEvent) {
        let kinds: [UInt16: NSEvent.ModifierFlags] = [
            54: .command, 55: .command, 56: .shift, 60: .shift, 58: .option, 61: .option, 59: .control, 62: .control, 57: .capsLock,
        ]
        guard let modifier = kinds[event.keyCode] else { return }
        // The flags say whether some key of this kind is down, not which: with both Shift keys down, the release
        // of one still reads as down. So a change of a key that is down here is its release.
        let some = event.modifierFlags.contains(modifier)
        let down = event.keyCode == 57 ? some : some && !held.contains(event.keyCode)
        if down { held.insert(event.keyCode) } else { held.remove(event.keyCode) }
        send?(["t": "key", "c": Int(event.keyCode), "d": down, "f": flags(event)])
    }
    // A shortcut goes to the mirrored app, not to this one.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        keyDown(with: event)
        return true
    }
}

/// Covers the picture while the person at the other device uses the window: it takes every pointer event, so nothing
/// reaches the picture behind it.
final class InUseOverlay: NSView {
    override func mouseDown(with event: NSEvent) {}
    override func mouseUp(with event: NSEvent) {}
    override func mouseDragged(with event: NSEvent) {}
    override func rightMouseDown(with event: NSEvent) {}
    override func rightMouseUp(with event: NSEvent) {}
    override func otherMouseDown(with event: NSEvent) {}
    override func scrollWheel(with event: NSEvent) {}
    override func mouseMoved(with event: NSEvent) {}
}

final class Viewer: NSObject, NSApplicationDelegate, NSWindowDelegate {
    let wire: Wire
    let title: String?
    let view = MirrorView()
    var panel: NSWindow?
    var format: CMVideoFormatDescription?
    var session: VTDecompressionSession?
    var beat: DispatchSourceTimer?
    var remote = NSSize.zero
    var placed = false
    /// Whether the other device was told what this version reads.
    var greeted = false
    /// The loading state: a spinner, the word, and the title, until the first picture arrives.
    let waiting = NSTextField(labelWithString: "")
    let spinner = NSProgressIndicator()
    let loading = NSStackView()
    var shown: IOSurfaceRef?
    /// The decoder gives the buffer back to its pool when nobody holds it, and would draw the next frame over the one in view.
    var shownBuffer: CVPixelBuffer?
    let badge = NSImageView()
    /// The person at the other device is using the window: the picture is covered by this, with a way to resume.
    let inUse = InUseOverlay()
    let inUseLabel = NSTextField(labelWithString: "")
    var inUseOn = false
    var resumeButton: NSButton?
    var deviceName = ""
    var lastShown = true
    var presence: DispatchSourceTimer?
    var level = arg("quality") ?? "sharp"
    /// Minutes of idleness before the mirror closes itself, or `0` to stay open until closed.
    var closeAfter: Int

    /// The words come from the app, in its language (`--waiting`). Alone, the system language decides.
    let spanish: Bool

    init(wire: Wire, title: String?, waiting words: String?, spanish: Bool, closeAfter: Int = 0) {
        self.wire = wire
        self.title = title
        self.spanish = spanish
        self.closeAfter = max(0, closeAfter)
        waiting.stringValue = words.flatMap { $0.isEmpty ? nil : $0 } ?? (spanish ? "Abriendo…" : "Opening…")
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let panel = NSWindow(
            contentRect: NSRect(x: 80, y: 80, width: 640, height: 400),
            styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        panel.center()
        panel.title = title ?? "Mirror"
        // The Dock and the application switcher show the same words as the title bar ("<App> · <device>").
        if let title, !title.isEmpty { showAs(title) }
        // The app's icon, marked as remote, before its name in the title bar.
        let accessory = NSTitlebarAccessoryViewController()
        accessory.layoutAttribute = .leading
        badge.frame = NSRect(x: 0, y: 0, width: 26, height: 20)
        badge.imageScaling = .scaleProportionallyDown
        accessory.view = badge
        panel.addTitlebarAccessoryViewController(accessory)
        menus()
        view.wantsLayer = true
        view.layer?.contentsGravity = .resizeAspect
        view.layer?.backgroundColor = NSColor.black.cgColor
        panel.delegate = self
        panel.collectionBehavior = [.fullScreenPrimary]
        view.send = { [weak self] message in
            // Nothing is sent to a window that is in use there, except what leads out of it.
            if self?.inUseOn == true, ["mouse", "scroll", "key"].contains(message["t"] as? String ?? "") { return }
            guard let body = try? JSONSerialization.data(withJSONObject: message) else { return }
            self?.wire.send(.input, body)
        }
        panel.contentView = view
        spinner.style = .spinning
        spinner.controlSize = .regular
        spinner.isIndeterminate = true
        spinner.isDisplayedWhenStopped = false
        spinner.startAnimation(nil)
        waiting.textColor = .secondaryLabelColor
        waiting.font = .systemFont(ofSize: 15)
        loading.orientation = .vertical
        loading.alignment = .centerX
        loading.spacing = 10
        loading.addArrangedSubview(spinner)
        loading.addArrangedSubview(waiting)
        if let title, !title.isEmpty {
            let name = NSTextField(labelWithString: title)
            name.textColor = .tertiaryLabelColor
            name.font = .systemFont(ofSize: 12)
            loading.addArrangedSubview(name)
        }
        loading.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(loading)
        NSLayoutConstraint.activate([loading.centerXAnchor.constraint(equalTo: view.centerXAnchor), loading.centerYAnchor.constraint(equalTo: view.centerYAnchor)])
        buildInUse()
        panel.acceptsMouseMovedEvents = true
        panel.makeFirstResponder(view)
        panel.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        self.panel = panel

        wire.onFrame { [weak self] kind, body in
            guard let self else { return }
            // Local control frame from the app on this device: update before `hello` without triggering `greeted`.
            if kind == .closeAfter {
                guard body.count >= 2 else { return dropped("closeAfter") }
                let minutes = min(Int(readBE(body, 0, UInt16.self)), 24 * 60)
                self.closeAfter = minutes
                if self.greeted { self.view.send?(["t": "closeAfter", "minutes": minutes]) }
                return
            }
            if !self.greeted {
                // What this version reads beyond the first ones: the other device sends a `badge` frame only when
                // asked, because an older viewer ends on a frame it does not know. It is said at the first frame,
                // because the other device drops what arrives before it is ready.
                self.greeted = true
                self.view.send?(["t": "hello", "badge": true, "state": true, "reason": true, "closeAfter": self.closeAfter])
            }
            switch kind {
            case .format: self.setFormat(body)
            case .frame: self.decode(body)
            case .geometry: self.setGeometry(body)
            case .info: self.setInfo(body)
            case .moved:
                // The host's window was dragged: this window follows the same drag, with the press still held.
                DispatchQueue.main.async {
                    guard NSEvent.pressedMouseButtons & 1 != 0, let down = self.view.lastDown else { return }
                    self.panel?.performDrag(with: down)
                }
            case .front:
                // The person asked for this application again: bring its window forward.
                DispatchQueue.main.async {
                    NSApp.activate(ignoringOtherApps: true)
                    if self.panel?.isMiniaturized == true { self.panel?.deminiaturize(nil) }
                    self.panel?.makeKeyAndOrderFront(nil)
                }
            case .level: self.setLevel(body)
            case .badge:
                // The count that waits in the application there, on this window's icon in the Dock.
                let label = body.count <= 256 ? String(decoding: body, as: UTF8.self) : ""
                // Blank is the host's way to say it cleared (a frame with no text is also accepted).
                let text = label.trimmingCharacters(in: .whitespacesAndNewlines)
                DispatchQueue.main.async { NSApp.dockTile.badgeLabel = text.isEmpty ? nil : String(text.prefix(8)) }
            case .state: self.setInUse(body.first == 1)
            case .reason: self.setEnded(body)
            case .pulse, .input, .closeAfter: break
            }
        }
        wire.start()
        wire.endOnTerminate(drain: true)
        presence = DispatchSource.makeTimerSource(queue: .main)
        presence?.schedule(deadline: .now() + 60, repeating: 60)
        presence?.setEventHandler { [weak self] in self?.present() }
        presence?.resume()
        beat = pulse(wire, on: DispatchQueue(label: "mirror.view.pulse"))
    }

    /// Lazy Worker's icon: the app's own, beside whose program this one sits, else a `badge.png` of this bundle.
    static let ownIcon: NSImage? = {
        let beside = Bundle.main.executableURL?.resolvingSymlinksInPath().deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Resources/icon.icns")
        if let beside, let icon = NSImage(contentsOf: beside) { return icon }
        return Bundle.main.url(forResource: "badge", withExtension: "png").flatMap { NSImage(contentsOf: $0) }
    }()

    /// The app's icon with a mark at its corner that says it runs on another device.
    func remoteIcon(_ icon: NSImage) -> NSImage {
        let side: CGFloat = 256
        return NSImage(size: NSSize(width: side, height: side), flipped: false) { rect in
            icon.draw(in: rect)
            // Lazy Worker's own icon at the corner says who shows this app.
            let mark = NSRect(x: side * 0.5, y: 0, width: side * 0.5, height: side * 0.5)
            if let ours = Viewer.ownIcon {
                let shadow = NSShadow()
                shadow.shadowBlurRadius = 10
                shadow.shadowColor = NSColor.black.withAlphaComponent(0.45)
                shadow.set()
                ours.draw(in: mark)
            }
            return true
        }
    }

    func setInfo(_ body: Data) {
        guard body.count >= 4 else { return dropped("info") }
        let length = Int(readBE(body, 0, UInt32.self))
        guard length <= body.count - 4,
              let about = try? JSONSerialization.jsonObject(with: body.subdata(in: body.startIndex + 4..<body.startIndex + 4 + length)) as? [String: Any]
        else { return dropped("info") }
        // The icon comes from another device: only a PNG of at most 256 points a side and 512 KiB is decoded.
        let picture = body.subdata(in: body.startIndex + 4 + length..<body.endIndex)
        let signature: [UInt8] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]
        let plain = picture.count >= 24 && picture.count <= 512 * 1024 && Array(picture.prefix(8)) == signature
            && readBE(picture, 16, UInt32.self) <= 256 && readBE(picture, 20, UInt32.self) <= 256
        let icon = plain ? NSImage(data: picture) : nil
        DispatchQueue.main.async {
            let name = String((about["name"] as? String ?? "").prefix(80)), device = String((about["device"] as? String ?? "").prefix(80))
            // A title given on the command line is the app's own choice and stays.
            self.deviceName = device
            if self.title == nil, !name.isEmpty { showAs(device.isEmpty ? name : "\(name) · \(device)") }
            self.showInUseText()
            if self.title == nil {
                if !name.isEmpty { self.panel?.title = name }
                let remote = self.spanish ? "Remoto" : "Remote"
                self.panel?.subtitle = device.isEmpty ? remote : "\(remote) · \(device)"
            }
            if let icon {
                let marked = self.remoteIcon(icon)
                self.badge.image = marked
                NSApp.applicationIconImage = marked
            }
            self.view.send?(["t": "quality", "level": self.level])
        }
    }

    /// A menu bar of its own: Quit, and the picture quality the person picks.
    func menus() {
        let bar = NSMenu()
        let appItem = NSMenuItem()
        let appMenu = NSMenu()
        appMenu.addItem(withTitle: spanish ? "Cerrar esta ventana" : "Close this window", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "")
        appItem.submenu = appMenu
        bar.addItem(appItem)
        let qualityItem = NSMenuItem()
        let quality = NSMenu(title: spanish ? "Calidad" : "Quality")
        let levels = spanish
            ? [("Nítida", "sharp"), ("Equilibrada", "balanced"), ("Ligera", "light")]
            : [("Sharp", "sharp"), ("Balanced", "balanced"), ("Light", "light")]
        for (title, value) in levels {
            let item = NSMenuItem(title: title, action: #selector(pick(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = value
            item.state = value == level ? .on : .off
            quality.addItem(item)
        }
        qualityItem.submenu = quality
        bar.addItem(qualityItem)
        NSApp.mainMenu = bar
    }

    @objc func pick(_ item: NSMenuItem) {
        guard let value = item.representedObject as? String else { return }
        level = value
        item.menu?.items.forEach { $0.state = $0 === item ? .on : .off }
        view.send?(["t": "quality", "level": value])
    }

    /// The level the other device uses now. On a slow connection it is lower than the one picked: the check is on
    /// the level in use, and the picked one keeps a dash.
    func setLevel(_ body: Data) {
        guard let step = body.first, step <= 2 else { return dropped("level") }
        let used = ["sharp", "balanced", "light"][Int(step)]
        DispatchQueue.main.async {
            for item in NSApp.mainMenu?.items.last?.submenu?.items ?? [] {
                let value = item.representedObject as? String
                item.state = value == used ? .on : value == self.level ? .mixed : .off
            }
        }
    }

    // MARK: in use at the other device

    func buildInUse() {
        inUse.wantsLayer = true
        inUse.layer?.backgroundColor = NSColor.black.withAlphaComponent(0.6).cgColor
        inUse.translatesAutoresizingMaskIntoConstraints = false
        inUse.isHidden = true
        inUseLabel.textColor = .white
        inUseLabel.font = .systemFont(ofSize: 16, weight: .medium)
        inUseLabel.alignment = .center
        inUseLabel.lineBreakMode = .byTruncatingMiddle
        let resume = NSButton(title: spanish ? "Retomar" : "Resume", target: self, action: #selector(resumeMirror))
        resume.image = NSImage(systemSymbolName: "play.fill", accessibilityDescription: nil)
        resume.imagePosition = .imageLeading
        resume.bezelStyle = .rounded
        resumeButton = resume
        let stack = NSStackView(views: [inUseLabel, resume])
        stack.orientation = .vertical
        stack.alignment = .centerX
        stack.spacing = 14
        stack.translatesAutoresizingMaskIntoConstraints = false
        inUse.addSubview(stack)
        view.addSubview(inUse)
        NSLayoutConstraint.activate([
            inUse.leadingAnchor.constraint(equalTo: view.leadingAnchor), inUse.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            inUse.topAnchor.constraint(equalTo: view.topAnchor), inUse.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            stack.centerXAnchor.constraint(equalTo: inUse.centerXAnchor), stack.centerYAnchor.constraint(equalTo: inUse.centerYAnchor),
            stack.leadingAnchor.constraint(greaterThanOrEqualTo: inUse.leadingAnchor, constant: 20),
            stack.trailingAnchor.constraint(lessThanOrEqualTo: inUse.trailingAnchor, constant: -20),
        ])
        showInUseText()
    }

    func showInUseText() {
        let on = deviceName.isEmpty ? (spanish ? "el otro dispositivo" : "the other device") : deviceName
        inUseLabel.stringValue = spanish ? "En uso en \(on)" : "In use on \(on)"
    }

    func setInUse(_ on: Bool) {
        DispatchQueue.main.async {
            self.inUseOn = on
            self.inUse.isHidden = !on
            if on {
                // The keys that went down here come up there with the device's own release.
                self.view.held = []
            }
        }
    }

    /// The other device ended the mirror and said why: the words stay on the window for a moment before it closes
    /// (the program waits a few seconds when it is ended after this).
    func setEnded(_ body: Data) {
        guard let reason = body.first.flatMap(Reason.init(rawValue:)) else { return }
        let minutes = body.count >= 3 ? Int(readBE(body, 1, UInt16.self)) : (reason == .hidden ? 10 : 30)
        let span = minutes == 60 ? "1 h" : "\(minutes) min"
        let text: String
        switch reason {
        case .idle: text = spanish ? "Se cerró tras \(span) sin uso" : "Closed after \(span) without use"
        case .hidden: text = spanish ? "Se cerró tras \(span) fuera de vista" : "Closed after \(span) out of sight"
        }
        onCleanup { sleep(4) }
        DispatchQueue.main.async {
            self.inUseOn = true
            self.resumeButton?.isHidden = true
            self.inUseLabel.stringValue = text
            self.inUse.isHidden = false
            self.view.held = []
        }
    }

    @objc func resumeMirror() { view.send?(["t": "resume"]) }

    /// Once a minute, when someone is looking at this window (it is the key window and its person used the keyboard or
    /// pointer in the last 5 minutes), the other device is told so: a mirror nobody looks at ends there after a while.
    func present() {
        guard let panel, panel.isKeyWindow, panel.occlusionState.contains(.visible) else { return }
        let any = CGEventType(rawValue: ~0) ?? .null
        guard CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: any) < 300 else { return }
        view.send?(["t": "present"])
    }

    /// Nobody sees a minimized or covered window: the other device stops sending the picture until it is back,
    /// and ends the mirror when that lasts.
    func sendShown() {
        guard let panel else { return }
        let on = panel.occlusionState.contains(.visible) && !panel.isMiniaturized
        guard on != lastShown else { return }
        lastShown = on
        view.send?(["t": "shown", "on": on])
        if on { present() }
    }

    func windowDidChangeOcclusionState(_ notification: Notification) { sendShown() }

    /// Becoming the key window is being looked at: the other device hears it at once, not at the next minute.
    func windowDidBecomeKey(_ notification: Notification) { present() }

    func windowDidResignKey(_ notification: Notification) { view.releaseAll() }

    func windowDidMiniaturize(_ notification: Notification) {
        view.releaseAll()
        sendShown()
    }
    func windowDidDeminiaturize(_ notification: Notification) {
        sendShown()
        present()
    }

    func setFormat(_ body: Data) {
        guard !body.isEmpty else { return dropped("format") }
        var sets: [Data] = []
        var at = 1
        for _ in 0..<Int(body[body.startIndex]) {
            guard at + 2 <= body.count else { return dropped("format") }
            let size = Int(readBE(body, at, UInt16.self))
            guard at + 2 + size <= body.count else { return dropped("format") }
            sets.append(body.subdata(in: body.startIndex + at + 2..<body.startIndex + at + 2 + size))
            at += 2 + size
        }
        guard !sets.isEmpty else { return dropped("format") }
        let pointers = sets.map { set in
            let copy = UnsafeMutablePointer<UInt8>.allocate(capacity: set.count)
            set.copyBytes(to: copy, count: set.count)
            return UnsafePointer(copy)
        }
        defer { pointers.forEach { $0.deallocate() } }
        var made: CMVideoFormatDescription?
        CMVideoFormatDescriptionCreateFromH264ParameterSets(
            allocator: nil, parameterSetCount: sets.count, parameterSetPointers: pointers,
            parameterSetSizes: sets.map(\.count), nalUnitHeaderLength: 4, formatDescriptionOut: &made)
        guard let made else { return dropped("format") }
        if let format, CMFormatDescriptionEqual(format, otherFormatDescription: made), session != nil { return }
        format = made
        if let session { VTDecompressionSessionInvalidate(session) }
        session = nil
        let attributes: [CFString: Any] = [
            kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_32BGRA,
            kCVPixelBufferIOSurfacePropertiesKey: [:] as CFDictionary,
        ]
        VTDecompressionSessionCreate(
            allocator: nil, formatDescription: made, decoderSpecification: nil,
            imageBufferAttributes: attributes as CFDictionary, outputCallback: nil, decompressionSessionOut: &session)
    }

    /// The mirror takes the size of the window it shows, in points, and keeps its proportion.
    func setGeometry(_ body: Data) {
        guard let message = try? JSONSerialization.jsonObject(with: body) as? [String: Any],
              let width = number(message["w"], within: 20_000), let height = number(message["h"], within: 20_000),
              width >= 1, height >= 1
        else { return dropped("geometry") }
        DispatchQueue.main.async {
            guard let panel = self.panel else { return }
            let size = NSSize(width: width, height: height)
            self.view.picture = size
            // The window takes the size of the application once, and again only when that size changes: a size
            // that the person gave this window stays.
            guard size != self.remote else { return }
            self.remote = size
            panel.contentAspectRatio = size
            guard !panel.styleMask.contains(.fullScreen), panel.contentLayoutRect.size != size else { return }
            self.place(panel, size, first: !self.placed)
            self.placed = true
        }
    }

    /// Gives the window the size of the application, whole inside the screen: smaller with the same shape when the
    /// application is larger than the room, centered the first time, and afterwards where the person put it.
    func place(_ panel: NSWindow, _ size: NSSize, first: Bool) {
        guard let room = (panel.screen ?? NSScreen.main)?.visibleFrame else { return panel.setContentSize(size) }
        let bars = panel.frame.height - panel.contentLayoutRect.height
        let scale = min(1, room.width / size.width, (room.height - bars) / size.height)
        let frame = NSSize(width: (size.width * scale).rounded(.down), height: (size.height * scale).rounded(.down) + bars)
        var origin = first
            ? NSPoint(x: room.midX - frame.width / 2, y: room.midY - frame.height / 2)
            : NSPoint(x: panel.frame.minX, y: panel.frame.maxY - frame.height)
        origin.x = max(room.minX, min(origin.x, room.maxX - frame.width))
        origin.y = max(room.minY, min(origin.y, room.maxY - frame.height))
        panel.setFrame(NSRect(origin: origin, size: frame), display: true)
    }

    func windowDidEnterFullScreen(_ notification: Notification) { view.send?(["t": "window", "full": true]) }
    func windowDidExitFullScreen(_ notification: Notification) { view.send?(["t": "window", "full": false]) }

    /// A frame is [captured ns u64][sent ns u64][flags u8][H.264 data]; the two times are for latency measures only.
    func decode(_ body: Data) {
        guard let session, let format, body.count > 17 else { return }
        let data = body.subdata(in: body.startIndex + 17..<body.endIndex)
        var block: CMBlockBuffer?
        CMBlockBufferCreateWithMemoryBlock(
            allocator: nil, memoryBlock: nil, blockLength: data.count, blockAllocator: nil, customBlockSource: nil,
            offsetToData: 0, dataLength: data.count, flags: kCMBlockBufferAssureMemoryNowFlag, blockBufferOut: &block)
        guard let block else { return }
        data.withUnsafeBytes { _ = CMBlockBufferReplaceDataBytes(with: $0.baseAddress!, blockBuffer: block, offsetIntoDestination: 0, dataLength: data.count) }
        var sample: CMSampleBuffer?
        var sizes = [data.count]
        CMSampleBufferCreateReady(
            allocator: nil, dataBuffer: block, formatDescription: format, sampleCount: 1, sampleTimingEntryCount: 0,
            sampleTimingArray: nil, sampleSizeEntryCount: 1, sampleSizeArray: &sizes, sampleBufferOut: &sample)
        guard let sample else { return }
        VTDecompressionSessionDecodeFrame(session, sampleBuffer: sample, flags: [], infoFlagsOut: nil) { [weak self] status, _, image, _, _ in
            guard let self, status == noErr, let image else { return }
            DispatchQueue.main.async {
                self.shownBuffer = image
                self.shown = CVPixelBufferGetIOSurface(image)?.takeUnretainedValue()
                self.view.layer?.contents = self.shown
                if !self.loading.isHidden { self.loading.isHidden = true; self.spinner.stopAnimation(nil) }
            }
        }
    }
}
