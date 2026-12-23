// The capture helper of Meetings. It listens to two things and tells the app what it hears:
//   - the audio of the meeting application (a Core Audio process tap), as the "meeting" channel;
//   - the microphone (an AVCaptureSession on one device), as the "microphone" channel.
// It also watches which programs use audio, so the app can notice a meeting.
//
// The helper runs as its own program because the process tap needs macOS 14.2 (the app targets 12.0).
// It talks to the app only through its standard input and output, which the app opened before it started
// the helper. No socket, no file, and no audio ever reaches the disk. Both directions use the same frames:
//
//   [kind: u8][length: u32, little endian][payload]      length at most 1 MiB
//
// App to helper, kind 1: a JSON command.
//   {"cmd":"capture","scope":"global"}                      every program but Lazy Worker
//   {"cmd":"capture","scope":"apps","bundles":["us.zoom.xos"]}   the audio processes of those bundles
//   {"cmd":"capture","scope":"microphone","device":"<UID>"} the microphone alone, no tap (the person records their own voice);
//                                                           "device" is optional: the input the person chose (else the default)
//   {"cmd":"ask"}                                           make macOS ask for System Audio Recording, record nothing
//   {"cmd":"stop"}                                       stop capturing, keep watching
//   {"cmd":"quit"}                                          end (closing the input does the same)
// Helper to app, kind 1: audio. Payload: channel u8 (0 microphone, 1 meeting), host time in nanoseconds
//   u64 (the same clock for both channels), then 16 kHz mono float32 samples, little endian.
// Helper to app, kind 2: a JSON event.
//   ready, processes, route, inputs, started, rebuilt, failed (see `Events` below).

import AVFoundation
import AudioToolbox
import CoreAudio
import Foundation
import IOKit.pwr_mgt
import IOKit

let maxFrame = 1 << 20
/// A picture of the screen mode (see Screen.swift) is the one frame that may be larger.
let maxPictureFrame = 4096 * 2304 * 4 + 64
/// Audio that waits for the app to read it. A slow reader loses audio, never memory.
let maxQueuedBytes = 4 << 20

// MARK: - clock

func hostNanoseconds(_ ticks: UInt64) -> UInt64 {
    var base = mach_timebase_info_data_t()
    mach_timebase_info(&base)
    return ticks * UInt64(base.numer) / UInt64(base.denom)
}

// MARK: - output

final class Wire {
    private let queue = DispatchQueue(label: "capture.wire")
    private let lock = NSLock()
    private var queued = 0

    /// Audio is dropped when the app does not keep up. Events always go.
    func send(kind: UInt8, _ payload: Data, droppable: Bool) {
        guard payload.count <= (kind == 4 ? maxPictureFrame : maxFrame) else { return }
        lock.lock()
        if droppable && queued > maxQueuedBytes { lock.unlock(); return }
        queued += payload.count
        lock.unlock()
        queue.async {
            var frame = Data(capacity: payload.count + 5)
            frame.append(kind)
            withUnsafeBytes(of: UInt32(payload.count).littleEndian) { frame.append(contentsOf: $0) }
            frame.append(payload)
            frame.withUnsafeBytes { raw in
                var offset = 0
                while offset < raw.count {
                    let written = write(1, raw.baseAddress! + offset, raw.count - offset)
                    if written > 0 { offset += written; continue }
                    if written < 0 && errno == EINTR { continue }
                    exit(0)  // The app is gone.
                }
            }
            self.lock.lock()
            self.queued -= payload.count
            self.lock.unlock()
        }
    }

    func event(_ object: [String: Any]) {
        guard let data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]) else { return }
        send(kind: 2, data, droppable: false)
    }

    func audio(channel: UInt8, host: UInt64, samples: [Float]) {
        var payload = Data(capacity: 9 + samples.count * 4)
        payload.append(channel)
        withUnsafeBytes(of: host.littleEndian) { payload.append(contentsOf: $0) }
        samples.withUnsafeBytes { payload.append(contentsOf: $0) }  // little endian on every Mac
        send(kind: 1, payload, droppable: true)
    }
}

let wire = Wire()

// MARK: - Core Audio helpers

func property<T>(_ object: AudioObjectID, _ selector: AudioObjectPropertySelector, scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal, _ fallback: T) -> T {
    var address = AudioObjectPropertyAddress(mSelector: selector, mScope: scope, mElement: kAudioObjectPropertyElementMain)
    var value = fallback
    var size = UInt32(MemoryLayout<T>.size)
    return AudioObjectGetPropertyData(object, &address, 0, nil, &size, &value) == noErr ? value : fallback
}

