// P2: capture two channels (microphone and meeting audio) on macOS.
// Test tool only. It writes WAV files for analysis; the product never stores audio.
//
//   p2 procs                                   list audio processes and who uses the microphone
//   p2 record --mode sck|tap [--seconds N] [--out DIR] [--app BUNDLE_ID] [--sck-mic] [--mic NAME] [--with-output]
//
// sck: ScreenCaptureKit audio (macOS 13+). --sck-mic also takes the microphone from the
//      same stream (macOS 15+); otherwise the microphone comes from AVAudioEngine.
// tap: Core Audio process tap (macOS 14.2+), every process but ours, or only --app.

import AVFoundation
import AudioToolbox
import CoreAudio
import Foundation
import ScreenCaptureKit

// MARK: - helpers

func hostSeconds(_ t: UInt64) -> Double {
    var tb = mach_timebase_info_data_t()
    mach_timebase_info(&tb)
    return Double(t) * Double(tb.numer) / Double(tb.denom) / 1e9
}

func log(_ s: String) { FileHandle.standardError.write((s + "\n").data(using: .utf8)!) }

func getProp<T>(_ obj: AudioObjectID, _ sel: AudioObjectPropertySelector, _ def: T) -> T {
    var addr = AudioObjectPropertyAddress(mSelector: sel, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
    var v = def
    var size = UInt32(MemoryLayout<T>.size)
    let st = AudioObjectGetPropertyData(obj, &addr, 0, nil, &size, &v)
    return st == noErr ? v : def
}

func getString(_ obj: AudioObjectID, _ sel: AudioObjectPropertySelector) -> String? {
    var addr = AudioObjectPropertyAddress(mSelector: sel, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
    var cf: Unmanaged<CFString>?
    var size = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
    guard AudioObjectGetPropertyData(obj, &addr, 0, nil, &size, &cf) == noErr, let s = cf else { return nil }
    return s.takeRetainedValue() as String
}

func getArray(_ obj: AudioObjectID, _ sel: AudioObjectPropertySelector) -> [AudioObjectID] {
    var addr = AudioObjectPropertyAddress(mSelector: sel, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
    var size: UInt32 = 0
    guard AudioObjectGetPropertyDataSize(obj, &addr, 0, nil, &size) == noErr else { return [] }
    var ids = [AudioObjectID](repeating: 0, count: Int(size) / MemoryLayout<AudioObjectID>.size)
    guard AudioObjectGetPropertyData(obj, &addr, 0, nil, &size, &ids) == noErr else { return [] }
    return ids
}

struct AudioProc { let id: AudioObjectID; let pid: pid_t; let bundle: String; let input: Bool; let output: Bool }

func audioProcesses() -> [AudioProc] {
    guard #available(macOS 14.2, *) else { return [] }
    return getArray(AudioObjectID(kAudioObjectSystemObject), kAudioHardwarePropertyProcessObjectList).map { id in
        AudioProc(id: id,
                  pid: getProp(id, kAudioProcessPropertyPID, pid_t(-1)),
                  bundle: getString(id, kAudioProcessPropertyBundleID) ?? "",
                  input: getProp(id, kAudioProcessPropertyIsRunningInput, UInt32(0)) != 0,
                  output: getProp(id, kAudioProcessPropertyIsRunningOutput, UInt32(0)) != 0)
    }
}

// MARK: - sink: 16 kHz mono float WAV plus per-second level

final class Sink {
    let name: String
    let file: AVAudioFile
    let target = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 16000, channels: 1, interleaved: false)!
    var converter: AVAudioConverter?
    var sourceFormat: AVAudioFormat?
    var firstHost: Double?
    var lastHost: Double = 0
    var frames: Int64 = 0
    var callbacks = 0
    var levels: [Float] = []
    var acc: Double = 0, accN = 0
    let lock = NSLock()

    init(name: String, dir: URL) throws {
        self.name = name
        file = try AVAudioFile(forWriting: dir.appendingPathComponent("\(name).wav"), settings: target.settings,
                               commonFormat: .pcmFormatFloat32, interleaved: false)
    }

    func append(_ buf: AVAudioPCMBuffer, host: Double) {
        lock.lock(); defer { lock.unlock() }
        callbacks += 1
        if firstHost == nil { firstHost = host }
        lastHost = host
        if sourceFormat != buf.format {
            sourceFormat = buf.format
            converter = AVAudioConverter(from: buf.format, to: target)
            log("\(name): source format \(buf.format)")
        }
        guard let conv = converter else { return }
        let cap = AVAudioFrameCount(Double(buf.frameLength) * 16000 / buf.format.sampleRate) + 64
        guard let out = AVAudioPCMBuffer(pcmFormat: target, frameCapacity: cap) else { return }
        var fed = false
        var err: NSError?
        conv.convert(to: out, error: &err) { _, status in
            if fed { status.pointee = .noDataNow; return nil }
            fed = true; status.pointee = .haveData; return buf
        }
        if let e = err { log("\(name): convert error \(e)"); return }
        guard out.frameLength > 0, let p = out.floatChannelData?[0] else { return }
        for i in 0..<Int(out.frameLength) {
            acc += Double(p[i] * p[i]); accN += 1
            if accN == 16000 { levels.append(Float(sqrt(acc / Double(accN)))); acc = 0; accN = 0 }
        }
        frames += Int64(out.frameLength)
        try? file.write(from: out)
    }

    func report() -> [String: Any] {
        lock.lock(); defer { lock.unlock() }
        return ["frames": frames, "seconds": Double(frames) / 16000, "callbacks": callbacks,
                "firstHost": firstHost ?? -1, "lastHost": lastHost,
                "sourceFormat": sourceFormat.map { "\($0)" } ?? "none",
                "rmsPerSecond": levels.map { (Double($0) * 10000).rounded() / 10000 }]
    }
}

// MARK: - microphone through AVAudioEngine

final class Mic {
    let engine = AVAudioEngine()
    var restarts = 0
    var observer: NSObjectProtocol?
    func start(_ sink: Sink) throws {
        try install(sink)
        // A Bluetooth headset switches profile when its microphone opens; the engine stops
        // and must be set up again with the new input format.
        observer = NotificationCenter.default.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil) { [weak self] _ in
            guard let self else { return }
            self.restarts += 1
            log("mic: configuration changed, restart \(self.restarts)")
            self.engine.inputNode.removeTap(onBus: 0)
            do { try self.install(sink) } catch { log("mic: restart failed \(error)") }
        }
    }
    var deviceName = ""
    private func install(_ sink: Sink) throws {
        let input = engine.inputNode
        if CommandLine.arguments.contains("--vp") {
            do { try input.setVoiceProcessingEnabled(true); log("mic: voice processing on") }
            catch { log("mic: voice processing failed \(error)") }
        }
        var dev: AudioObjectID = getProp(AudioObjectID(kAudioObjectSystemObject), kAudioHardwarePropertyDefaultInputDevice, AudioObjectID(0))
        if let want = arg("--mic") {
            // Pick an input device by name without changing the system default.
            let all = getArray(AudioObjectID(kAudioObjectSystemObject), kAudioHardwarePropertyDevices)
            if let d = all.first(where: { (getString($0, kAudioObjectPropertyName) ?? "").localizedCaseInsensitiveContains(want) }) { dev = d }
            else { log("mic: no device named like \(want)") }
        }
        deviceName = getString(dev, kAudioObjectPropertyName) ?? "?"
        if let au = input.audioUnit {
            let st = AudioUnitSetProperty(au, kAudioOutputUnitProperty_CurrentDevice, kAudioUnitScope_Global, 0, &dev, UInt32(MemoryLayout<AudioObjectID>.size))
            log("mic: device \(deviceName) set status \(st)")
        }
        let fmt = input.outputFormat(forBus: 0)
        input.installTap(onBus: 0, bufferSize: 4096, format: fmt) { buf, when in
            sink.append(buf, host: hostSeconds(when.hostTime))
        }
        try engine.start()
    }
    func stop() {
        if let o = observer { NotificationCenter.default.removeObserver(o) }
        engine.inputNode.removeTap(onBus: 0); engine.stop()
    }
}

// MARK: - ScreenCaptureKit

@available(macOS 13.0, *)
final class SCK: NSObject, SCStreamOutput, SCStreamDelegate {
    var stream: SCStream?
    let system: Sink
    let mic: Sink?
    let q = DispatchQueue(label: "sck")
    init(system: Sink, mic: Sink?) { self.system = system; self.mic = mic }

    func start(withMic: Bool) async throws {
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        guard let display = content.displays.first else { throw NSError(domain: "p2", code: 1) }
        let filter = SCContentFilter(display: display, excludingApplications: [], exceptingWindows: [])
        let cfg = SCStreamConfiguration()
        cfg.capturesAudio = true
        cfg.excludesCurrentProcessAudio = true
        cfg.sampleRate = 48000
        cfg.channelCount = 2
        cfg.width = 2; cfg.height = 2
        cfg.minimumFrameInterval = CMTime(value: 1, timescale: 1)
        if withMic, #available(macOS 15.0, *) { cfg.captureMicrophone = true }
        let s = SCStream(filter: filter, configuration: cfg, delegate: self)
        try s.addStreamOutput(self, type: .screen, sampleHandlerQueue: q)
        try s.addStreamOutput(self, type: .audio, sampleHandlerQueue: q)
        if withMic, #available(macOS 15.0, *) { try s.addStreamOutput(self, type: .microphone, sampleHandlerQueue: q) }
        try await s.startCapture()
        stream = s
    }

    func stop() async { try? await stream?.stopCapture() }

    func stream(_ stream: SCStream, didStopWithError error: Error) { log("sck stopped: \(error)") }

    func stream(_ stream: SCStream, didOutputSampleBuffer sb: CMSampleBuffer, of type: SCStreamOutputType) {
        let sink: Sink?
        switch type {
        case .audio: sink = system
        case .screen: sink = nil
        default:
            if #available(macOS 15.0, *), type == .microphone { sink = mic } else { sink = nil }
        }
        guard let sink, let desc = sb.formatDescription else { return }
        let fmt = AVAudioFormat(cmAudioFormatDescription: desc)
        let host = sb.presentationTimeStamp.seconds
        try? sb.withAudioBufferList { abl, _ in
            guard let pcm = AVAudioPCMBuffer(pcmFormat: fmt, bufferListNoCopy: abl.unsafePointer) else { return }
            sink.append(pcm, host: host)
        }
    }
}

// MARK: - Core Audio process tap

var tapBufferCounts = Set<Int>()

@available(macOS 14.2, *)
final class Tap {
    var tapID = AudioObjectID(kAudioObjectUnknown)
    var aggID = AudioObjectID(kAudioObjectUnknown)
    var proc: AudioDeviceIOProcID?
    let q = DispatchQueue(label: "tap")
    var lastCallback = Date()
    var rebuilds: [[String: Any]] = []
    var watchdog: DispatchSourceTimer?
    let wq = DispatchQueue(label: "tap-watchdog")

    // Rebuilds the tap when no audio arrives for a second, for example after a Bluetooth
    // headset switches profile. Each rebuild is recorded as a gap.
    func startWatched(_ sink: Sink, onlyBundle: String?) throws {
        try start(sink, onlyBundle: onlyBundle)
        let t = DispatchSource.makeTimerSource(queue: wq)
        t.schedule(deadline: .now() + 1.5, repeating: 0.5)
        t.setEventHandler { [weak self] in
            guard let self else { return }
            let idle = Date().timeIntervalSince(self.lastCallback)
            guard idle > 1.0 else { return }
            let outDev: AudioObjectID = getProp(AudioObjectID(kAudioObjectSystemObject), kAudioHardwarePropertyDefaultSystemOutputDevice, AudioObjectID(0))
            let name = getString(outDev, kAudioObjectPropertyName) ?? "?"
            let rate: Float64 = getProp(outDev, kAudioDevicePropertyNominalSampleRate, Float64(0))
            log("tap: no audio for \(String(format: "%.1f", idle)) s, rebuilding on \(name) at \(rate) Hz")
            self.stop()
            var entry: [String: Any] = ["at": hostSeconds(mach_absolute_time()), "idle": idle, "output": name, "rate": rate]
            do { try self.start(sink, onlyBundle: onlyBundle); entry["ok"] = true }
            catch { entry["ok"] = false; entry["error"] = error.localizedDescription }
            self.rebuilds.append(entry)
            self.lastCallback = Date()
        }
        t.resume()
        watchdog = t
    }

    func start(_ sink: Sink, onlyBundle: String?) throws {
        tapID = AudioObjectID(kAudioObjectUnknown); aggID = AudioObjectID(kAudioObjectUnknown); proc = nil
        let ownPid = ProcessInfo.processInfo.processIdentifier
        let procs = audioProcesses()
        let desc: CATapDescription
        if let b = onlyBundle {
            let ids = procs.filter { $0.bundle == b || $0.bundle.hasPrefix(b + ".") }.map { $0.id }
            guard !ids.isEmpty else { throw NSError(domain: "p2", code: 2, userInfo: [NSLocalizedDescriptionKey: "no audio process for \(b)"]) }
            desc = CATapDescription(stereoMixdownOfProcesses: ids)
        } else {
            let own = procs.filter { $0.pid == ownPid }.map { $0.id }
            desc = CATapDescription(stereoGlobalTapButExcludeProcesses: own)
        }
        desc.uuid = UUID()
        desc.isPrivate = true
        desc.muteBehavior = .unmuted
        var st = AudioHardwareCreateProcessTap(desc, &tapID)
        guard st == noErr else { throw NSError(domain: "p2", code: Int(st), userInfo: [NSLocalizedDescriptionKey: "create tap \(st)"]) }

        let outDev: AudioObjectID = getProp(AudioObjectID(kAudioObjectSystemObject), kAudioHardwarePropertyDefaultSystemOutputDevice, AudioObjectID(0))
        guard let outUID = getString(outDev, kAudioDevicePropertyDeviceUID) else { throw NSError(domain: "p2", code: 3) }
        var agg: [String: Any] = [
            kAudioAggregateDeviceNameKey: "P2 tap",
            kAudioAggregateDeviceUIDKey: UUID().uuidString,
            kAudioAggregateDeviceIsPrivateKey: true,
            kAudioAggregateDeviceIsStackedKey: false,
            kAudioAggregateDeviceTapAutoStartKey: true,
            kAudioAggregateDeviceTapListKey: [[kAudioSubTapDriftCompensationKey: true, kAudioSubTapUIDKey: desc.uuid.uuidString]],
        ]
        if CommandLine.arguments.contains("--with-output") {
            agg[kAudioAggregateDeviceMainSubDeviceKey] = outUID
            agg[kAudioAggregateDeviceSubDeviceListKey] = [[kAudioSubDeviceUIDKey: outUID]]
        }
        log("tap aggregate, output device \(getString(outDev, kAudioObjectPropertyName) ?? "?") in aggregate: \(CommandLine.arguments.contains("--with-output"))")
        st = AudioHardwareCreateAggregateDevice(agg as CFDictionary, &aggID)
        guard st == noErr else { throw NSError(domain: "p2", code: Int(st), userInfo: [NSLocalizedDescriptionKey: "aggregate \(st)"]) }

        var asbd: AudioStreamBasicDescription = getProp(tapID, kAudioTapPropertyFormat, AudioStreamBasicDescription())
        guard let fmt = AVAudioFormat(streamDescription: &asbd) else { throw NSError(domain: "p2", code: 4) }
        log("tap format \(fmt)")
        st = AudioDeviceCreateIOProcIDWithBlock(&proc, aggID, q) { _, input, inTime, _, _ in
            let n = Int(input.pointee.mNumberBuffers)
            tapBufferCounts.insert(n)
            self.lastCallback = Date()
            guard let pcm = AVAudioPCMBuffer(pcmFormat: fmt, bufferListNoCopy: input) else { return }
            sink.append(pcm, host: hostSeconds(inTime.pointee.mHostTime))
        }
        guard st == noErr else { throw NSError(domain: "p2", code: Int(st)) }
        st = AudioDeviceStart(aggID, proc)
        guard st == noErr else { throw NSError(domain: "p2", code: Int(st), userInfo: [NSLocalizedDescriptionKey: "start \(st)"]) }
    }

    func stopAll() { watchdog?.cancel(); watchdog = nil; stop() }

    func stop() {
        if let p = proc { AudioDeviceStop(aggID, p); AudioDeviceDestroyIOProcID(aggID, p) }
        if aggID != kAudioObjectUnknown { AudioHardwareDestroyAggregateDevice(aggID) }
        if tapID != kAudioObjectUnknown { AudioHardwareDestroyProcessTap(tapID) }
    }
}

// MARK: - main

func tapRebuilds(_ o: AnyObject?) -> [[String: Any]] {
    if #available(macOS 14.2, *), let t = o as? Tap { return t.rebuilds }
    return []
}

func arg(_ name: String) -> String? {
    let a = CommandLine.arguments
    guard let i = a.firstIndex(of: name), i + 1 < a.count else { return nil }
    return a[i + 1]
}

let cmd = CommandLine.arguments.dropFirst().first ?? "help"
let os = ProcessInfo.processInfo.operatingSystemVersionString

switch cmd {
case "procs":
    guard #available(macOS 14.2, *) else { print("process list needs macOS 14.2+ (this is \(os))"); exit(0) }
    for p in audioProcesses() where p.input || p.output {
        print("pid=\(p.pid) input=\(p.input) output=\(p.output) \(p.bundle)")
    }
case "record":
    let mode = arg("--mode") ?? "sck"
    let seconds = Double(arg("--seconds") ?? "20") ?? 20
    let dir = URL(fileURLWithPath: arg("--out") ?? FileManager.default.currentDirectoryPath)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let sckMic = CommandLine.arguments.contains("--sck-mic")
    let system = try Sink(name: "system", dir: dir)
    let micSink = try Sink(name: "mic", dir: dir)
    var errors: [String] = []
    if AVCaptureDevice.authorizationStatus(for: .audio) == .notDetermined {
        let s = DispatchSemaphore(value: 0)
        AVCaptureDevice.requestAccess(for: .audio) { ok in log("mic access \(ok)"); s.signal() }
        s.wait()
    }
    let mic = Mic()
    var sck: AnyObject?
    var tapObj: AnyObject?
    let t0 = Date()

    let sem = DispatchSemaphore(value: 0)
    Task {
        // Open the microphone first and let a Bluetooth headset settle on its new profile,
        // so the meeting channel is built on the final output device.
        if !(mode == "sck" && sckMic) {
            do { try mic.start(micSink) } catch { errors.append("mic: \(error.localizedDescription)") }
            try? await Task.sleep(nanoseconds: 2_000_000_000)
        }
        do {
            if mode == "sck", #available(macOS 13.0, *) {
                let s = SCK(system: system, mic: sckMic ? micSink : nil)
                try await s.start(withMic: sckMic)
                sck = s
            } else if mode == "sck" {
                errors.append("sck audio needs macOS 13+")
            } else if #available(macOS 14.2, *) {
                let t = Tap()
                try t.startWatched(system, onlyBundle: arg("--app"))
                tapObj = t
            } else {
                errors.append("tap needs macOS 14.2+")
            }
        } catch { errors.append("system: \(error.localizedDescription)") }
        sem.signal()
    }
    sem.wait()
    log("recording \(seconds) s, mode \(mode)\(sckMic ? " with sck mic" : ""), errors: \(errors)")
    Thread.sleep(forTimeInterval: seconds)
    let done = DispatchSemaphore(value: 0)
    Task {
        if #available(macOS 13.0, *) { await (sck as? SCK)?.stop() }
        done.signal()
    }
    done.wait()
    if #available(macOS 14.2, *) { (tapObj as? Tap)?.stopAll() }
    mic.stop()
    let report: [String: Any] = [
        "os": os, "mode": mode, "micAuth": AVCaptureDevice.authorizationStatus(for: .audio).rawValue, "tapBuffers": Array(tapBufferCounts), "micRestarts": mic.restarts, "voiceProcessing": mic.engine.inputNode.isVoiceProcessingEnabled, "micDevice": mic.deviceName, "tapRebuilds": tapRebuilds(tapObj), "sckMic": sckMic, "app": arg("--app") ?? "", "seconds": seconds,
        "wall": Date().timeIntervalSince(t0), "errors": errors,
        "system": system.report(), "mic": micSink.report(),
    ]
    let data = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    try data.write(to: dir.appendingPathComponent("report.json"))
    log("wrote \(dir.path)")
default:
    print("usage: p2 procs | p2 record --mode sck|tap [--seconds N] [--out DIR] [--app BUNDLE_ID] [--sck-mic]")
}
exit(0)
