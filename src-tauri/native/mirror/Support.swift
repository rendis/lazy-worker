// Small helpers shared by every part of the mirror helper.

import AppKit
import ApplicationServices

/// Exit codes the app reads: 0 clean end, 1 error, 3 this system cannot mirror, 4 a permission is missing, 6 the person
/// here uses the app, 5 the screen is locked.
enum Exit {
    static let failed: Int32 = 1
    static let unsupported: Int32 = 3
    static let permission: Int32 = 4
    static let locked: Int32 = 5
    static let inUse: Int32 = 6
    // How a viewer ended, for the app that opens its window again (`MirrorEnd` in `platform/app_mirror.rs`). 0 is that
    // the other device or the app ended it, and nobody said why.
    /// The person closed the window, the one there stopped the capture, or nobody used it for the time that was chosen.
    static let closed: Int32 = 10
    /// The system closes every application: it shuts down, restarts, or the person logs out.
    static let system: Int32 = 11
    /// The application there is over, which also happens when that device shuts down.
    static let gone: Int32 = 12
}

/// Whether the screen of this device is locked. Its applications show no window then.
func screenLocked() -> Bool {
    let session = CGSessionCopyCurrentDictionary() as? [String: Any]
    return session?["CGSSessionScreenIsLocked"] as? Bool ?? false
}

/// The exit code of a program that is asked to end, or whose other end left.
var endCode: Int32 = 0

/// One diagnostic line on standard error. Standard output carries frames and nothing else.
/// Written with `write(2)` and its errors ignored: once the app that reads the lines is gone, a write fails with EPIPE
/// (SIGPIPE is ignored), and `FileHandle` would raise an exception there and abort before the window goes back.
func note(_ text: String) {
    let line = Array(("mirror: " + text.replacingOccurrences(of: "\n", with: " ") + "\n").utf8)
    line.withUnsafeBytes { raw in
        var done = 0
        while done < raw.count {
            let n = Darwin.write(2, raw.baseAddress! + done, raw.count - done)
            if n > 0 { done += n } else if n < 0, errno == EINTR { continue } else { return }
        }
    }
}

private var droppedKinds = Set<String>()
private let droppedLock = NSLock()

/// A frame that could not be read is dropped and noted once for its kind, never a reason to end the mirror:
/// the other end may be a later version. Only a broken connection ends it.
func dropped(_ kind: String) {
    droppedLock.lock()
    let first = droppedKinds.insert(kind).inserted
    droppedLock.unlock()
    if first { note("a \(kind) frame could not be read and was dropped") }
}

/// Names this process in the Dock and the application switcher, which show the name of the program's bundle (here
/// the host app's). The call is LaunchServices' own and unlisted, so it is looked up at run time: a system without it
/// keeps the old name. The name is text from another device: no control characters, at most 120 characters.
func showAs(_ name: String) {
    let clean = String(String.UnicodeScalarView(name.unicodeScalars.filter { !CharacterSet.controlCharacters.contains($0) }).prefix(120))
        .trimmingCharacters(in: .whitespaces)
    guard !clean.isEmpty,
          let services = dlopen("/System/Library/Frameworks/CoreServices.framework/CoreServices", RTLD_LAZY),
          let get = dlsym(services, "_LSGetCurrentApplicationASN"),
          let set = dlsym(services, "_LSSetApplicationInformationItem"),
          let key = dlsym(services, "_kLSDisplayNameKey")?.assumingMemoryBound(to: CFString?.self).pointee
    else { return }
    typealias Current = @convention(c) () -> CFTypeRef?
    typealias SetItem = @convention(c) (Int32, CFTypeRef?, CFString, CFString, UnsafeMutableRawPointer?) -> Int32
    guard let asn = unsafeBitCast(get, to: Current.self)() else { return }
    _ = unsafeBitCast(set, to: SetItem.self)(-2, asn, key, clean as CFString, nil)
}

private let cleanupLock = NSLock()
private var cleanupWork: (() -> Void)?
private var cleaning = false

/// What puts this device back as it was (held keys, the window) before the program ends, by any way out.
func onCleanup(_ work: @escaping () -> Void) {
    cleanupLock.lock(); cleanupWork = work; cleanupLock.unlock()
}

/// Runs that once. A second caller while it runs waits here: the first one ends the program.
func cleanUp() {
    cleanupLock.lock()
    if cleaning {
        cleanupLock.unlock()
        while true { sleep(1) }
    }
    cleaning = true
    let work = cleanupWork
    cleanupWork = nil
    cleanupLock.unlock()
    work?()
}

func fail(_ text: String, code: Int32 = Exit.failed) -> Never {
    note(text)
    cleanUp()
    exit(code)
}

func be<T: FixedWidthInteger>(_ value: T) -> Data {
    withUnsafeBytes(of: value.bigEndian) { Data($0) }
}