func stringProperty(_ object: AudioObjectID, _ selector: AudioObjectPropertySelector, scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal) -> String? {
    var address = AudioObjectPropertyAddress(mSelector: selector, mScope: scope, mElement: kAudioObjectPropertyElementMain)
    var value: Unmanaged<CFString>?
    var size = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
    guard AudioObjectGetPropertyData(object, &address, 0, nil, &size, &value) == noErr, let text = value else { return nil }
    return text.takeRetainedValue() as String
}

func objects(_ object: AudioObjectID, _ selector: AudioObjectPropertySelector, scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal) -> [AudioObjectID] {
    var address = AudioObjectPropertyAddress(mSelector: selector, mScope: scope, mElement: kAudioObjectPropertyElementMain)
    var size: UInt32 = 0
    guard AudioObjectGetPropertyDataSize(object, &address, 0, nil, &size) == noErr else { return [] }
    var ids = [AudioObjectID](repeating: 0, count: Int(size) / MemoryLayout<AudioObjectID>.size)
    guard AudioObjectGetPropertyData(object, &address, 0, nil, &size, &ids) == noErr else { return [] }
    return ids
}

let system = AudioObjectID(kAudioObjectSystemObject)

func defaultDevice(_ selector: AudioObjectPropertySelector) -> AudioObjectID {
    property(system, selector, AudioObjectID(kAudioObjectUnknown))
}

struct AudioProcess {
    let id: AudioObjectID
    let pid: pid_t
    let bundle: String
    let input: Bool
    let output: Bool
}

func audioProcesses() -> [AudioProcess] {
    objects(system, kAudioHardwarePropertyProcessObjectList).map { id in
        AudioProcess(
            id: id,
            pid: property(id, kAudioProcessPropertyPID, pid_t(-1)),
            bundle: stringProperty(id, kAudioProcessPropertyBundleID) ?? "",
            input: property(id, kAudioProcessPropertyIsRunningInput, UInt32(0)) != 0,
            output: property(id, kAudioProcessPropertyIsRunningOutput, UInt32(0)) != 0)
    }
}

/// The input device that a program records from now: the first device of `kAudioProcessPropertyDevices` in the input
/// scope (Core Audio, macOS 14.2, "the devices currently used by the process for input") of a program that matches
/// `bundles` and runs input. `nil` when none does: the caller then follows the default input device.
func inputDevice(of bundles: [String]?) -> AudioObjectID? {
    guard let bundles else { return nil }
    let own = Set([getpid(), getppid()])
    for process in audioProcesses() where process.input && !own.contains(process.pid) {
        guard bundles.contains(where: { process.bundle == $0 || process.bundle.hasPrefix($0 + ".") }) else { continue }
        if let device = objects(process.id, kAudioProcessPropertyDevices, scope: kAudioObjectPropertyScopeInput).first(where: { $0 != kAudioObjectUnknown }) {
            return device
        }
    }
    return nil
}

/// The devices that can record, as (Core Audio UID, name). Names only, never content. The UID survives a restart and a
/// reconnection, so it is what the person's choice is kept by.
func inputDevices() -> [(id: String, name: String)] {
    objects(system, kAudioHardwarePropertyDevices).compactMap { device in
        var address = AudioObjectPropertyAddress(mSelector: kAudioDevicePropertyStreamConfiguration, mScope: kAudioObjectPropertyScopeInput, mElement: kAudioObjectPropertyElementMain)
        var size: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(device, &address, 0, nil, &size) == noErr, size > 0 else { return nil }
        let list = UnsafeMutableRawPointer.allocate(byteCount: Int(size), alignment: MemoryLayout<AudioBufferList>.alignment)
        defer { list.deallocate() }
        guard AudioObjectGetPropertyData(device, &address, 0, nil, &size, list) == noErr else { return nil }
        let channels = UnsafeMutableAudioBufferListPointer(list.assumingMemoryBound(to: AudioBufferList.self)).reduce(0) { $0 + Int($1.mNumberChannels) }
        guard channels > 0, let id = stringProperty(device, kAudioDevicePropertyDeviceUID) else { return nil }
        return (id, String((stringProperty(device, kAudioObjectPropertyName) ?? id).prefix(80)))
    }
}

/// The device with this UID, if it is still there.
func inputDevice(uid: String) -> AudioObjectID? {
    objects(system, kAudioHardwarePropertyDevices).first { stringProperty($0, kAudioDevicePropertyDeviceUID) == uid }
}

/// Calls `change` after the property of an object changes, on the main queue, until `remove` is called.
final class Watch {
    private let object: AudioObjectID
    private var address: AudioObjectPropertyAddress
    private let block: AudioObjectPropertyListenerBlock

