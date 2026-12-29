// What macOS keeps of the displays that this program made. ColorSync registers each display by its identity and
// writes a profile for it, for every user, and never takes them out: a restart keeps them. The versions that gave each
// mirror a new identity left one of each for every mirror. This only lists them; taking them out needs an administrator.

import ColorSync
import CoreGraphics
import Foundation

/// How a display of this program says who made it.
enum OwnDisplay {
    /// "LW", as the maker and as the model.
    static let maker: UInt32 = 0x4c57
    static let name = "Lazy Worker"
    static let deskName = "Lazy Worker desk"
    /// The identities that mirrors use again and again (`DisplaySlots.h`). Their records do not pile up, so they stay.
    static let reused = UInt32(LWMirrorFirstSerial)..<UInt32(LWMirrorFirstSerial) + 2 * UInt32(LWMirrorSlots)
}

struct DisplayIdentity: Equatable {
    let maker, model, serial: UInt32
}

let displayProfiles = URL(fileURLWithPath: "/Library/ColorSync/Profiles/Displays", isDirectory: true)

/// The display that an ICC profile was made for, from its `mmod` tag: maker, model and serial number.
func displayIdentity(ofProfile data: Data) -> DisplayIdentity? {
    let bytes = [UInt8](data)
    func number(_ at: Int) -> Int? {
        guard at >= 0, at <= bytes.count - 4 else { return nil }
        return bytes[at..<at + 4].reduce(0) { $0 << 8 | Int($1) }
    }
    let mmod = 0x6d6d_6f64
    guard let tags = number(128), tags <= 256 else { return nil }
    for tag in 0..<tags where number(132 + 12 * tag) == mmod {
        guard let start = number(136 + 12 * tag), number(start) == mmod,
              let maker = number(start + 8), let model = number(start + 12), let serial = number(start + 16) else { return nil }
        return DisplayIdentity(maker: UInt32(maker), model: UInt32(model), serial: UInt32(serial))
    }
    return nil
}

/// The UUIDs of the displays of this program that macOS still keeps, that are not connected and that no mirror uses
/// again. A profile says whose it is by its content. A registered display with no profile says it only by its name.
func oldDisplays(in folder: URL, registered: [String: String], online: Set<String>) -> [String] {
    var old = Set<String>()
    var known = Set<String>()
    for file in (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? [] where file.pathExtension == "icc" {
        // The name is `<display>-<UUID>.icc`.
        guard let id = UUID(uuidString: String(file.deletingPathExtension().lastPathComponent.suffix(36)))?.uuidString,
              let data = try? Data(contentsOf: file, options: .mappedIfSafe), let display = displayIdentity(ofProfile: data) else { continue }
        known.insert(id)
        if display.maker == OwnDisplay.maker, display.model == OwnDisplay.maker, !OwnDisplay.reused.contains(display.serial) { old.insert(id) }
    }
    for (id, name) in registered where !known.contains(id) && (name == OwnDisplay.name || name == OwnDisplay.deskName) { old.insert(id) }
    return old.subtracting(online).sorted()
}

/// The displays that ColorSync has registered: their UUIDs and their names.
func registeredDisplays() -> [String: String] {
    final class Found { var names: [String: String] = [:] }
    let found = Found()
    ColorSyncIterateDeviceProfiles({ info, into in
        guard let info = info as NSDictionary?, let into else { return true }
        let key = { (name: Unmanaged<CFString>) in info[name.takeUnretainedValue() as String] }
        if key(kColorSyncDeviceClass) as? String == kColorSyncDisplayDeviceClass.takeUnretainedValue() as String,
           let id = key(kColorSyncDeviceID), CFGetTypeID(id as CFTypeRef) == CFUUIDGetTypeID(),
           let text = CFUUIDCreateString(nil, (id as! CFUUID)) as String? {
            Unmanaged<Found>.fromOpaque(into).takeUnretainedValue().names[text] = key(kColorSyncDeviceDescription) as? String ?? ""
        }
        return true
    }, Unmanaged.passUnretained(found).toOpaque())
    return found.names
}

/// The UUIDs of the displays that are connected now, or nothing when the system does not say.
func onlineDisplays() -> Set<String>? {
    var ids = [CGDirectDisplayID](repeating: 0, count: 128)
    var count: UInt32 = 0
    guard CGGetOnlineDisplayList(128, &ids, &count) == .success, count < 128 else { return nil }
    return Set(ids.prefix(Int(count)).compactMap { id in
        CGDisplayCreateUUIDFromDisplayID(id).flatMap { CFUUIDCreateString(nil, $0.takeRetainedValue()) as String? }
    })
}
