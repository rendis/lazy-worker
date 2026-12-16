// Small helpers shared by every part of the mirror helper.

import AppKit
import ApplicationServices
import notify

/// Exit codes the app reads: 0 clean end, 1 error, 3 this system cannot mirror, 4 a permission is missing.
enum Exit {
    static let failed: Int32 = 1
    static let unsupported: Int32 = 3
    static let permission: Int32 = 4
}

func nowNs() -> UInt64 { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) }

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

/// When any mirror helper of this user last posted input, shared by all of them through the system's notification
/// center (one 64-bit state per name, `notify_set_state`). Posted events reset the system's idle counters like real
/// ones, so without it the input one mirror applies would look like the person here to every other mirror.
enum Posted {
    private static let token: Int32? = {
        var token: Int32 = 0
        return notify_register_check("lazy-worker.app-mirror.posted.\(getuid())", &token) == NOTIFY_STATUS_OK ? token : nil
    }()

    /// Called right before each event this program posts.
    static func mark() {
        guard let token else { return }
        notify_set_state(token, nowNs())
    }

    /// Seconds since any mirror posted input; infinity when none did or the state cannot be read.
    static func age() -> Double {
        guard let token else { return .infinity }
        var state: UInt64 = 0
        guard notify_get_state(token, &state) == NOTIFY_STATUS_OK, state != 0 else { return .infinity }
        let now = nowNs()
        return state >= now ? 0 : Double(now - state) / 1e9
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