    init(_ object: AudioObjectID, _ selector: AudioObjectPropertySelector, _ change: @escaping () -> Void) {
        self.object = object
        address = AudioObjectPropertyAddress(mSelector: selector, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        block = { _, _ in change() }
        AudioObjectAddPropertyListenerBlock(object, &address, DispatchQueue.main, block)
    }

    func remove() {
        AudioObjectRemovePropertyListenerBlock(object, &address, DispatchQueue.main, block)
    }
}


// MARK: - what this device does with its audio

func lidClosed() -> Bool {
    let service = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("IOPMrootDomain"))
    guard service != 0 else { return false }
    defer { IOObjectRelease(service) }
    let value = IORegistryEntryCreateCFProperty(service, "AppleClamshellState" as CFString, kCFAllocatorDefault, 0)?.takeRetainedValue()
    return (value as? Bool) ?? false
}

func transport(_ device: AudioObjectID) -> UInt32 {
    property(device, kAudioDevicePropertyTransportType, UInt32(0))
}

func builtIn(_ device: AudioObjectID) -> Bool {
    transport(device) == kAudioDeviceTransportTypeBuiltIn
}

/// Whether the output goes to headphones, so the microphone cannot hear the meeting. Only what the system says for
/// sure counts: the headphone jack of a Mac, or a device that calls itself headphones, a headset or earbuds. A
/// Bluetooth or USB device without such a name may be a speaker or a speakerphone, and the microphone hears those,
/// so it counts as speakers. Cancelling the echo with real headphones costs little; not cancelling with speakers
/// writes the meeting twice.
func outputIsHeadphones() -> Bool {
    let device = defaultDevice(kAudioHardwarePropertyDefaultOutputDevice)
    guard device != kAudioObjectUnknown else { return false }
    if builtIn(device) {
        let source = property(device, kAudioDevicePropertyDataSource, scope: kAudioObjectPropertyScopeOutput, UInt32(0))
        return source == 0x6864_706E  // 'hdpn', the headphone jack
    }
    let name = (stringProperty(device, kAudioObjectPropertyName) ?? "").lowercased()
    if ["speaker", "soundbar", "homepod", "boombox"].contains(where: { name.contains($0) }) { return false }
    return ["headphone", "headset", "airpods", "earbuds", "earpods", "buds"].contains { name.contains($0) }
}

// MARK: - samples at 16 kHz

/// Turns any buffer into 16 kHz mono float samples. Two channels are averaged and the others are ignored.
final class To16k {
    private let target = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 16000, channels: 1, interleaved: false)!
    private var converter: AVAudioConverter?
    private var source: AVAudioFormat?
    // The buffers stay between calls (this runs on an audio thread about a hundred times a second) and grow when needed.
    private var monoBuffer: AVAudioPCMBuffer?
    private var resultBuffer: AVAudioPCMBuffer?

    func convert(_ buffer: AVAudioPCMBuffer) -> [Float] {
        let frames = Int(buffer.frameLength)
        guard frames > 0, let channels = buffer.floatChannelData else { return [] }
        if source?.sampleRate != buffer.format.sampleRate || converter == nil {
            let format = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: buffer.format.sampleRate, channels: 1, interleaved: false)!
            source = format
            converter = AVAudioConverter(from: format, to: target)
            monoBuffer = nil
            resultBuffer = nil
        }
        guard let format = source, let converter else { return [] }
        if (monoBuffer?.frameCapacity ?? 0) < buffer.frameLength {
            monoBuffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: buffer.frameLength)
        }
        guard let mono = monoBuffer, let out = mono.floatChannelData?[0] else { return [] }
        let count = Int(buffer.format.channelCount)
        let stride = buffer.stride
        for i in 0..<frames {
            out[i] = count > 1 ? (channels[0][i * stride] + channels[1][i * stride]) / 2 : channels[0][i * stride]
        }
        mono.frameLength = buffer.frameLength
        let capacity = AVAudioFrameCount(Double(frames) * 16000 / format.sampleRate) + 64
        if (resultBuffer?.frameCapacity ?? 0) < capacity {
            resultBuffer = AVAudioPCMBuffer(pcmFormat: target, frameCapacity: capacity)
        }
        guard let result = resultBuffer else { return [] }
        result.frameLength = 0
        var fed = false
        var error: NSError?
        converter.convert(to: result, error: &error) { _, status in
            if fed { status.pointee = .noDataNow; return nil }
            fed = true
            status.pointee = .haveData
            return mono
        }
        guard error == nil, result.frameLength > 0, let samples = result.floatChannelData?[0] else { return [] }
        return Array(UnsafeBufferPointer(start: samples, count: Int(result.frameLength)))
    }
}

// MARK: - microphone

/// The microphone through an AVCaptureSession on one device, found by its Core Audio UID (`AVCaptureDevice.uniqueID` is
/// that UID). Not AVAudioEngine: its input node "communicates with the system's default input" (AVAudioIONode.h), and a
/// device set on its unit falls back to the default after a change of configuration, so an iPhone over Continuity went
/// back to the default input two seconds after it connected. The session records from the device it was given, and its
/// output converts to 16 kHz mono float samples, whatever format the device changes to while it connects. The device is
/// the one the person chose, else the one the followed program uses, else the default input; a change of the last two
/// sets the session up again.
/// The UID of the device the microphone records from now, set on the main queue. The route says whether the device in
/// use is the built-in one: the default input may be another device than the one recorded.
var microphoneInUse: String?

