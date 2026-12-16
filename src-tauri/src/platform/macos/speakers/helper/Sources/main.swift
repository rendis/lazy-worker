// The speakers helper of Meetings: who speaks when in the meeting channel, with FluidAudio's offline diarization
// (pyannote community-1 segmentation, WeSpeaker embeddings, PLDA and VBx clustering). It runs inside the App Sandbox
// with no network, like the model helper. The app starts it with an empty environment, its standard input and output as
// pipes, and the files of the models as descriptors 3 and up (`MODEL_FILES` of `meetings-wire`'s `speakers`), already
// checked against their hashes. It talks in the frames of `meetings-wire`: `[kind u8][length u32 LE][payload]`.
//
// It keeps the meeting channel in its own memory for the session, as 16-bit samples, so a `refresh` can diarize the
// whole meeting so far, and a `who` can measure new stretches against the speakers of the last refresh. Nothing is
// written but the staged models, which go as soon as they have loaded. The audio goes with the process.

import CoreML
import Darwin
import FluidAudio
import Foundation

let requestKind: UInt8 = 1
let answerKind: UInt8 = 2
let maxFrame = 4 << 20
let maxSamples = 30 * 16_000
let maxSpans = 512
let firstModelFD: Int32 = 3
let modelFiles = [
    "Segmentation.mlmodelc/coremldata.bin", "Segmentation.mlmodelc/metadata.json", "Segmentation.mlmodelc/model.mil",
    "Segmentation.mlmodelc/weights/weight.bin", "Segmentation.mlmodelc/analytics/coremldata.bin",
    "FBank.mlmodelc/coremldata.bin", "FBank.mlmodelc/metadata.json", "FBank.mlmodelc/model.mil",
    "FBank.mlmodelc/weights/weight.bin", "FBank.mlmodelc/analytics/coremldata.bin",
    "Embedding.mlmodelc/coremldata.bin", "Embedding.mlmodelc/metadata.json", "Embedding.mlmodelc/model.mil",
    "Embedding.mlmodelc/weights/weight.bin", "Embedding.mlmodelc/analytics/coremldata.bin",
    "PldaRho.mlmodelc/coremldata.bin", "PldaRho.mlmodelc/metadata.json", "PldaRho.mlmodelc/model.mil",
    "PldaRho.mlmodelc/weights/weight.bin", "PldaRho.mlmodelc/analytics/coremldata.bin",
    "plda-parameters.json",
]
/// The largest model file the helper copies: the embedding weights are about 13 MB.
let maxModelFile = 64 << 20
/// The longest stream the helper keeps: four hours, 460 MB of 16-bit samples. Past it, `listen` fails and the app goes on
/// without refreshes.
let maxStream = 4 * 3600 * 16_000
let rate = 16_000.0

// MARK: - Frames

/// The protocol's own copy of standard output. Descriptor 1 points at nowhere, so nothing a library prints reaches the app.
let output: Int32 = {
    let own = dup(1)
    let null = open("/dev/null", O_WRONLY)
    if null >= 0 {
        dup2(null, 1)
        close(null)
    }
    return own
}()

func readExact(_ count: Int) -> [UInt8]? {
    var bytes = [UInt8](repeating: 0, count: count)
    var done = 0
    while done < count {
        let got = bytes.withUnsafeMutableBytes { read(0, $0.baseAddress! + done, count - done) }
        if got < 0, errno == EINTR { continue }
        if got <= 0 { return nil }
        done += got
    }
    return bytes
}

func readFrame() -> (UInt8, [UInt8])? {
    guard let header = readExact(5) else { return nil }
    let length = Int(header[1]) | Int(header[2]) << 8 | Int(header[3]) << 16 | Int(header[4]) << 24
    guard length <= maxFrame else { return nil }
    guard let payload = length == 0 ? [] : readExact(length) else { return nil }
    return (header[0], payload)
}

func writeAll(_ bytes: [UInt8]) -> Bool {
    var done = 0
    while done < bytes.count {
        let written = bytes.withUnsafeBytes { write(output, $0.baseAddress! + done, bytes.count - done) }
        if written < 0, errno == EINTR { continue }
        if written <= 0 { return false }
        done += written
    }
    return true
}

func answer(_ object: [String: Any]) -> Bool {
    guard let json = try? JSONSerialization.data(withJSONObject: object), json.count <= maxFrame else { return false }
    let length = UInt32(json.count)
    let header: [UInt8] = [answerKind, UInt8(length & 0xff), UInt8(length >> 8 & 0xff), UInt8(length >> 16 & 0xff), UInt8(length >> 24)]
    return writeAll(header + [UInt8](json))
}

func failed(_ code: String) -> Bool {
    answer(["answer": "failed", "code": code])
}