func readBE<T: FixedWidthInteger & UnsignedInteger>(_ data: Data, _ at: Int, _: T.Type) -> T {
    var value: UInt64 = 0
    for i in 0..<MemoryLayout<T>.size { value = (value << 8) | UInt64(data[data.startIndex + at + i]) }
    return T(value)
}

func arg(_ name: String) -> String? {
    let all = CommandLine.arguments
    guard let i = all.firstIndex(of: "--" + name), i + 1 < all.count else { return nil }
    return all[i + 1]
}

/// A `WxH` argument, each side within a sane range.
func parseSize(_ text: String) -> (Int, Int)? {
    let parts = text.split(separator: "x").compactMap { Int($0) }
    guard parts.count == 2, (320...8192).contains(parts[0]), (320...8192).contains(parts[1]) else { return nil }
    return (parts[0], parts[1])
}

/// A number from the wire that is safe to use: finite and not absurd.
func number(_ value: Any?, within limit: Double = 1e6) -> Double? {
    guard let number = value as? Double, number.isFinite, abs(number) <= limit else { return nil }
    return number
}

/// Whether an application is in front now. Accessibility answers for this instant; the workspace's own value is only as
/// new as the last turn of the main run loop.
func isInFront(_ pid: pid_t) -> Bool {
    var focused: CFTypeRef?
    if AXUIElementCopyAttributeValue(AXUIElementCreateSystemWide(), kAXFocusedApplicationAttribute as CFString, &focused) == .success,
       let focused, CFGetTypeID(focused) == AXUIElementGetTypeID() {
        var owner: pid_t = 0
        if AXUIElementGetPid(focused as! AXUIElement, &owner) == .success { return owner == pid }
    }
    return NSWorkspace.shared.frontmostApplication?.processIdentifier == pid
}

/// Seconds since the pointer or the keyboard was last used, whoever sent it. Reading it needs no permission.
func inputIdle() -> Double {
    let types: [CGEventType] = [.mouseMoved, .leftMouseDragged, .leftMouseDown, .rightMouseDown, .keyDown, .flagsChanged, .scrollWheel]
    return types.map { CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: $0) }.min() ?? .infinity
}

/// When a helper last posted input, for the mirrors that start later: the system forgets `Posted` with the last helper
/// that ends, and the input of a viewer whose connection was lost would then look like the person here. The date of a
/// file in this user's own temporary folder says it.
enum LastPosted {
    static let file = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("lazy-worker.app-mirror.posted")

    static func keep(age: Double = Posted.age(), in file: URL = file) {
        guard age.isFinite, age < Self.age(in: file) else { return }
        try? Data().write(to: file)
        try? FileManager.default.setAttributes([.modificationDate: Date(timeIntervalSinceNow: -age)], ofItemAtPath: file.path)
    }

    static func age(in file: URL = file) -> Double {
        guard let at = try? FileManager.default.attributesOfItem(atPath: file.path)[.modificationDate] as? Date else { return .infinity }
        return max(0, -at.timeIntervalSinceNow)
    }
}

/// Whether the person here has the application in front and used this device in the last five minutes. What a helper of
/// Lazy Worker posted is not theirs (`Posted`, `LastPosted`).
func inUseHere(_ bundle: String) -> Bool {
    NSRunningApplication.runningApplications(withBundleIdentifier: bundle).contains { isInFront($0.processIdentifier) }
        && Posted.isLocalInput(idle: inputIdle(), within: 300, remoteAge: .infinity, postedAge: min(Posted.age(), LastPosted.age()))
}

/// The label that the Dock shows on the icon of each open application (the red count of what waits there), by
/// bundle id. It reads the Dock through Accessibility and never asks for it: without the permission there is none.
func dockBadges() -> [String: String] {
    guard AXIsProcessTrusted(),
          let dock = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.dock").first
    else { return [:] }
    let app = AXUIElementCreateApplication(dock.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 1)
    func read(_ element: AXUIElement, _ name: String) -> AnyObject? {
        var value: AnyObject?
        return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
    }
    var found: [String: String] = [:]
    for list in read(app, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
        for item in read(list, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
            guard read(item, kAXSubroleAttribute) as? String == "AXApplicationDockItem",
                  let label = read(item, "AXStatusLabel") as? String, !label.isEmpty,
                  let url = read(item, kAXURLAttribute) as? URL, let id = Bundle(url: url)?.bundleIdentifier
            else { continue }
            found[id] = String(label.prefix(8))
        }
    }
    return found
}

/// Posts one event where real input enters, and says so to the other mirrors first (`Posted`).
func postHID(_ event: CGEvent?) {
    guard let event else { return }
    Posted.mark()
    event.post(tap: .cghidEventTap)
}
