// Shared synthetic-input timestamp across Lazy Worker's macOS helpers (app mirrors and Keep Active).

import Darwin
import notify

func nowNs() -> UInt64 { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) }

/// When any Lazy Worker helper of this user last posted synthetic input, shared across processes through macOS's
/// notification center (one 64-bit state per name, `notify_set_state`). Posted events reset the system's HID idle
/// counters just like real input, so without this mark, input from another mirror or Keep Active's pointer jiggle
/// would look like the person at this device to every running mirror.
enum Posted {
    static let defaultName = "lazy-worker.app-mirror.posted.\(getuid())"
    private static let token: Int32? = open(defaultName)

    static func open(_ name: String) -> Int32? {
        var token: Int32 = 0
        return notify_register_check(name, &token) == NOTIFY_STATUS_OK ? token : nil
    }

    static func close(_ token: Int32?) {
        guard let token else { return }
        notify_cancel(token)
    }

    /// Called right before each synthetic HID event a Lazy Worker helper posts.
    static func mark(token: Int32? = Self.token, at now: UInt64 = nowNs()) {
        guard let token else { return }
        notify_set_state(token, now)
    }

    /// Seconds since any Lazy Worker helper posted input; infinity when none did or the state cannot be read.
    static func age(token: Int32? = Self.token, now: UInt64 = nowNs()) -> Double {
        guard let token else { return .infinity }
        var state: UInt64 = 0
        guard notify_get_state(token, &state) == NOTIFY_STATUS_OK, state != 0 else { return .infinity }
        return state >= now ? 0 : Double(now - state) / 1e9
    }

    /// Whether an HID idle age (`idle`) within `seconds` is newer than the last input from this viewer (`remoteAge`)
    /// or any Lazy Worker helper (`postedAge`) by at least `margin`, meaning the person at this device caused it.
    static func isLocalInput(idle: Double, within seconds: Double, remoteAge: Double, postedAge: Double, margin: Double = 0.15) -> Bool {
        idle < seconds && idle < min(remoteAge, postedAge) - margin
    }

    enum IdleClose: Equatable { case hidden, idle }

    /// Whether a mirror should close after `minutes` without use (`0` means never auto-close).
    static func idleClose(minutes: Int, shown: Bool, hiddenSinceNs: UInt64, lastActiveNs: UInt64, now: UInt64) -> IdleClose? {
        guard minutes > 0 else { return nil }
        let limit = UInt64(minutes) * 60 * 1_000_000_000
        if !shown, hiddenSinceNs != 0, now > hiddenSinceNs, now - hiddenSinceNs >= limit { return .hidden }
        if now > lastActiveNs, now - lastActiveNs >= limit { return .idle }
        return nil
    }
}