final class Microphone: NSObject, AVCaptureAudioDataOutputSampleBufferDelegate {
    /// The programs whose input device the microphone follows (the person speaks into the one that the meeting program
    /// uses, which is not always the default), or `nil` to follow the default input device only.
    private let bundles: [String]?
    /// The device the person chose (its UID), which then replaces the default and the followed program.
    private let chosen: String?
    /// The UID that the session was set up for.
    private var current: String?
    private var session: AVCaptureSession?
    private var output: AVCaptureAudioDataOutput?
    private var observers: [NSObjectProtocol] = []
    /// The samples arrive here.
    private let samples = DispatchQueue(label: "capture.microphone")
    /// Starting and stopping a session wait for the device (an iPhone takes seconds to connect), so they run here, in order.
    private let control = DispatchQueue(label: "capture.microphone.session")
    /// The clock of the session's timestamps, read on the samples queue.
    private let clockLock = NSLock()
    private var clock: CMClock?
    private var follow: DispatchSourceTimer?
    private var retry: DispatchSourceTimer?
    private var deviceWatch: Watch?
    private var pending: DispatchWorkItem?
    private var running = false
    private var reported = ""
    /// When the session was set up, newest last. Setting it up again and again would open and close the input over and
    /// over (the system's microphone indicator then blinks), so a run of them ends in a failure instead.
    private var builds: [Date] = []

    init(bundles: [String]?, chosen: String? = nil) {
        self.bundles = bundles
        self.chosen = chosen
        super.init()
    }

