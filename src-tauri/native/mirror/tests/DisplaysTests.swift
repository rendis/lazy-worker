// The rules that choose which display records are old. They read a folder of the test only, never the one of macOS.

import Foundation

/// A profile with what the rules read: a table with one other tag, and `mmod` with the maker, the model and the serial number.
func profile(maker: UInt32, model: UInt32, serial: UInt32) -> Data {
    func be(_ numbers: UInt32...) -> Data { numbers.reduce(into: Data()) { data, number in withUnsafeBytes(of: number.bigEndian) { data.append(contentsOf: $0) } } }
    let mmod: UInt32 = 0x6d6d_6f64
    return Data(count: 128) + be(2, 0x6465_7363, 156, 0, mmod, 156, 40) + be(mmod, 0, maker, model, serial) + Data(count: 20)
}

@main
enum DisplaysTests {
    static func main() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("lw-displays-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let own = OwnDisplay.maker, first = OwnDisplay.reused.lowerBound, last = OwnDisplay.reused.upperBound - 1
        func add(_ name: String, _ data: Data) throws -> String {
            let id = UUID().uuidString
            try data.write(to: folder.appendingPathComponent("\(name)-\(id).icc"))
            return id
        }
        let old = try add("Lazy Worker", profile(maker: own, model: own, serial: 99397))
        let desk = try add("Lazy Worker desk", profile(maker: own, model: own, serial: 99398))
        let before = try add("Lazy Worker", profile(maker: own, model: own, serial: first - 1))
        let after = try add("Lazy Worker", profile(maker: own, model: own, serial: last + 1))
        let shown = try add("Lazy Worker", profile(maker: own, model: own, serial: 99401))
        let reused = try add("Lazy Worker", profile(maker: own, model: own, serial: first))
        let reusedLast = try add("Lazy Worker desk", profile(maker: own, model: own, serial: last))
        // Displays of the person, also one that took our name, and files that are no profile.
        let monitor = try add("LG ULTRAWIDE", profile(maker: 7789, model: 30612, serial: 218624))
        let named = try add("Lazy Worker", profile(maker: 7789, model: 30612, serial: 1))
        _ = try add("Lazy Worker", Data("not a profile".utf8))
        _ = try add("Lazy Worker", profile(maker: own, model: own, serial: 5).prefix(170))
        try profile(maker: own, model: own, serial: 7).write(to: folder.appendingPathComponent("Lazy Worker.icc"))
        let unprofiled = UUID().uuidString, stranger = UUID().uuidString

        let registered = [old: "Lazy Worker", reused: "Lazy Worker", reusedLast: "Lazy Worker desk", monitor: "LG ULTRAWIDE", named: "Lazy Worker",
                          unprofiled: "Lazy Worker desk", stranger: "Lazy Worker 27"]
        let found = oldDisplays(in: folder, registered: registered, online: [shown])
        precondition(found == [old, desk, before, after, unprofiled].sorted(), "\(found)")
        precondition(oldDisplays(in: folder.appendingPathComponent("none"), registered: [:], online: []).isEmpty)
        print("DisplaysTests passed")
    }
}
