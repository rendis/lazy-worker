// The guide beside System Settings: a small floating panel that stays under its window while the person turns on a
// permission. Where the list of the pane takes apps (Accessibility, Screen & System Audio Recording, Full Disk
// Access), it shows Lazy Worker as a tile to drag into the list, as macOS lets a person add an app by hand; elsewhere
// it says what to turn on. It closes on its cross, when System Settings closes, when the permission is on (where
// macOS lets a process read it), or after ten minutes.
//
// The way the tile is dragged and the window is followed follows PermissionFlow (MIT, github.com/jaywcjlove/PermissionFlow):
// a file drag of the app bundle that looks like one from Finder, and the System Settings window read from the window
// server, which needs no permission.
import AppKit
import ApplicationServices

private let settingsBundle = "com.apple.systempreferences"
private let lifetime: TimeInterval = 10 * 60

/// What the guide is for, as the app passes it. Only these: anything else ends the helper.
enum GuideKind: String {
    case accessibility, screen, fullDisk, microphone, notifications, systemAudio

    /// The list of this pane takes an app dropped on it.
    var takesDrop: Bool { self == .accessibility || self == .screen || self == .fullDisk }
}

private struct GuideWords {
    let title: String
    let drop: String
    let find: String
    let drag: String
    let close: String
    let done: String

    init(spanish: Bool) {
        title = spanish ? "Enciende Lazy Worker" : "Turn on Lazy Worker"
        drop = spanish
            ? "Enciende el interruptor de Lazy Worker en la lista. Si no aparece, arrastra este icono a la lista."
            : "Turn on the switch of Lazy Worker in the list. If it is not there, drag this icon into the list."
        find = spanish
            ? "Busca Lazy Worker en la lista de arriba y enciende su interruptor."
            : "Find Lazy Worker in the list above and turn its switch on."
        drag = spanish ? "Arrastrar" : "Drag"
        close = spanish ? "Cerrar" : "Close"
        done = spanish ? "Listo, ya tiene permiso." : "Done, it has permission."
    }
}

/// True when the permission is on, where macOS lets a process read it without asking. The app is the responsible
/// process of this helper, so these read the permission of the app.
private func granted(_ kind: GuideKind) -> Bool? {
    switch kind {
    case .accessibility: return AXIsProcessTrusted()
    case .screen:
        if #available(macOS 10.15, *) { return CGPreflightScreenCaptureAccess() }
        return nil
    default: return nil
    }
}

/// The bundle of the app: this helper lives in its `Contents/MacOS`. Nothing when it runs outside a bundle.
private func appBundle() -> URL? {
    let bundle = URL(fileURLWithPath: CommandLine.arguments[0]).resolvingSymlinksInPath()
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    return bundle.pathExtension == "app" ? bundle : nil
}

/// The frame of the main System Settings window, in AppKit screen coordinates. The window server gives every app the
/// bounds of on-screen windows without a permission.
private func settingsFrame() -> NSRect? {
    guard let app = NSRunningApplication.runningApplications(withBundleIdentifier: settingsBundle).first,
          let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]],
          let primary = NSScreen.screens.first
    else { return nil }
    let frames = windows.compactMap { window -> NSRect? in
        guard window[kCGWindowOwnerPID as String] as? pid_t == app.processIdentifier,
              window[kCGWindowLayer as String] as? Int ?? 0 == 0,
              let bounds = window[kCGWindowBounds as String] as? NSDictionary,
              let rect = CGRect(dictionaryRepresentation: bounds),
              rect.width > 320, rect.height > 240
        else { return nil }
        // The window server counts from the top of the primary screen; AppKit from its bottom.
        return NSRect(x: rect.minX, y: primary.frame.height - rect.maxY, width: rect.width, height: rect.height)
    }
    return frames.max { $0.width * $0.height < $1.width * $1.height }
}

/// A file drag of the app bundle, with the types a drag from Finder carries, so the list of System Settings takes it.
private final class BundleWriter: NSObject, NSPasteboardWriting {
    let url: URL
    init(url: URL) { self.url = url }

    func writableTypes(for pasteboard: NSPasteboard) -> [NSPasteboard.PasteboardType] {
        [.fileURL, .URL, NSPasteboard.PasteboardType("NSFilenamesPboardType"), .string]
    }

    func pasteboardPropertyList(forType type: NSPasteboard.PasteboardType) -> Any? {
        switch type {
        case .fileURL, .URL: return url.absoluteString
        case NSPasteboard.PasteboardType("NSFilenamesPboardType"): return [url.path]
        case .string: return url.path
        default: return nil
        }
    }
}

/// The tile of Lazy Worker: its icon, its name and "Drag". Pressing and moving it starts the drag.
private final class DragTile: NSView, NSDraggingSource {
    let url: URL
    var onDragging: ((Bool) -> Void)?
    private var downAt: NSPoint?