    func start() {
        running = true
        install()
        deviceWatch = Watch(system, kAudioHardwarePropertyDefaultInputDevice) { [weak self] in self?.again("deviceChange") }
        // A program changes its input device while it runs (the person picks another in its settings), and no property
        // of the system says so, so the choice is read again every two seconds.
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now() + 2, repeating: 2)
        timer.setEventHandler { [weak self] in
            guard let self, self.running, self.pending == nil, self.retry == nil, self.wanted() != self.current else { return }
            self.again("followedInput")
        }
        timer.resume()
        follow = timer
    }

    func stop() {
        running = false
        follow?.cancel()
        follow = nil
        deviceWatch?.remove()
        deviceWatch = nil
        pending?.cancel()
        pending = nil
        retry?.cancel()
        retry = nil
        teardown()
    }

    /// The UID of the device to record from: the chosen one, else the one that the followed program uses, else the
    /// default input.
    private func wanted() -> String? {
        if let chosen { return chosen }
        let device = inputDevice(of: bundles) ?? defaultDevice(kAudioHardwarePropertyDefaultInputDevice)
        return device == kAudioObjectUnknown ? nil : stringProperty(device, kAudioDevicePropertyDeviceUID)
    }

    /// Sets the session up again soon. A Bluetooth headset posts several changes in a row, so the requests of the next
    /// 300 ms count as one.
    private func again(_ reason: String) {
        guard running else { return }
        pending?.cancel()
        let work = DispatchWorkItem { [weak self] in
            guard let self, self.running else { return }
            self.pending = nil
            // A session on the device we want needs nothing, unless it failed.
            if reason != "error", reason != "disconnected", self.session != nil, self.wanted() == self.current { return }
            wire.event(["event": "rebuilt", "channel": "microphone", "reason": reason])
            self.install()
        }
        pending = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3, execute: work)
    }

    private func install() {
        teardown()
        builds = builds.filter { Date().timeIntervalSince($0) < 10 }
        if builds.count >= 4 {
            // Stop instead of blinking the indicator.
            running = false
            return fail("microphoneUnavailable")
        }
        let uid = wanted()
        let found = uid.flatMap { AVCaptureDevice(uniqueID: $0) }
        // A chosen device that is gone is not replaced by another one: the app says so and the person picks again.
        if chosen != nil, found == nil {
            running = false
            return fail("inputGone")
        }
        // A program can record from a device that is not a capture device (its own aggregate): then the default input.
        guard let device = found ?? AVCaptureDevice.default(for: .audio) else { return fail("microphoneUnavailable") }
        let session = AVCaptureSession()
        let output = AVCaptureAudioDataOutput()
        output.audioSettings = [
            AVFormatIDKey: kAudioFormatLinearPCM,
            AVSampleRateKey: 16000,
            AVNumberOfChannelsKey: 1,
            AVLinearPCMBitDepthKey: 32,
            AVLinearPCMIsFloatKey: true,
            AVLinearPCMIsBigEndianKey: false,
            AVLinearPCMIsNonInterleaved: false,
        ]
        output.setSampleBufferDelegate(self, queue: samples)
        session.beginConfiguration()
        guard let input = try? AVCaptureDeviceInput(device: device), session.canAddInput(input), session.canAddOutput(output) else {
            session.commitConfiguration()
            return fail("microphoneUnavailable")
        }
        session.addInput(input)
        session.addOutput(output)
        session.commitConfiguration()
        self.session = session
        self.output = output
        current = uid
        microphoneInUse = device.uniqueID
        builds.append(Date())
        observers = [
            NotificationCenter.default.addObserver(forName: AVCaptureSession.runtimeErrorNotification, object: session, queue: .main) { [weak self] _ in
                self?.again("error")
            },
            NotificationCenter.default.addObserver(forName: AVCaptureDevice.wasDisconnectedNotification, object: device, queue: .main) { [weak self] _ in
                guard let self, self.running else { return }
                if self.chosen != nil {
                    self.running = false
                    self.teardown()
                    self.fail("inputGone")
                } else {
                    self.again("disconnected")
                }
            },
        ]
        // Say which input is used (its name, never content), once for each change.
        let name = String(device.localizedName.prefix(80))
        let followed = device.uniqueID != stringProperty(defaultDevice(kAudioHardwarePropertyDefaultInputDevice), kAudioDevicePropertyDeviceUID)
        if !name.isEmpty, reported != "\(name)|\(followed)" {
            reported = "\(name)|\(followed)"
            wire.event(["event": "input", "name": name, "followed": followed])
        }
        setClock(session.synchronizationClock)
        control.async { [weak self] in
            session.startRunning()
            if let clock = session.synchronizationClock { self?.setClock(clock) }
        }
        retry?.cancel()
        retry = nil
    }

    private func teardown() {
        observers.forEach(NotificationCenter.default.removeObserver)
        observers = []
        // Nothing of the old session reaches the app once it is replaced.
        output?.setSampleBufferDelegate(nil, queue: nil)
        output = nil
        if let old = session { control.async { old.stopRunning() } }
        session = nil
        current = nil
        microphoneInUse = nil
        setClock(nil)
    }

    private func setClock(_ clock: CMClock?) {
        clockLock.lock()
        self.clock = clock
        clockLock.unlock()
    }

    func captureOutput(_ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer, from connection: AVCaptureConnection) {
        // Only the format asked for: 16 kHz, one channel, float.
        guard let description = sampleBuffer.formatDescription?.audioStreamBasicDescription,
              description.mSampleRate == 16000, description.mChannelsPerFrame == 1,
              description.mFormatFlags & kAudioFormatFlagIsFloat != 0, description.mBitsPerChannel == 32 else { return }
        clockLock.lock()
        let clock = self.clock
        clockLock.unlock()
        // The timestamps are on the session's clock, and the meeting channel is on the host clock: without the session's
        // clock the time of these samples is unknown, so they wait for it.
        guard let clock else { return }
        let time = CMSyncConvertTime(sampleBuffer.presentationTimeStamp, from: clock, to: CMClockGetHostTimeClock())
        let ticks = CMClockConvertHostTimeToSystemUnits(time)
        var values: [Float] = []
        // The block buffer may not be contiguous: read it through its buffer list.
        try? sampleBuffer.withAudioBufferList { list, _ in
            for buffer in list {
                guard let data = buffer.mData else { continue }
                values.append(contentsOf: UnsafeBufferPointer(start: data.assumingMemoryBound(to: Float.self), count: Int(buffer.mDataByteSize) / 4))
            }
        }
        if !values.isEmpty { wire.audio(channel: 0, host: hostNanoseconds(ticks), samples: values) }
    }

    private func fail(_ code: String) {
        wire.event(["event": "failed", "channel": "microphone", "code": code])
        guard running, retry == nil else { return }
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now() + 2, repeating: 2)
        timer.setEventHandler { [weak self] in
            guard let self, self.running else { return }
            self.install()
        }
        timer.resume()
        retry = timer
    }
}

// MARK: - meeting audio: a Core Audio process tap

/// The audio of some programs, or of every program but this one. It follows Apple's sample "Capturing system audio
/// with Core Audio taps": a tap, a private aggregate device with the default output device and the tap, and an I/O
/// block on the aggregate. It is built again when the default output device or the processes change, and when
/// no audio arrives for a second (a Bluetooth headset that switches profile stops the tap without telling).
final class Tap {
    private let converter = To16k()
    private var tapID = AudioObjectID(kAudioObjectUnknown)
    private var aggregateID = AudioObjectID(kAudioObjectUnknown)
    private var procID: AudioDeviceIOProcID?
    private let queue = DispatchQueue(label: "capture.tap")
    // The I/O block writes these on its queue and the timer reads them on the main queue.
    private let lock = NSLock()
    private var lastAudio = Date()
    private var heard = false
    private var builtAt = Date.distantPast
    /// How long no callback may last before the tap is built again. It doubles while nothing arrives after a rebuild,
    /// so a target that plays nothing is not rebuilt in a loop, and goes back to the start when audio arrives.
    private var silenceWait = 1.5
    private var processIDs: [AudioObjectID] = []
    private var timer: DispatchSourceTimer?
    private var deviceWatch: Watch?
    private var lastFailure = ""
    private let bundles: [String]?  // nil: every program but ours