/// A request: its JSON and the audio after it.
func parseRequest(_ payload: [UInt8]) -> ([String: Any], [Float])? {
    guard payload.count >= 4 else { return nil }
    let length = Int(payload[0]) | Int(payload[1]) << 8 | Int(payload[2]) << 16 | Int(payload[3]) << 24
    guard length <= payload.count - 4 else { return nil }
    guard let object = try? JSONSerialization.jsonObject(with: Data(payload[4..<(4 + length)])) as? [String: Any] else { return nil }
    let audio = payload[(4 + length)...]
    guard audio.count % 4 == 0, audio.count / 4 <= maxSamples else { return nil }
    var samples = [Float](repeating: 0, count: audio.count / 4)
    // The wire is little endian, as this machine is.
    samples.withUnsafeMutableBytes { target in audio.withUnsafeBytes { target.copyMemory(from: $0) } }
    guard samples.allSatisfy({ $0.isFinite }) else { return nil }
    return (object, samples)
}

// MARK: - Models

/// Whether the system refuses this program a network socket, which the sandbox does.
func sandboxed() -> Bool {
    let socket = Darwin.socket(AF_INET, SOCK_DGRAM, 0)
    if socket < 0 { return true }
    defer { close(socket) }
    var address = sockaddr_in()
    address.sin_family = sa_family_t(AF_INET)
    address.sin_addr.s_addr = inet_addr("127.0.0.1")
    let bound = withUnsafePointer(to: &address) {
        $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(socket, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) }
    }
    return bound != 0
}

/// CoreML loads a compiled model by its folder. The files are copied from their descriptors into the private temporary
/// folder of the sandbox, loaded, and removed.
func stageModels() throws -> URL {
    let folder = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("speakers-\(getpid())")
    try? FileManager.default.removeItem(at: folder)
    for (index, name) in modelFiles.enumerated() {
        let target = folder.appendingPathComponent(name)
        try FileManager.default.createDirectory(at: target.deletingLastPathComponent(), withIntermediateDirectories: true)
        let source = firstModelFD + Int32(index)
        var bytes = [UInt8]()
        var chunk = [UInt8](repeating: 0, count: 1 << 20)
        var offset: off_t = 0
        while true {
            let got = chunk.withUnsafeMutableBytes { pread(source, $0.baseAddress!, $0.count, offset) }
            if got < 0 { throw POSIXError(.EIO) }
            if got == 0 { break }
            bytes.append(contentsOf: chunk[0..<got])
            offset += off_t(got)
            if bytes.count > maxModelFile { throw POSIXError(.EFBIG) }
        }
        guard FileManager.default.createFile(atPath: target.path, contents: Data(bytes), attributes: [.posixPermissions: 0o600]) else {
            throw POSIXError(.EIO)
        }
    }
    return folder
}

/// The PLDA parameters as FluidAudio's own loader reads them: `tensors.psi.data_base64`, little endian `Float`.
func pldaPsi(_ url: URL) throws -> [Double] {
    let root = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]
    guard let tensors = root?["tensors"] as? [String: Any], let psi = tensors["psi"] as? [String: Any],
        let base64 = psi["data_base64"] as? String, let data = Data(base64Encoded: base64, options: [.ignoreUnknownCharacters]),
        data.count >= MemoryLayout<Float>.size
    else { throw POSIXError(.EINVAL) }
    var floats = [Float](repeating: 0, count: data.count / MemoryLayout<Float>.size)
    _ = floats.withUnsafeMutableBytes { data.copyBytes(to: $0) }
    return floats.map(Double.init)
}

/// The models as FluidAudio's `OfflineDiarizerModels.load` sets them up: segmentation, embedding and PLDA on every
/// compute unit, the filter bank on the CPU.
func loadModels(_ folder: URL) throws -> OfflineDiarizerModels {
    func model(_ name: String, _ units: MLComputeUnits) throws -> MLModel {
        let configuration = MLModelConfiguration()
        configuration.computeUnits = units
        return try MLModel(contentsOf: folder.appendingPathComponent(name), configuration: configuration)
    }
    return OfflineDiarizerModels(
        segmentationModel: try model("Segmentation.mlmodelc", .all),
        fbankModel: try model("FBank.mlmodelc", .cpuOnly),
        embeddingModel: try model("Embedding.mlmodelc", .all),
        pldaRhoModel: try model("PldaRho.mlmodelc", .all),
        pldaPsi: try pldaPsi(folder.appendingPathComponent("plda-parameters.json")),
        compilationDuration: 0
    )
}

// MARK: - The stream

/// The meeting channel so far, as 16-bit samples: half the memory of floats, and far below what a speaker model hears.
/// A value copy is a snapshot (copy on write), so a refresh reads a fixed stream.
struct Stream: AudioSampleSource {
    var samples: [Int16] = []

    var sampleCount: Int { samples.count }