    init(url: URL, words: GuideWords) {
        self.url = url
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = 12
        layer?.borderWidth = 1
        layer?.borderColor = NSColor.separatorColor.cgColor
        layer?.backgroundColor = NSColor.controlBackgroundColor.withAlphaComponent(0.6).cgColor
        let icon = NSImageView(image: NSWorkspace.shared.icon(forFile: url.path))
        icon.imageScaling = .scaleProportionallyUpOrDown
        let name = NSTextField(labelWithString: url.deletingPathExtension().lastPathComponent)
        name.font = .systemFont(ofSize: 14, weight: .semibold)
        let hand = NSImageView()
        if #available(macOS 11.0, *) {
            hand.image = NSImage(systemSymbolName: "hand.draw", accessibilityDescription: nil)
        }
        hand.contentTintColor = .secondaryLabelColor
        let drag = NSTextField(labelWithString: words.drag)
        drag.font = .systemFont(ofSize: 11)
        drag.textColor = .secondaryLabelColor
        for view in [icon, name, hand, drag] {
            view.translatesAutoresizingMaskIntoConstraints = false
            addSubview(view)
        }
        NSLayoutConstraint.activate([
            heightAnchor.constraint(equalToConstant: 52),
            icon.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 10),
            icon.centerYAnchor.constraint(equalTo: centerYAnchor),
            icon.widthAnchor.constraint(equalToConstant: 34),
            icon.heightAnchor.constraint(equalToConstant: 34),
            name.leadingAnchor.constraint(equalTo: icon.trailingAnchor, constant: 10),
            name.centerYAnchor.constraint(equalTo: centerYAnchor),
            drag.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
            drag.centerYAnchor.constraint(equalTo: centerYAnchor),
            hand.trailingAnchor.constraint(equalTo: drag.leadingAnchor, constant: -5),
            hand.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
        setAccessibilityRole(.button)
        setAccessibilityLabel("\(words.drag) \(url.deletingPathExtension().lastPathComponent)")
    }

    required init?(coder: NSCoder) { nil }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func resetCursorRects() { addCursorRect(bounds, cursor: .openHand) }
    override func mouseDown(with event: NSEvent) { downAt = convert(event.locationInWindow, from: nil) }
    override func mouseUp(with event: NSEvent) { downAt = nil }

    override func mouseDragged(with event: NSEvent) {
        guard let start = downAt else { return }
        let point = convert(event.locationInWindow, from: nil)
        guard hypot(point.x - start.x, point.y - start.y) > 4 else { return }
        downAt = nil
        let item = NSDraggingItem(pasteboardWriter: BundleWriter(url: url))
        let image = NSWorkspace.shared.icon(forFile: url.path)
        image.size = NSSize(width: 56, height: 56)
        item.setDraggingFrame(NSRect(x: point.x - 28, y: point.y - 28, width: 56, height: 56), contents: image)
        let session = beginDraggingSession(with: [item], event: event, source: self)
        session.animatesToStartingPositionsOnCancelOrFail = true
    }

    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation { .copy }
    func ignoreModifierKeys(for session: NSDraggingSession) -> Bool { true }
    func draggingSession(_ session: NSDraggingSession, willBeginAt screenPoint: NSPoint) { onDragging?(true) }
    func draggingSession(_ session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation) { onDragging?(false) }
}

/// A panel that never takes the focus from System Settings.
private final class GuidePanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }
}

private final class Guide: NSObject {
    let kind: GuideKind
    let words: GuideWords
    let panel: GuidePanel
    let note = NSTextField(wrappingLabelWithString: "")
    var timer: Timer?
    var missed = 0
    var shown = false
    let started = Date()