    init(bundles: [String]?) { self.bundles = bundles }

    func start() {
        build()
        deviceWatch = Watch(system, kAudioHardwarePropertyDefaultOutputDevice) { [weak self] in self?.rebuild("deviceChange") }
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now() + 1, repeating: 0.5)
        timer.setEventHandler { [weak self] in self?.tick() }
        timer.resume()
        self.timer = timer
    }

    func stop() {
        timer?.cancel()
        timer = nil
        deviceWatch?.remove()
        deviceWatch = nil
        teardown()
    }

    /// The processes to tap now. A program with helper processes (a browser) is all of them.
    private func targets() -> [AudioObjectID] {
        let own = Set([getpid(), getppid()])
        let all = audioProcesses()
        guard let bundles else { return all.filter { own.contains($0.pid) }.map(\.id) }
        return all.filter { process in
            !own.contains(process.pid) && bundles.contains { process.bundle == $0 || process.bundle.hasPrefix($0 + ".") }
        }.map(\.id)
    }

    private func tick() {
        // Both scopes: a program of ours that starts to play later must stay out of "Others" too.
        if targets().sorted() != processIDs.sorted() { return rebuild("processes") }
        if tapID == kAudioObjectUnknown { return rebuild("retry") }
        lock.lock()
        let last = lastAudio, wasHeard = heard
        lock.unlock()
        if wasHeard { silenceWait = 1.5 }
        if Date().timeIntervalSince(builtAt) > silenceWait && Date().timeIntervalSince(last) > 1.0 {
            silenceWait = min(silenceWait * 2, 30)
            rebuild("silence")
        }
    }

    private func rebuild(_ reason: String) {
        teardown()
        build()
        if tapID != kAudioObjectUnknown { wire.event(["event": "rebuilt", "channel": "meeting", "reason": reason]) }
    }

    private func build() {
        processIDs = targets()
        let description: CATapDescription
        if bundles == nil {
            description = CATapDescription(stereoGlobalTapButExcludeProcesses: processIDs)
        } else {
            // With no process of the program yet, there is nothing to tap. The timer tries again.
            guard !processIDs.isEmpty else { return report("noProcess") }
            description = CATapDescription(stereoMixdownOfProcesses: processIDs)
        }
        description.uuid = UUID()
        description.isPrivate = true
        description.muteBehavior = .unmuted
        var status = AudioHardwareCreateProcessTap(description, &tapID)
        guard status == noErr else { tapID = AudioObjectID(kAudioObjectUnknown); return report("tapFailed") }

        // The device that the meeting plays through: the same one that the listener above and the route watch.
        let output = defaultDevice(kAudioHardwarePropertyDefaultOutputDevice)
        guard let outputUID = stringProperty(output, kAudioDevicePropertyDeviceUID) else { teardown(); return report("noOutput") }
        let aggregate: [String: Any] = [
            kAudioAggregateDeviceNameKey: "Lazy Worker meeting audio",
            kAudioAggregateDeviceUIDKey: UUID().uuidString,
            kAudioAggregateDeviceMainSubDeviceKey: outputUID,
            kAudioAggregateDeviceIsPrivateKey: true,
            kAudioAggregateDeviceIsStackedKey: false,
            kAudioAggregateDeviceTapAutoStartKey: true,
            kAudioAggregateDeviceSubDeviceListKey: [[kAudioSubDeviceUIDKey: outputUID]],
            kAudioAggregateDeviceTapListKey: [[kAudioSubTapDriftCompensationKey: true, kAudioSubTapUIDKey: description.uuid.uuidString]],
        ]
        status = AudioHardwareCreateAggregateDevice(aggregate as CFDictionary, &aggregateID)
        guard status == noErr else { teardown(); return report("aggregateFailed") }

        var description16 = property(tapID, kAudioTapPropertyFormat, AudioStreamBasicDescription())
        guard let format = AVAudioFormat(streamDescription: &description16) else { teardown(); return report("tapFailed") }
        status = AudioDeviceCreateIOProcIDWithBlock(&procID, aggregateID, queue) { [weak self] _, input, time, _, _ in
            guard let self, let buffer = AVAudioPCMBuffer(pcmFormat: format, bufferListNoCopy: input) else { return }
            self.lock.lock()
            self.lastAudio = Date()
            self.heard = true
            self.lock.unlock()
            let samples = self.converter.convert(buffer)
            if !samples.isEmpty { wire.audio(channel: 1, host: hostNanoseconds(time.pointee.mHostTime), samples: samples) }
        }
        guard status == noErr, AudioDeviceStart(aggregateID, procID) == noErr else { teardown(); return report("tapFailed") }
        builtAt = Date()
        lock.lock()
        lastAudio = Date()
        heard = false
        lock.unlock()
        lastFailure = ""
    }

    /// One report for each kind of failure, so a retry every half second does not flood the app.
    private func report(_ code: String) {
        guard code != lastFailure else { return }
        lastFailure = code
        wire.event(["event": "failed", "channel": "meeting", "code": code])
    }

    private func teardown() {
        if let procID { AudioDeviceStop(aggregateID, procID); AudioDeviceDestroyIOProcID(aggregateID, procID) }
        procID = nil
        if aggregateID != kAudioObjectUnknown { AudioHardwareDestroyAggregateDevice(aggregateID) }
        aggregateID = AudioObjectID(kAudioObjectUnknown)
        if tapID != kAudioObjectUnknown { AudioHardwareDestroyProcessTap(tapID) }
        tapID = AudioObjectID(kAudioObjectUnknown)
    }
}

