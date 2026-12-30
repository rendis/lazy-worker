// The wire: [kind u8][length u32 BE][payload], over this program's standard input and output.
// The other end is another device, so every length read from it is bounded.

import Foundation

enum Kind: UInt8 { case format = 1, frame = 2, geometry = 3, info = 4, pulse = 5, moved = 6, front = 7, level = 8, badge = 9, input = 10, state = 11, reason = 12, closeAfter = 13 }

/// Why the host ended a mirror by itself (the payload of a `reason` frame, one byte). `over` is that the application quit
/// or has no window any more, and `stopped` that the person there stopped the capture. A viewer that does not know one
/// ignores it.
enum Reason: UInt8 { case idle = 1, hidden = 2, over = 3, stopped = 4 }

/// The most one frame may carry. A picture of a whole display is far below it.
let maxFrame = 8 << 20

final class Wire {
    private let writer = DispatchQueue(label: "mirror.wire.write")
    private let lock = NSLock()
    private var handler: ((Kind, Data) -> Void)?
    private var queued = 0
    private var pulsed = false
    private var terminate: DispatchSourceSignal?

    /// The bytes that wait to be written: more than a moment's worth means the other end is slower than the picture.
    var backlog: Int {
        lock.lock(); defer { lock.unlock() }
        return queued
    }

    /// Whether a pulse arrived since the last time this was asked.
    func heardPulse() -> Bool {
        lock.lock(); defer { pulsed = false; lock.unlock() }
        return pulsed
    }

    /// The other end left or the app asked this program to end: it puts things back (`onCleanup`) and ends.
    private static func end() -> Never {
        cleanUp()
        exit(endCode)
    }

    /// The app ends this program with a terminate signal first, so it can put things back. With `drain`, the frames
    /// already in standard input are handled first, for at most half a second: the app may end the viewer right
    /// after it passed the host's last frame (`reason`), whose words must still show.
    func endOnTerminate(drain: Bool = false) {
        signal(SIGTERM, SIG_IGN)
        let source = DispatchSource.makeSignalSource(signal: SIGTERM, queue: DispatchQueue.global(qos: .userInitiated))
        source.setEventHandler { [self] in
            if drain { self.drain(within: 0.5) }
            Wire.end()
        }
        source.resume()
        terminate = source
    }

    init() {
        // A closed pipe is an answer (the other end left), not a reason to die by a signal.
        signal(SIGPIPE, SIG_IGN)
    }

    /// Frames that arrive before a handler is set are dropped.
    func onFrame(_ handler: @escaping (Kind, Data) -> Void) {
        lock.lock(); self.handler = handler; lock.unlock()
    }

    /// Returns false when the frame was not sent because it is over the bound.
    @discardableResult
    func send(_ kind: Kind, _ payload: Data) -> Bool {
        guard payload.count <= maxFrame else {
            note("a \(payload.count) byte frame is over the bound and was not sent")
            return false
        }
        var packet = Data([kind.rawValue])
        packet.append(be(UInt32(payload.count)))
        packet.append(payload)
        lock.lock(); queued += packet.count; lock.unlock()
        writer.async { [self] in
            Wire.writeAll(packet)
            lock.lock(); queued -= packet.count; lock.unlock()
        }
        return true
    }

    /// Returns once everything queued so far is written, so a last frame is out before the program ends, or after `seconds`:
    /// a viewer that stopped reading must not keep the program from ending.
    func flush(within seconds: Double) {
        let done = DispatchSemaphore(value: 0)
        writer.async { done.signal() }
        _ = done.wait(timeout: .now() + seconds)
    }

    private static func writeAll(_ packet: Data) {
        packet.withUnsafeBytes { raw in
            var done = 0
            while done < raw.count {
                let n = write(1, raw.baseAddress! + done, raw.count - done)
                if n > 0 { done += n; continue }
                if n < 0, errno == EINTR { continue }
                // The other end closed (EPIPE) or the pipe broke: the mirror is over.
                if n < 0, errno == EPIPE { end() }
                fail("write failed: \(String(cString: strerror(errno)))")
            }
        }
    }

    /// Reads frames until standard input closes, then ends the program cleanly. Runs on a thread of its own.
    func start() {
        let thread = Thread { [self] in readLoop() }
        thread.name = "mirror.wire.read"
        thread.qualityOfService = .userInteractive
        thread.start()
    }

    private var partial = false
    /// The read thread waits for the head of a frame, with no frame half read or being handled. Under `lock`.
    private var between = true

    /// Waits until standard input holds nothing more and the last frame was handled, or for `seconds`.
    private func drain(within seconds: Double) {
        let until = nowNs() + UInt64(seconds * 1e9)
        while nowNs() < until {
            var input = pollfd(fd: 0, events: Int16(POLLIN), revents: 0)
            let pending = poll(&input, 1, 0) > 0
            lock.lock(); let idle = between; lock.unlock()
            if !pending, idle { return }
            usleep(10_000)
        }
    }

    private func readExact(_ count: Int) -> Data? {
        var data = Data(count: count)
        var got = 0
        partial = false
        while got < count {
            let n = data.withUnsafeMutableBytes { Darwin.read(0, $0.baseAddress! + got, count - got) }
            if n > 0 { got += n; continue }
            if n == 0 { partial = got > 0; return nil }
            if errno == EINTR { continue }
            fail("read failed: \(String(cString: strerror(errno)))")
        }
        return data
    }

    private func readLoop() -> Never {
        while true {
            lock.lock(); between = true; lock.unlock()
            let head = readExact(5)
            lock.lock(); between = false; lock.unlock()
            guard let head else {
                if partial { fail("input ended inside a frame") }
                Wire.end()
            }
            let kind = Kind(rawValue: head[head.startIndex])
            let length = Int(readBE(head, 1, UInt32.self))
            // An empty payload is a whole message (`front`, a badge that cleared), so only the bound is checked.
            guard length <= maxFrame else { fail("frame of \(length) bytes refused (bound \(maxFrame))") }
            guard let body = readExact(length) else { fail("input ended inside a frame") }
            // A kind that a later version added is read and dropped, so two versions still work together.
            guard let kind else { continue }
            lock.lock(); let handler = handler; if kind == .pulse { pulsed = true }; lock.unlock()
            handler?(kind, body)
        }
    }
}

/// A Wi-Fi radio with nothing to send sleeps between beacons, and the first packet after that waits for it
/// (measured: round trip p90 84 to 110 ms with a packet every 30 to 500 ms, 19 ms with one every 8 ms).
/// So each side sends one small packet every few milliseconds while the mirror is open. `--pulse <ms>`, 0 is off.
func pulse(_ wire: Wire, on queue: DispatchQueue) -> DispatchSourceTimer? {
    let every = Int(arg("pulse") ?? "8") ?? 8
    guard every > 0 else { return nil }
    let timer = DispatchSource.makeTimerSource(flags: .strict, queue: queue)
    timer.schedule(deadline: .now(), repeating: .milliseconds(every), leeway: .milliseconds(1))
    // It carries the sender's clock; the host answers with its own.
    timer.setEventHandler { [weak wire] in wire?.send(.pulse, be(nowNs())) }
    timer.resume()
    return timer
}
