// Small helpers shared by every part of the mirror helper.

import AppKit
import ApplicationServices

/// Exit codes the app reads: 0 clean end, 1 error, 3 this system cannot mirror, 4 a permission is missing.
enum Exit {
    static let failed: Int32 = 1
    static let unsupported: Int32 = 3
    static let permission: Int32 = 4
}

func nowNs() -> UInt64 { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) }

/// One diagnostic line on standard error. Standard output carries frames and nothing else.
func note(_ text: String) {
    let line = "mirror: " + text.replacingOccurrences(of: "\n", with: " ") + "\n"
    FileHandle.standardError.write(Data(line.utf8))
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