// MARK: - the call of a program

/// The application of each process id, read once: a process keeps its path.
private var applications: [pid_t: String] = [:]

private func application(of pid: pid_t) -> String? {
    if let known = applications[pid] { return known }
    var buffer = [CChar](repeating: 0, count: Int(MAXPATHLEN) * 4)
    guard proc_pidpath(pid, &buffer, UInt32(buffer.count)) > 0, let app = outermostApp(String(cString: buffer)),
          let bundle = Bundle(path: app)?.bundleIdentifier else { return nil }
    if applications.count > 512 { applications.removeAll() }
    applications[pid] = bundle
    return bundle
}

/// A process that holds a power assertion of a call, and the ids of those assertions: macOS gives a new one a new id.
struct CallProcess {
    let bundle: String
    let ids: [UInt64]
}

/// The processes that hold a power assertion of a call (`isCallAssertion`), by process id.
/// Names of assertions stay here: only the application and the ids go to the app. Reading them needs no permission.
func callProcesses() -> [pid_t: CallProcess] {
    var raw: Unmanaged<CFDictionary>?
    guard IOPMCopyAssertionsByProcess(&raw) == kIOReturnSuccess, let all = raw?.takeRetainedValue() as? [NSNumber: [[String: Any]]] else { return [:] }
    var found: [pid_t: CallProcess] = [:]
    for (number, assertions) in all {
        let pid = pid_t(truncating: number)
        guard let bundle = application(of: pid) else { continue }
        let calls = assertions.filter { isCallAssertion(bundle: bundle, name: $0[kIOPMAssertionNameKey] as? String ?? "", type: $0[kIOPMAssertionTypeKey] as? String ?? "") }
        if calls.isEmpty { continue }
        found[pid] = CallProcess(bundle: bundle, ids: calls.compactMap { ($0["AssertionId"] as? NSNumber)?.uint64Value }.sorted())
    }
    return found
}

// MARK: - the watcher

/// Tells the app which programs use audio, and how this device is set up, whenever that changes.
final class Watcher {
    private var lastProcesses = ""
    private var lastRoute = ""
    private var lastInputs = ""

    func start() {
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now(), repeating: 1)
        timer.setEventHandler { [weak self] in self?.poll() }
        timer.resume()
        self.timer = timer
    }

    private var timer: DispatchSourceTimer?

    func poll() {
        // A program in a call (a power assertion) is listed too, with `call`, whether or not it has audio open now.
        var calls = callProcesses()
        var list = audioProcesses().filter { $0.input || $0.output }.map { process -> [String: Any] in
            let call = calls.removeValue(forKey: process.pid)
            return ["pid": Int(process.pid), "bundle": process.bundle, "input": process.input, "output": process.output, "call": call != nil, "calls": call?.ids ?? []]
        }
        list += calls.sorted { $0.key < $1.key }.map { ["pid": Int($0.key), "bundle": $0.value.bundle, "input": false, "output": false, "call": true, "calls": $0.value.ids] as [String: Any] }
        let processes: [String: Any] = ["event": "processes", "list": list]
        if let key = key(processes), key != lastProcesses { lastProcesses = key; wire.event(processes) }
        // The device recorded now, else the default input: a closed lid only cuts the built-in microphone.
        let input = microphoneInUse.flatMap(inputDevice(uid:)) ?? defaultDevice(kAudioHardwarePropertyDefaultInputDevice)
        let route: [String: Any] = [
            "event": "route", "headphones": outputIsHeadphones(), "lidClosed": lidClosed(),
            "builtInMicrophone": input != kAudioObjectUnknown && builtIn(input),
        ]
        if let key = key(route), key != lastRoute { lastRoute = key; wire.event(route) }
        // The devices that can record, so the person can pick one (names only).
        let inputs: [String: Any] = ["event": "inputs", "list": inputDevices().map { ["id": $0.id, "name": $0.name] }]
        if let key = key(inputs), key != lastInputs { lastInputs = key; wire.event(inputs) }
    }

    private func key(_ object: [String: Any]) -> String? {
        (try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])).flatMap { String(data: $0, encoding: .utf8) }
    }
}