    func copySamples(into destination: UnsafeMutablePointer<Float>, offset: Int, count: Int) throws {
        let start = max(0, offset)
        guard count > 0, start < samples.count else { return }
        let available = min(samples.count - start, count)
        for index in 0..<available {
            destination[index] = Float(samples[start + index]) / 32_767
        }
    }

    mutating func append(_ more: [Float]) {
        samples.append(contentsOf: more.map { Int16((min(max($0, -1), 1) * 32_767).rounded()) })
    }
}

func cosine(_ a: [Float], _ b: [Float]) -> Float {
    var dot: Float = 0, na: Float = 0, nb: Float = 0
    for index in 0..<min(a.count, b.count) {
        dot += a[index] * b[index]
        na += a[index] * a[index]
        nb += b[index] * b[index]
    }
    return dot / max(1e-9, (na * nb).squareRoot())
}

/// A speaker id of a refresh (`S1`, `S2`, ...) as its number from 0.
func speakerIndex(_ id: String) -> Int? {
    guard id.hasPrefix("S"), let number = Int(id.dropFirst()), number >= 1, number <= 64 else { return nil }
    return number - 1
}

func run() async -> Int32 {
    let manager = OfflineDiarizerManager(config: .default)
    do {
        let folder = try stageModels()
        defer { try? FileManager.default.removeItem(at: folder) }
        manager.initialize(models: try loadModels(folder))
    } catch {
        _ = failed("meetingsModelLoadFailed")
        return 1
    }
    guard answer(["answer": "ready", "sandboxed": sandboxed()]) else { return 1 }
    var stream = Stream()
    /// The voices of the last refresh: each speaker's number and its centroid.
    var voices: [(Int, [Float])] = []
    while let (kind, payload) = readFrame() {
        guard kind == requestKind, let (request, samples) = parseRequest(payload), let op = request["op"] as? String else { return 1 }
        switch op {
        case "listen":
            guard stream.samples.count + samples.count <= maxStream else {
                guard failed("meetingsSpeakersFull") else { return 1 }
                continue
            }
            stream.append(samples)
            guard answer(["answer": "kept", "heardMs": stream.samples.count / 16]) else { return 1 }
        case "refresh":
            do {
                guard stream.samples.count >= Int(rate) else {
                    guard answer(["answer": "turns", "turns": [[Int]]()]) else { return 1 }
                    continue
                }
                let result = try await manager.process(audioSource: stream, audioLoadingSeconds: 0)
                voices = (result.speakerDatabase ?? [:]).compactMap { id, centroid in speakerIndex(id).map { ($0, centroid) } }
                let turns: [[Int]] = result.segments.compactMap { segment in
                    guard let speaker = speakerIndex(segment.speakerId), segment.endTimeSeconds >= segment.startTimeSeconds else { return nil }
                    return [Int((segment.startTimeSeconds * 1000).rounded()), Int((segment.endTimeSeconds * 1000).rounded()), speaker]
                }
                guard answer(["answer": "turns", "turns": turns]) else { return 1 }
            } catch {
                guard failed("meetingsSpeakersFailed") else { return 1 }
            }
        case "who":
            guard let raw = request["spans"] as? [[Int]], raw.count <= maxSpans,
                raw.allSatisfy({ $0.count == 2 && $0[0] >= 0 && $0[0] < $0[1] })
            else { return 1 }
            let heard = Double(stream.samples.count) / rate
            // A stretch the stream does not hold yet, or no refresh yet: no speaker.
            let asked = raw.enumerated().filter { !voices.isEmpty && Double($0.element[0]) / 1000 < heard }
            var speakers = [Any](repeating: NSNull(), count: raw.count)
            var scores = [Any](repeating: NSNull(), count: raw.count)
            if !asked.isEmpty {
                do {
                    let spans = asked.map { (Double($0.element[0]) / 1000)..<min(heard, Double($0.element[1]) / 1000) }
                    let embeddings = try await manager.embedSpans(audioSource: stream, spans: spans)
                    for ((index, _), embedding) in zip(asked, embeddings) {
                        // The app decides what a score is worth (a stretch that sounds like nobody is a new voice).
                        // A score that is not a number (a broken embedding) names nobody and never wins over a voice
                        // that has one: JSON cannot carry it, and the serializer would abort the helper on it.
                        let scored = voices.map { ($0.0, cosine($0.1, embedding)) }.filter { $0.1.isFinite }
                        if let best = scored.max(by: { $0.1 < $1.1 }) {
                            speakers[index] = best.0
                            scores[index] = best.1
                        }
                    }
                } catch {
                    // A stretch too short to measure: no speaker, and the app keeps who spoke last.
                }
            }
            guard answer(["answer": "speakers", "speakers": speakers, "scores": scores]) else { return 1 }
        case "quit":
            return 0
        default:
            return 1
        }
    }
    return 0
}

exit(await run())
