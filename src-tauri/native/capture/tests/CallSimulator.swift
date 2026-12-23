// A program that says it is in calls, as Teams does, so the detection is tested on what macOS really gives and nobody has
// to be in a meeting. The idea is meeting-transcriber's `tools/meeting-simulator` (github.com/pasrom/meeting-transcriber,
// MIT). It makes no sound, opens no microphone and shows no window. `src/meetings/calls/real_tests.rs` builds it inside a
// throwaway bundle with the id of Teams and drives it with one command a line on its input:
//   start NAME    takes the two assertions of a call
//   end NAME      lets them go
// It ends, and macOS lets go of what it held, when its input closes.

import Foundation
import IOKit.pwr_mgt

var calls: [String: [IOPMAssertionID]] = [:]

while let line = readLine() {
    let words = line.split(separator: " ").map(String.init)
    guard words.count == 2 else { continue }
    if words[0] == "start" {
        calls[words[1]] = (0..<2).map { _ in
            var id: IOPMAssertionID = 0
            IOPMAssertionCreateWithName(kIOPMAssertPreventUserIdleDisplaySleep as CFString, IOPMAssertionLevel(kIOPMAssertionLevelOn), "Microsoft Teams Call in progress" as CFString, &id)
            return id
        }
    } else {
        calls.removeValue(forKey: words[1])?.forEach { IOPMAssertionRelease($0) }
    }
}