// MARK: - commands

final class Session {
    private var microphone: Microphone?
    private var tap: Tap?

    /// Each capture and each stop starts a new generation. The answer to the microphone prompt can come late, after
    /// a stop or another capture, and then it must start nothing.
    private var generation = 0

    func capture(scope: String, bundles: [String], device: String? = nil) {
        stop()
        let current = generation
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized:
            begin(current, scope: scope, bundles: bundles, device: device, microphone: true)
        case .notDetermined:
            AVCaptureDevice.requestAccess(for: .audio) { granted in
                DispatchQueue.main.async { self.begin(current, scope: scope, bundles: bundles, device: device, microphone: granted) }
            }
        default:
            begin(current, scope: scope, bundles: bundles, device: device, microphone: false)
        }
    }

    /// Starts what the person allowed. The meeting does not need the microphone permission (it has its own,
    /// System Audio Recording), so a refusal of the microphone still leaves "Others" to transcribe.
    private func begin(_ current: Int, scope: String, bundles: [String], device: String?, microphone allowed: Bool) {
        guard current == generation else { return }
        if allowed {
            let microphone = Microphone(bundles: scope == "apps" ? bundles : nil, chosen: device)
            microphone.start()
            self.microphone = microphone
        } else {
            wire.event(["event": "failed", "channel": "microphone", "code": "microphoneDenied"])
        }
        // The microphone alone has no tap: nothing of the meeting is heard.
        if scope != "microphone" {
            let tap = Tap(bundles: scope == "apps" ? bundles : nil)
            tap.start()
            self.tap = tap
        }
        wire.event(["event": "started"])
    }

    /// Makes macOS ask for System Audio Recording now, from a button that explained it first, instead of in the first
    /// meeting. macOS asks when a process tap is first made (no API reads or asks for this permission), so a tap of every
    /// program is made and taken down at once: no microphone, nothing kept. The few samples it may pass before it is
    /// taken down reach the app, which drops them. `started` answers once the person has answered macOS.
    func ask() {
        stop()
        let tap = Tap(bundles: nil)
        tap.start()
        tap.stop()
        wire.event(["event": "started"])
    }

    func stop() {
        generation += 1
        microphone?.stop()
        microphone = nil
        tap?.stop()
        tap = nil
    }
}

let session = Session()
let watcher = Watcher()

func handle(_ command: [String: Any]) {
    switch command["cmd"] as? String {
    case "capture":
        let bundles = (command["bundles"] as? [String] ?? []).filter { $0.count <= 255 }
        let device = (command["device"] as? String).flatMap { $0.count <= 255 ? $0 : nil }
        session.capture(scope: command["scope"] as? String ?? "apps", bundles: Array(bundles.prefix(32)), device: device)
    case "ask":
        session.ask()
    case "stop":
        session.stop()
    case "quit":
        session.stop()
        exit(0)
    default:
        break
    }
}

/// Reads command frames until the app closes the input, then ends. The app is the only writer.
func readCommands(_ handle: @escaping ([String: Any]) -> Void, end: @escaping () -> Void) {
    func readExactly(_ count: Int) -> Data? {
        var data = Data(count: count)
        var offset = 0
        while offset < count {
            let got = data.withUnsafeMutableBytes { read(0, $0.baseAddress! + offset, count - offset) }
            if got > 0 { offset += got; continue }
            if got < 0 && errno == EINTR { continue }
            return nil
        }
        return data
    }
    while let header = readExactly(5) {
        let length = Int(header.subdata(in: 1..<5).withUnsafeBytes { $0.loadUnaligned(as: UInt32.self) }.littleEndian)
        guard length <= 4096, let payload = readExactly(length) else { break }
        if header[0] == 1, let command = (try? JSONSerialization.jsonObject(with: payload)) as? [String: Any] {
            DispatchQueue.main.async { handle(command) }
        }
    }
    DispatchQueue.main.sync { end() }
    exit(0)
}

// The same program runs in two modes: the audio of the meeting (default), and the window of the meeting (`--screen`).
if CommandLine.arguments.contains("--screen") {
    screenMain()
} else {
    signal(SIGPIPE, SIG_IGN)
    wire.event(["event": "ready", "version": 1])
    watcher.start()
    Thread.detachNewThread { readCommands(handle) { session.stop() } }
    RunLoop.main.run()
}