    init(kind: GuideKind, spanish: Bool) {
        self.kind = kind
        words = GuideWords(spanish: spanish)
        panel = GuidePanel(contentRect: NSRect(x: 0, y: 0, width: 380, height: 150),
                           styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        super.init()
        panel.level = .floating
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.hidesOnDeactivate = false
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        panel.animationBehavior = .utilityWindow
        build()
    }

    private func build() {
        let glass = NSVisualEffectView()
        glass.material = .popover
        glass.state = .active
        glass.wantsLayer = true
        glass.layer?.cornerRadius = 16
        glass.layer?.masksToBounds = true
        panel.contentView = glass

        let mark = NSImageView()
        if let url = appBundle() { mark.image = NSWorkspace.shared.icon(forFile: url.path) }
        let title = NSTextField(labelWithString: words.title)
        title.font = .systemFont(ofSize: 15, weight: .semibold)
        note.stringValue = kind.takesDrop && appBundle() != nil ? words.drop : words.find
        note.font = .systemFont(ofSize: 13)
        note.textColor = .secondaryLabelColor
        let close = NSButton(title: "", target: self, action: #selector(finish))
        close.bezelStyle = .regularSquare
        close.isBordered = false
        if #available(macOS 11.0, *) {
            close.image = NSImage(systemSymbolName: "xmark.circle.fill", accessibilityDescription: words.close)
        }
        close.contentTintColor = .tertiaryLabelColor
        close.toolTip = words.close
        close.setAccessibilityLabel(words.close)

        var views: [NSView] = [mark, title, note, close]
        var tile: DragTile?
        if kind.takesDrop, let url = appBundle() {
            let made = DragTile(url: url, words: words)
            // While the tile is dragged the panel lets the mouse through, so the drop reaches the list under it.
            made.onDragging = { [weak self] dragging in self?.panel.ignoresMouseEvents = dragging }
            views.append(made)
            tile = made
        }
        for view in views {
            view.translatesAutoresizingMaskIntoConstraints = false
            glass.addSubview(view)
        }
        var constraints = [
            glass.widthAnchor.constraint(equalToConstant: 380),
            mark.leadingAnchor.constraint(equalTo: glass.leadingAnchor, constant: 16),
            mark.topAnchor.constraint(equalTo: glass.topAnchor, constant: 14),
            mark.widthAnchor.constraint(equalToConstant: 22),
            mark.heightAnchor.constraint(equalToConstant: 22),
            title.leadingAnchor.constraint(equalTo: mark.trailingAnchor, constant: 8),
            title.centerYAnchor.constraint(equalTo: mark.centerYAnchor),
            close.trailingAnchor.constraint(equalTo: glass.trailingAnchor, constant: -12),
            close.centerYAnchor.constraint(equalTo: mark.centerYAnchor),
            close.widthAnchor.constraint(equalToConstant: 22),
            close.heightAnchor.constraint(equalToConstant: 22),
            note.leadingAnchor.constraint(equalTo: glass.leadingAnchor, constant: 16),
            note.trailingAnchor.constraint(equalTo: glass.trailingAnchor, constant: -16),
            note.topAnchor.constraint(equalTo: mark.bottomAnchor, constant: 8),
        ]
        if let tile {
            constraints += [
                tile.leadingAnchor.constraint(equalTo: glass.leadingAnchor, constant: 16),
                tile.trailingAnchor.constraint(equalTo: glass.trailingAnchor, constant: -16),
                tile.topAnchor.constraint(equalTo: note.bottomAnchor, constant: 12),
                tile.bottomAnchor.constraint(equalTo: glass.bottomAnchor, constant: -16),
            ]
        } else {
            constraints.append(note.bottomAnchor.constraint(equalTo: glass.bottomAnchor, constant: -16))
        }
        NSLayoutConstraint.activate(constraints)
        glass.layoutSubtreeIfNeeded()
        panel.setContentSize(glass.fittingSize)
    }

    func start() {
        timer = Timer.scheduledTimer(withTimeInterval: 1.0 / 20.0, repeats: true) { [weak self] _ in self?.tick() }
        tick()
    }

    /// Follows the System Settings window, and ends when it closes, when the permission is on, or after its lifetime.
    private func tick() {
        if Date().timeIntervalSince(started) > lifetime { return finish() }
        guard let frame = settingsFrame() else {
            // System Settings opens a moment after the request, and swaps its window between panes: only a long miss ends the guide.
            missed += 1
            if shown && missed > 30 { finish() } else if !shown && missed > 200 { finish() }
            if shown { panel.orderOut(nil) }
            return
        }
        missed = 0
        place(beside: frame)
        if !shown || !panel.isVisible {
            shown = true
            panel.orderFrontRegardless()
        }
        if granted(kind) == true { succeed() }
    }

    /// Under the window, over its pane (System Settings keeps a sidebar of about 220 points on the left). With no room
    /// under it, over its bottom edge instead.
    private func place(beside frame: NSRect) {
        let size = panel.frame.size
        let screen = NSScreen.screens.first { $0.frame.intersects(frame) } ?? NSScreen.main
        let visible = screen?.visibleFrame ?? frame
        let pane = NSRect(x: frame.minX + min(220, frame.width / 3), y: frame.minY, width: frame.width - min(220, frame.width / 3), height: frame.height)
        var x = pane.midX - size.width / 2
        var y = frame.minY - size.height - 10
        if y < visible.minY { y = frame.minY + 14 }
        x = min(max(x, visible.minX + 8), visible.maxX - size.width - 8)
        y = min(max(y, visible.minY + 8), visible.maxY - size.height - 8)
        let target = NSRect(x: x.rounded(), y: y.rounded(), width: size.width, height: size.height)
        if panel.frame != target { panel.setFrame(target, display: true) }
    }

    /// The permission is on: the guide says so for a moment, then ends.
    private func succeed() {
        timer?.invalidate()
        note.stringValue = words.done
        note.textColor = .systemGreen
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.6) { [weak self] in self?.finish() }
    }

    @objc func finish() {
        timer?.invalidate()
        panel.orderOut(nil)
        NSApp.terminate(nil)
    }
}

/// Runs the guide until it ends. The kind and the language come from the app; anything unknown ends at once.
func runSettingsGuide(_ arguments: [String]) -> Never {
    guard let kind = arguments.first.flatMap(GuideKind.init(rawValue:)) else { exit(EXIT_FAILURE) }
    let spanish = arguments.dropFirst().first == "es"
    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    let guide = Guide(kind: kind, spanish: spanish)
    guide.start()
    // The app ends a guide it replaces with SIGTERM: the default action ends this process.
    withExtendedLifetime(guide) { app.run() }
    exit(EXIT_SUCCESS)
}
