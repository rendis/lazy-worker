// The wire: [kind u8][length u32 BE][payload], over this program's standard input and output.
// The other end is another device, so every length read from it is bounded.

import Foundation

enum Kind: UInt8 { case format = 1, frame = 2, geometry = 3, info = 4, pulse = 5, moved = 6, front = 7, level = 8, badge = 9, input = 10 }

/// The most one frame may carry. A picture of a whole display is far below it.
let maxFrame = 8 << 20

final class Wire {
    private let writer = DispatchQueue(label: "mirror.wire.write")
    private let lock = NSLock()
    private var handler: ((Kind, Data) -> Void)?
    private var queued = 0
    private var terminate: DispatchSourceSignal?

    /// The bytes that wait to be written: more than a moment's worth means the other end is slower than the picture.
    var backlog: Int {
        lock.lock(); defer { lock.unlock() }
        return queued
    }

    /// The other end left or the app asked this program to end: it puts things back (`onCleanup`) and ends.
    private static func end() -> Never {
        cleanUp()
        exit(0)
    }

    /// The app ends this program with a terminate signal first, so it can put things back.
    func endOnTerminate() {
        signal(SIGTERM, SIG_IGN)
        let source = DispatchSource.makeSignalSource(signal: SIGTERM, queue: DispatchQueue.global(qos: .userInitiated))
        source.setEventHandler { Wire.end() }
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
            guard let head = readExact(5) else {
                if partial { fail("input ended inside a frame") }
                Wire.end()
            }
            let kind = Kind(rawValue: head[head.startIndex])
            let length = Int(readBE(head, 1, UInt32.self))
            // Only `front` has no payload: it is the whole message.
            guard length <= maxFrame, length > 0 || kind == .front || kind == nil else { fail("frame of \(length) bytes refused (bound \(maxFrame))") }
            guard let body = readExact(length) else { fail("input ended inside a frame") }
            // A kind that a later version added is read and dropped, so two versions still work together.
            guard let kind else { continue }
            lock.lock(); let handler = handler; lock.unlock()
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
