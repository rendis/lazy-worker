import AppKit
import Carbon

// A tiny ink surface makes transparent hit-testing observable away from existing marks.
final class Ink: NSView {
    private var path = NSBezierPath()
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with event: NSEvent) {
        path.move(to: convert(event.locationInWindow, from: nil))
    }
    override func mouseDragged(with event: NSEvent) {
        path.line(to: convert(event.locationInWindow, from: nil))
        needsDisplay = true
    }
    override func draw(_ dirtyRect: NSRect) {
        NSColor.systemRed.setStroke()
        path.lineWidth = 4
        path.stroke()
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
app.finishLaunching()
guard let screen = NSScreen.main else { fatalError("Requires a graphical login") }
let area = screen.visibleFrame
let test = !CommandLine.arguments.contains("--interactive")
func window(_ frame: NSRect, _ style: NSWindow.StyleMask) -> NSWindow {
    NSWindow(contentRect: frame, styleMask: style, backing: .buffered, defer: false)
}
let target = window(area.insetBy(dx: area.width * 0.35, dy: area.height * 0.35), [.titled])
target.title = "Underlying test window"
let ink = window(test ? target.frame : area, [.borderless])
ink.isOpaque = false
// A completely clear borderless window can have holes in the mouse hit region.
ink.backgroundColor = NSColor.black.withAlphaComponent(0.01)
ink.hasShadow = false
ink.level = .floating
ink.contentView = Ink()
let board = window(area.insetBy(dx: area.width * 0.2, dy: area.height * 0.2), [.titled, .resizable])
board.title = "Floating board"
board.level = .floating
board.backgroundColor = .white
board.contentView = Ink()
var previous: NSRect?
let toolbarWindow = NSPanel(contentRect: NSRect(x: area.midX - 165, y: area.maxY - 100, width: 330, height: 44),
                    styleMask: [.titled, .nonactivatingPanel], backing: .buffered, defer: false)
toolbarWindow.title = "Whiteboard • drag here"
toolbarWindow.hidesOnDeactivate = false
toolbarWindow.level = .statusBar
final class Controls: NSObject {
    private var clicks = 0
    @objc func countClick(_ button: NSButton) {
        clicks += 1
        button.title = "Underlying clicks: \(clicks)"
    }
    @objc func toggle() {
        board.orderOut(nil)
        ink.ignoresMouseEvents.toggle()
        toolbarWindow.title = ink.ignoresMouseEvents ? "Cursor • drag here" : "Ink • drag here"
    }
    @objc func showBoard() {
        if board.isVisible {
            board.orderOut(nil)
        } else {
            ink.ignoresMouseEvents = true
            board.orderFrontRegardless()
        }
    }
    @objc func expand() {
        if !board.isVisible { showBoard() }
        if let saved = previous {
            board.setFrame(saved, display: true)
            previous = nil
        } else {
            previous = board.frame
            board.setFrame(board.screen?.visibleFrame ?? area, display: true)
        }
    }
    @objc func quit() { app.terminate(nil) }
}
let controls = Controls()
target.contentView = NSButton(title: "Click through the overlay", target: controls, action: #selector(Controls.countClick(_:)))
let stack = NSStackView(views: [
    NSButton(title: "Cursor / Ink", target: controls, action: #selector(Controls.toggle)),
    NSButton(title: "Board", target: controls, action: #selector(Controls.showBoard)),
    NSButton(title: "Expand", target: controls, action: #selector(Controls.expand)),
    NSButton(title: "Quit", target: controls, action: #selector(Controls.quit))
])
toolbarWindow.contentView = stack

let ident = EventHotKeyID(signature: 0x57425043, id: 1)
var hotKey: EventHotKeyRef?
var eventType = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
let handlerStatus = InstallEventHandler(GetApplicationEventTarget(), { _, event, _ in
    var received = EventHotKeyID()
    guard let event, GetEventParameter(event, EventParamName(kEventParamDirectObject),
        EventParamType(typeEventHotKeyID), nil, MemoryLayout<EventHotKeyID>.size, nil, &received) == noErr,
        received.signature == ident.signature, received.id == ident.id else { return OSStatus(eventNotHandledErr) }
    controls.toggle()
    return noErr
}, 1, &eventType, nil, nil)
let shortcutStatus = RegisterEventHotKey(UInt32(kVK_ANSI_B), UInt32(controlKey | optionKey | cmdKey),
                                        ident, GetApplicationEventTarget(), 0, &hotKey)
guard handlerStatus == noErr, shortcutStatus == noErr else { fatalError("Shortcut unavailable") }
target.orderFrontRegardless()
ink.orderFrontRegardless()
toolbarWindow.orderFrontRegardless()
if test {
    let point = NSPoint(x: target.frame.midX, y: target.frame.midY)
    func requireHit(_ window: NSWindow) {
        let end = Date().addingTimeInterval(2)
        repeat {
            if NSWindow.windowNumber(at: point, belowWindowWithWindowNumber: 0) == window.windowNumber { return }
            RunLoop.current.run(until: Date().addingTimeInterval(0.02))
        } while Date() < end
        fputs("Window Server hit target differed from expected window\n", stderr)
        exit(1)
    }
    func sendShortcutEvent() {
        var event: EventRef?
        precondition(CreateEvent(nil, OSType(kEventClassKeyboard), UInt32(kEventHotKeyPressed),
                                 0, 0, &event) == noErr)
        var id = ident
        precondition(SetEventParameter(event, EventParamName(kEventParamDirectObject),
            EventParamType(typeEventHotKeyID), MemoryLayout<EventHotKeyID>.size, &id) == noErr)
        precondition(SendEventToEventTarget(event, GetApplicationEventTarget()) == noErr)
        ReleaseEvent(event)
    }
    requireHit(ink)
    sendShortcutEvent()
    requireHit(target)
    sendShortcutEvent()
    requireHit(ink)
    controls.showBoard()
    requireHit(board)
    let original = board.frame
    controls.expand()
    precondition(board.frame == screen.visibleFrame)
    controls.expand()
    precondition(board.frame == original)
    controls.showBoard()
    requireHit(target)
    print("PASS overlay → underlying window → overlay; board hit, expand, restore, park; global shortcut registered and handler dispatched")
    if let hotKey { UnregisterEventHotKey(hotKey) }
} else {
    app.run()
}
