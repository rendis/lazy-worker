// The screen mode of the capture helper of Meetings (`meeting-capture-helper --screen`). It looks at the window of
// a meeting program and describes it to the app. It decides nothing about what is shared content or who a person is:
// that is the app's rule (`meetings::screens::rule`). It reads what the system's own tools can read:
//   - the window, found by its id (ScreenCaptureKit), and watched one frame a second while it changes;
//   - faces, rectangles of the size of a tile, and lines of text with their places (Vision);
//   - the tile that Zoom, Meet or Teams marks as the one that speaks (a thin border of one color).
// The pixels stay here, in memory: the latest frame that changed, until the app asks for a cut of it (`keep`) or the next
// frame replaces it. A reading for a name (`read`) takes one picture of the window, reads it, and drops it at once.
// Nothing is written to a file, and no title of a window leaves this program.
//
// Frames use the same shape as the audio mode (see main.swift): [kind u8][length u32 little endian][payload].
// App to helper, kind 1: a JSON command.
//   {"cmd":"watch","bundles":[..],"browsers":[..],"pictures":true}   find the window of those programs
//   {"cmd":"read"}                                                    one reading of the window now (frame 0)
//   {"cmd":"keep","frame":N,"x":..,"y":..,"w":..,"h":..}               the cut of frame N (fractions of the window)
//   {"cmd":"analyze","frame":N}                                       the engine's look at frame N: the frame goes to the app as kind 6
//   {"cmd":"screen","frame":N,"x":..,"y":..,"w":..,"h":..}             the face gate on the cut of frame N: the cut goes to the app as kind 7
//   {"cmd":"stop"}  {"cmd":"quit"}
// Helper to app:
//   kind 2: {"event":"ready"|"window"(layout)|"nowindow"|"call"(open, title or none, windows)|"denied"|"failed"|"dropped"(frame), "faces"(frame, scores or none)}. "dropped" answers a
//           `keep` or an `analyze` that sends no picture, so the app does not wait for it.
//   kind 5: a small frame (like a picture, at most thumbWidth wide), sent for each frame that changed, to be hashed.
//   kind 3: a look (JSON) of a reading for a name (frame 0): frame, layout, w, h, faces, tiles, texts [{t, r}], highlight. Rectangles are
//           [x, y, w, h] as fractions of the window from its top left.
//   kind 4: a picture: frame u64, width u32, height u32, then red, green, blue, alpha bytes.
//   kind 6: the frame for the engine, in the shape of a picture: the faces and upper bodies that Vision finds on the whole frame are
//           filled grey first, then it is cut down to at most 512 pixels on a side, so a face that Vision missed is too small to
//           know. The app sends it to the engine the person chose. Kind 7: the cut of a frame for the face gate (at most 1280 wide,
//           1300000 pixels), read by the app's helper. Nothing but a failure to cut sends a `faces` event here.

import CoreGraphics
import CoreImage
import Foundation
import ScreenCaptureKit
import Vision

/// The largest picture that leaves this program, in pixels.
let maxPicturePixels = 4096 * 2304
/// The window is looked for again this often, so a window that opens or closes is followed.
let windowEvery: TimeInterval = 2
/// The widest small frame sent to the app: it hashes it to tell whether the window changed.
let thumbWidth = 384

// MARK: - what Vision reads

/// A Vision box (fractions from the bottom left) as fractions from the top left.
func topLeft(_ box: CGRect) -> [Double] {
    [Double(box.minX), Double(1 - box.maxY), Double(box.width), Double(box.height)]
}

struct Described {
    var faces: [[Double]] = []
    var tiles: [[Double]] = []
    var texts: [[String: Any]] = []
}

/// Faces, tile-sized rectangles and text with its places. `accurate` is for a reading of a name, where a small label
/// must be read right; a frame for pictures only needs where the text is.
func describe(_ image: CGImage, accurate: Bool, tiles wantTiles: Bool, faces wantFaces: Bool) -> Described {
    var described = Described()
    var requests: [VNRequest] = []
    let text = VNRecognizeTextRequest()
    text.recognitionLevel = accurate ? .accurate : .fast
    text.usesLanguageCorrection = false
    // The default (1/32 of the height) ignores a tile label, which is 1/70 of the height or less. A name is read small;
    // a frame for pictures only needs where the text is, so it keeps a higher bar and a lower cost.
    text.minimumTextHeight = accurate ? 0.008 : 0.01
    if accurate { text.automaticallyDetectsLanguage = true }
    requests.append(text)
    let faces = VNDetectFaceRectanglesRequest()
    if wantFaces { requests.append(faces) }
    let rectangles = VNDetectRectanglesRequest()
    // Aspect ratio is the shorter side over the longer one, 0...1 (Vision docs): a 16:9 tile is 0.56.
    rectangles.minimumAspectRatio = 0.5
    rectangles.maximumAspectRatio = 1.0
    rectangles.minimumSize = 0.15
    rectangles.minimumConfidence = 0.8
    rectangles.quadratureTolerance = 10
    rectangles.maximumObservations = 12
    if wantTiles { requests.append(rectangles) }
    let handler = VNImageRequestHandler(cgImage: image, options: [:])
    try? handler.perform(requests)
    for observation in text.results ?? [] {
        guard let line = observation.topCandidates(1).first, !line.string.isEmpty else { continue }
        described.texts.append(["t": line.string, "r": topLeft(observation.boundingBox)])
    }
    if wantFaces { described.faces = (faces.results ?? []).map { topLeft($0.boundingBox) } }
    if wantTiles { described.tiles = (rectangles.results ?? []).map { topLeft($0.boundingBox) } }
    return described
}

// MARK: - the frame for the engine

/// The longest side of the frame that leaves this device for the engine. At 512 the engine still finds a slide's box (20 of
/// 21 real frames of Zoom, Teams and Meet with Claude Haiku 5.5, 2026-12-20), and a face is a few pixels.
let glanceSide = 512

/// The frame with every face (its box grown by half) and every upper body that Vision finds filled grey, on the whole
/// frame before it is made small. `nil` when Vision cannot read it: the frame then never leaves.
func coverPeople(_ image: CGImage) -> CGImage? {
    let faces = VNDetectFaceRectanglesRequest()
    let bodies = VNDetectHumanRectanglesRequest()
    bodies.upperBodyOnly = true
    do { try VNImageRequestHandler(cgImage: image, options: [:]).perform([faces, bodies]) } catch { return nil }
    let (width, height) = (image.width, image.height)
    guard let space = CGColorSpace(name: CGColorSpace.sRGB),
          let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { return nil }
    let frame = CGRect(x: 0, y: 0, width: width, height: height)
    context.draw(image, in: frame)
    context.setFillColor(CGColor(red: 0.5, green: 0.5, blue: 0.5, alpha: 1))
    // Vision's boxes are fractions from the bottom left, as the context's own space.
    let boxes = (faces.results ?? []).map { $0.boundingBox.insetBy(dx: -$0.boundingBox.width * 0.5, dy: -$0.boundingBox.height * 0.5) } + (bodies.results ?? []).map { $0.boundingBox }
    for box in boxes {
        context.fill(CGRect(x: box.minX * Double(width), y: box.minY * Double(height), width: box.width * Double(width), height: box.height * Double(height)).intersection(frame))
    }
    return context.makeImage()
}

// MARK: - the mark of the speaker

/// The tile whose thin border has the mark's color, as fractions of the window from its top left. Long horizontal and
/// vertical runs of that color that meet make a border. A filled shape (a green button) makes runs that are stacked
/// thick, and is left out.
func markedTile(_ pixels: UnsafePointer<UInt8>, width: Int, height: Int, layout: String) -> [Double]? {
    var mask = [Bool](repeating: false, count: width * height)
    for i in 0..<(width * height) {
        mask[i] = isMark(layout, Int(pixels[i * 4]), Int(pixels[i * 4 + 1]), Int(pixels[i * 4 + 2]))
    }
    let longest = max(24, Int(0.05 * Double(width)))
    let tallest = max(24, Int(0.05 * Double(height)))
    var across: [(y: Int, from: Int, to: Int)] = []
    var down: [(x: Int, from: Int, to: Int)] = []
    for y in 0..<height {
        var x = 0
        while x < width {
            if mask[y * width + x] {
                let start = x
                while x < width && mask[y * width + x] { x += 1 }
                if x - start >= longest { across.append((y, start, x - 1)) }
            } else { x += 1 }
        }
    }
    for x in 0..<width {
        var y = 0
        while y < height {
            if mask[y * width + x] {
                let start = y
                while y < height && mask[y * width + x] { y += 1 }
                if y - start >= tallest { down.append((x, start, y - 1)) }
            } else { y += 1 }
        }
    }
    if across.isEmpty || down.isEmpty { return nil }
    // Union the runs that touch: a horizontal and a vertical run meet at a corner, and stacked rows are one thick line.
    let total = across.count + down.count
    var parent = Array(0..<total)
    func find(_ i: Int) -> Int {
        var at = i
        while parent[at] != at { parent[at] = parent[parent[at]]; at = parent[at] }
        return at
    }
    func join(_ a: Int, _ b: Int) { parent[find(a)] = find(b) }
    let slack = 3
    for (i, row) in across.enumerated() {
        for (j, column) in down.enumerated() where column.x >= row.from - slack && column.x <= row.to + slack && row.y >= column.from - slack && row.y <= column.to + slack {
            join(i, across.count + j)
        }
    }
    for i in 0..<across.count {
        for j in (i + 1)..<max(i + 1, across.count) where abs(across[i].y - across[j].y) <= 2 && across[i].from <= across[j].to && across[j].from <= across[i].to { join(i, j) }
    }
    var groups: [Int: (rows: Int, columns: Int, box: CGRect)] = [:]
    for (i, row) in across.enumerated() {
        let key = find(i)
        var group = groups[key] ?? (0, 0, .null)
        group.rows += 1
        group.box = group.box.union(CGRect(x: row.from, y: row.y, width: row.to - row.from + 1, height: 1))
        groups[key] = group
    }
    for (j, column) in down.enumerated() {
        let key = find(across.count + j)
        var group = groups[key] ?? (0, 0, .null)
        group.columns += 1
        group.box = group.box.union(CGRect(x: column.x, y: column.from, width: 1, height: column.to - column.from + 1))
        groups[key] = group
    }
    let window = Double(width * height)
    var best: CGRect?
    for group in groups.values where group.rows > 0 && group.columns > 0 && group.rows <= 24 && group.columns <= 24 {
        let share = Double(group.box.width * group.box.height) / window
        let aspect = Double(group.box.width / max(1, group.box.height))
        guard share >= 0.015 && share <= 0.6 && aspect >= 0.5 && aspect <= 3.2 else { continue }
        if best == nil || group.box.width * group.box.height > best!.width * best!.height { best = group.box }
    }
    guard let box = best else { return nil }
    return [Double(box.minX) / Double(width), Double(box.minY) / Double(height), Double(box.width) / Double(width), Double(box.height) / Double(height)]
}

/// The pixels of an image as red, green, blue, alpha, at most `limit` wide (a smaller copy is drawn when it is wider).
func rgbaBytes(_ image: CGImage, maxWidth limit: Int? = nil, maxPixels: Int = maxPicturePixels) -> (data: Data, width: Int, height: Int)? {
    var width = image.width
    var height = image.height
    if let limit, width > limit {
        height = height * limit / width
        width = limit
    }
    if width * height > maxPixels {
        let scale = (Double(maxPixels) / Double(width * height)).squareRoot()
        width = max(1, Int(Double(width) * scale))
        height = max(1, Int(Double(height) * scale))
    }
    guard width > 0, height > 0, let space = CGColorSpace(name: CGColorSpace.sRGB) else { return nil }
    var data = Data(count: width * height * 4)
    let drawn = data.withUnsafeMutableBytes { raw -> Bool in
        guard let context = CGContext(data: raw.baseAddress, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4, space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
        context.interpolationQuality = .high
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        return true
    }
    return drawn ? (data, width, height) : nil
}

// MARK: - the window

final class StreamOutput: NSObject, SCStreamOutput, SCStreamDelegate {
    private let handle: (CGImage) -> Void
    private let stopped: (SCStream, Error) -> Void
    private let images = CIContext()

    init(_ handle: @escaping (CGImage) -> Void, stopped: @escaping (SCStream, Error) -> Void) {
        self.handle = handle
        self.stopped = stopped
    }

    /// The system ended the stream (the permission was taken back, the window closed, the person pressed stop).
    func stream(_ stream: SCStream, didStopWithError error: Error) { stopped(stream, error) }

    func stream(_ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen, sample.isValid, let pixels = CMSampleBufferGetImageBuffer(sample) else { return }
        // A frame is complete when the window changed; an idle one repeats the last.
        if let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
           let raw = attachments.first?[.status] as? Int, SCFrameStatus(rawValue: raw) != .complete { return }
        let picture = CIImage(cvPixelBuffer: pixels)
        // Drawn into a copy of its own: the buffer goes back to the system.
        guard let image = images.createCGImage(picture, from: picture.extent) else { return }
        handle(image)
    }
}

/// Whether a call window of a program is open, and the name of the meeting, as the app was last told.
struct CallState: Equatable {
    let open: Bool
    let title: String?
    let windows: [String]
}

/// The watcher: finds the window, streams it while it changes, describes frames, cuts what the app asks, reads names.
final class ScreenWatcher {
    private let work = DispatchQueue(label: "screen.work")
    private var bundles: [String] = []
    private var browsers = Set<String>()
    private var pictures = false
    private var running = false
    private var window: SCWindow?
    private var layout = "other"
    private var stream: SCStream?
    private var output: StreamOutput?
    private var timer: DispatchSourceTimer?
    private var asked = false
    private var number: UInt64 = 0
    /// The newest frame, which the app may ask a cut of.
    private var held: (number: UInt64, image: CGImage)?
    /// The frame that the app asked the model about: it stays until the app cuts it or asks about another one, since the
    /// newest frame replaces `held` while the model works.
    private var pinned: (number: UInt64, image: CGImage)?
    private var listFailed = false
    /// Said again to each new watch, since the app forgets it with the session.
    private var call: CallState?

    func watch(bundles: [String], browsers: [String], pictures: Bool) {
        work.async {
            self.stopLocked()
            self.bundles = bundles
            self.browsers = Set(browsers)
            self.pictures = pictures
            self.call = nil
            guard CGPreflightScreenCaptureAccess() else {
                // Ask once (the system's own prompt), and say so: nothing is read until the person allows it.
                if !self.asked { self.asked = true; _ = CGRequestScreenCaptureAccess() }
                wire.event(["event": "denied"])
                return
            }
            self.running = true
            self.refresh()
            let timer = DispatchSource.makeTimerSource(queue: self.work)
            timer.schedule(deadline: .now() + windowEvery, repeating: windowEvery)
            timer.setEventHandler { self.refresh() }
            timer.resume()
            self.timer = timer
        }
    }

    func stop() { work.async { self.stopLocked() } }

    private func stopLocked() {
        running = false
        timer?.cancel()
        timer = nil
        endStream()
        window = nil
        held = nil
        pinned = nil
    }

    private func endStream() {
        if let stream { stream.stopCapture { _ in } }
        stream = nil
        output = nil
    }

    /// Looks for the window of the meeting, and follows it when it changes.
    private func refresh() {
        guard running else { return }
        // Every window, the ones off screen too: a call window that is minimized or in another space is still open.
        SCShareableContent.getExcludingDesktopWindows(true, onScreenWindowsOnly: false) { content, error in
            self.work.async {
                guard self.running else { return }
                // A refusal is not "no window": say so (once), and look again.
                guard let content else {
                    if error != nil, !self.listFailed {
                        self.listFailed = true
                        wire.event(["event": "failed", "code": "listFailed"])
                    }
                    return
                }
                self.listFailed = false
                let ours = content.windows.filter { window in
                    window.windowLayer == 0 && window.frame.width >= 300 && window.frame.height >= 200 && window.owningApplication.map { app in
                        self.bundles.contains { app.bundleIdentifier == $0 || app.bundleIdentifier.hasPrefix($0 + ".") }
                    } == true
                }
                let calls = ours.compactMap { window -> (SCWindow, String)? in
                    let bundle = window.owningApplication?.bundleIdentifier ?? ""
                    guard isCallProgram(bundle: bundle, browsers: self.browsers) else { return nil }
                    return classifyWindow(bundle: bundle, title: window.title ?? "", width: window.frame.width, height: window.frame.height, browsers: self.browsers).map { (window, $0) }
                }
                let candidates = content.windows.filter { window in
                    window.windowLayer == 0 && window.isOnScreen && onDisplay(frame: window.frame, onScreen: window.isOnScreen, displays: content.displays.map { $0.frame }) && window.frame.width >= 300 && window.frame.height >= 200 && window.owningApplication.map { app in
                        self.bundles.contains { app.bundleIdentifier == $0 || app.bundleIdentifier.hasPrefix($0 + ".") }
                    } == true
                }
                let seen = candidates.compactMap { window in classifyWindow(bundle: window.owningApplication?.bundleIdentifier ?? "", title: window.title ?? "", width: window.frame.width, height: window.frame.height, browsers: self.browsers).map { (window, $0) } }
                let found = seen.max { $0.0.frame.width * $0.0.frame.height < $1.0.frame.width * $1.0.frame.height }
                let named = (calls.first ?? found).flatMap { meetingName(layout: $0.1, title: $0.0.title ?? "") }
                // Every window that shows a meeting, on screen or not: a call on hold keeps its own.
                let shown = calls.isEmpty ? seen : calls
                let call = CallState(open: !calls.isEmpty, title: named, windows: Set(shown.compactMap { meetingKey(layout: $0.1, title: $0.0.title ?? "") }).sorted())
                if call != self.call {
                    self.call = call
                    var event: [String: Any] = ["event": "call", "open": call.open, "windows": call.windows]
                    if let title = call.title { event["title"] = title }
                    wire.event(event)
                }
                if let found, let window = self.window, found.0.windowID == window.windowID {
                    // The same window: follow it when it was resized, since the picture is scaled to the size the stream
                    // was configured for and the fractions of the app would no longer match the window.
                    if abs(found.0.frame.width - window.frame.width) >= 1 || abs(found.0.frame.height - window.frame.height) >= 1 {
                        self.endStream()
                        self.window = found.0
                        self.held = nil
                        self.pinned = nil
                        if self.pictures { self.begin(found.0) }
                    }
                    return
                }
                if found == nil && self.window == nil { return }
                self.endStream()
                self.held = nil
                self.pinned = nil
                self.window = found?.0
                self.layout = found?.1 ?? "other"
                if let found {
                    wire.event(["event": "window", "layout": found.1])
                    if self.pictures { self.begin(found.0) }
                } else {
                    wire.event(["event": "nowindow"])
                }
            }
        }
    }

    /// The window is on screen right now, with a frame that meets a display. `SCContentFilter(desktopIndependentWindow:)`
    /// asserts and ends the helper for a window that is not (Teams keeps hidden ones), and a window can leave between
    /// the list and the filter, so each filter is built after this check, read from the window server.
    private func stillOnScreen(_ window: SCWindow) -> Bool {
        guard let list = CGWindowListCopyWindowInfo([.optionIncludingWindow], window.windowID) as? [[String: Any]], let info = list.first,
              let bounds = (info[kCGWindowBounds as String] as? NSDictionary).flatMap({ CGRect(dictionaryRepresentation: $0 as CFDictionary) }) else { return false }
        let onScreen = (info[kCGWindowIsOnscreen as String] as? Bool) ?? false
        var ids = [CGDirectDisplayID](repeating: 0, count: 16)
        var count: UInt32 = 0
        guard CGGetActiveDisplayList(16, &ids, &count) == .success else { return false }
        return onDisplay(frame: bounds, onScreen: onScreen, displays: ids.prefix(Int(count)).map { CGDisplayBounds($0) })
    }

    private func begin(_ window: SCWindow) {
        guard stillOnScreen(window) else {
            // Forgotten, so that the next look finds a window that is there.
            self.window = nil
            wire.event(["event": "nowindow"])
            return
        }
        let filter = SCContentFilter(desktopIndependentWindow: window)
        let configuration = SCStreamConfiguration()
        let size = pixelSize(of: filter, window: window)
        configuration.width = size.width
        configuration.height = size.height
        configuration.minimumFrameInterval = CMTime(value: 1, timescale: 1)
        configuration.pixelFormat = kCVPixelFormatType_32BGRA
        configuration.showsCursor = false
        configuration.queueDepth = 3
        let output = StreamOutput({ [weak self] image in self?.work.async { self?.frame(image) } }, stopped: { [weak self] stopped, _ in
            self?.work.async {
                // Only the stream that is running now: one that this program ended itself is not a failure. The window is
                // forgotten so that the next look for it opens a new stream.
                guard let self, self.running, self.stream === stopped else { return }
                self.endStream()
                self.window = nil
                self.held = nil
                self.pinned = nil
                wire.event(["event": "failed", "code": "streamFailed"])
            }
        })
        let stream = SCStream(filter: filter, configuration: configuration, delegate: output)
        do {
            try stream.addStreamOutput(output, type: .screen, sampleHandlerQueue: DispatchQueue(label: "screen.frames"))
            stream.startCapture { error in
                if error != nil { wire.event(["event": "failed", "code": "streamFailed"]) }
            }
            self.stream = stream
            self.output = output
        } catch {
            wire.event(["event": "failed", "code": "streamFailed"])
        }
    }

    /// The pixels of the window: its size in points times the system's scale for it (twice on a retina display), at most
    /// 2880 wide so the text of a slide stays sharp without a huge frame.
    private func pixelSize(of filter: SCContentFilter, window: SCWindow) -> (width: Int, height: Int) {
        let info = SCShareableContent.info(for: filter)
        let points = info.contentRect.width > 0 && info.contentRect.height > 0 ? info.contentRect.size : window.frame.size
        let scale = min(CGFloat(max(1, info.pointPixelScale)), 2880 / max(1, points.width))
        return (max(1, Int(points.width * scale)), max(1, Int(points.height * scale)))
    }

    /// A frame of the watched window arrived (the cursor is hidden, so a frame is a change of the window, one at most each
    /// second). The app gets a small copy to hash; the frame stays here until the app asks for a cut of it.
    private func frame(_ image: CGImage) {
        guard running, pictures, let small = rgbaBytes(image, maxWidth: thumbWidth, maxPixels: thumbWidth * thumbWidth) else { return }
        number += 1
        held = (number, image)
        var payload = Data(capacity: 16 + small.data.count)
        withUnsafeBytes(of: number.littleEndian) { payload.append(contentsOf: $0) }
        withUnsafeBytes(of: UInt32(small.width).littleEndian) { payload.append(contentsOf: $0) }
        withUnsafeBytes(of: UInt32(small.height).littleEndian) { payload.append(contentsOf: $0) }
        payload.append(small.data)
        wire.send(kind: 5, payload, droppable: true)
    }

    /// The app asks the engine about a frame. The frame is pinned for the cut that may follow, and a copy with its people
    /// covered, at most `glanceSide` pixels on a side, goes to the app. A frame that is gone, or that cannot be covered, is dropped.
    func analyze(frame: UInt64) {
        work.async {
            if let held = self.held, held.number == frame { self.pinned = held }
            guard let pinned = self.pinned, pinned.number == frame, let covered = coverPeople(pinned.image),
                  let bytes = rgbaBytes(covered, maxWidth: min(glanceSide, glanceSide * covered.width / max(1, covered.height)))
            else {
                wire.event(["event": "dropped", "frame": frame])
                return
            }
            wire.send(kind: 6, Self.picture(frame: frame, bytes), droppable: false)
        }
    }

    /// The face gate on the cut of a frame: the cut itself goes to the app (at most 1280 pixels wide), whose detector looks
    /// for faces. The frame stays pinned for the `keep` that follows when the gate is clear.
    func screen(frame: UInt64, area: CGRect) {
        work.async {
            guard let held = [self.pinned, self.held].compactMap({ $0 }).first(where: { $0.number == frame }),
                  let cut = Self.cut(held.image, area), let bytes = rgbaBytes(cut, maxWidth: 1280, maxPixels: 1_300_000) else {
                wire.event(["event": "faces", "frame": frame])
                return
            }
            wire.send(kind: 7, Self.picture(frame: frame, bytes), droppable: false)
        }
    }

    /// The part of an image that `area` (fractions from the top left) names, or nothing when it is too small to be a picture.
    private static func cut(_ image: CGImage, _ area: CGRect) -> CGImage? {
        let width = Double(image.width)
        let height = Double(image.height)
        let rect = CGRect(x: (area.minX * width).rounded(), y: (area.minY * height).rounded(), width: (area.width * width).rounded(), height: (area.height * height).rounded())
            .intersection(CGRect(x: 0, y: 0, width: width, height: height))
        guard rect.width >= 8, rect.height >= 8 else { return nil }
        return image.cropping(to: rect)
    }

    /// The payload of a picture: the frame, the size, then red, green, blue, alpha.
    private static func picture(frame: UInt64, _ bytes: (data: Data, width: Int, height: Int)) -> Data {
        var payload = Data(capacity: 16 + bytes.data.count)
        withUnsafeBytes(of: frame.littleEndian) { payload.append(contentsOf: $0) }
        withUnsafeBytes(of: UInt32(bytes.width).littleEndian) { payload.append(contentsOf: $0) }
        withUnsafeBytes(of: UInt32(bytes.height).littleEndian) { payload.append(contentsOf: $0) }
        payload.append(bytes.data)
        return payload
    }

    /// The app wants the cut of a frame. Only that area leaves this program, and the frame is dropped.
    func keep(frame: UInt64, area: CGRect) {
        work.async {
            // Whatever stops the cut, the app is told, so it does not wait for a picture that never comes.
            let found = [self.pinned, self.held].compactMap { $0 }.first { $0.number == frame }
            guard let held = found else { wire.event(["event": "dropped", "frame": frame]); return }
            self.held = nil
            self.pinned = nil
            guard let cut = Self.cut(held.image, area), let bytes = rgbaBytes(cut) else {
                wire.event(["event": "dropped", "frame": frame])
                return
            }
            wire.send(kind: 4, Self.picture(frame: frame, bytes), droppable: false)
        }
    }

    /// How alike the cut of a frame is to the pictures kept before. Not measured yet: no distances, so the app takes the
    /// frame as new (this helper only keeps a frame that moved since the last picture, see `frame`).
    func compare(frame: UInt64) {
        wire.event(["event": "alike", "frame": frame, "distances": [Any]()])
    }

    /// One reading of the window for a name. The picture is read and dropped here, and nothing of it is kept.
    func read() {
        work.async {
            guard self.running, let window = self.window, !self.readingNow else { return }
            guard self.stillOnScreen(window) else { return }
            self.readingNow = true
            let layout = self.layout
            let configuration = SCStreamConfiguration()
            let filter = SCContentFilter(desktopIndependentWindow: window)
            let size = self.pixelSize(of: filter, window: window)
            configuration.width = size.width
            configuration.height = size.height
            configuration.showsCursor = false
            SCScreenshotManager.captureImage(contentFilter: filter, configuration: configuration) { image, _ in
                guard let image else { self.work.async { self.readingNow = false }; return }
                DispatchQueue.global(qos: .utility).async {
                    let described = describe(image, accurate: true, tiles: false, faces: false)
                    var tile: Any = NSNull()
                    if let small = rgbaBytes(image, maxWidth: 1920, maxPixels: 1920 * 1200) {
                        small.data.withUnsafeBytes { raw in
                            if let base = raw.bindMemory(to: UInt8.self).baseAddress, let found = markedTile(base, width: small.width, height: small.height, layout: layout) { tile = found }
                        }
                    }
                    wire.send(kind: 3, Self.json(["frame": 0, "layout": layout, "w": image.width, "h": image.height, "faces": [], "tiles": [], "texts": described.texts, "highlight": tile]), droppable: false)
                    self.work.async { self.readingNow = false }
                }
            }
        }
    }

    private var readingNow = false

    private static func json(_ object: [String: Any]) -> Data {
        (try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])) ?? Data()
    }
}

// MARK: - the mode

func screenMain() {
    let watcher = ScreenWatcher()
    func handle(_ command: [String: Any]) {
        switch command["cmd"] as? String {
        case "watch":
            let bundles = (command["bundles"] as? [String] ?? []).filter { $0.count <= 255 }
            let browsers = (command["browsers"] as? [String] ?? []).filter { $0.count <= 255 }
            watcher.watch(bundles: Array(bundles.prefix(64)), browsers: Array(browsers.prefix(64)), pictures: command["pictures"] as? Bool ?? false)
        case "read":
            watcher.read()
        case "keep":
            guard let frame = (command["frame"] as? NSNumber)?.uint64Value,
                  let x = (command["x"] as? NSNumber)?.doubleValue, let y = (command["y"] as? NSNumber)?.doubleValue,
                  let w = (command["w"] as? NSNumber)?.doubleValue, let h = (command["h"] as? NSNumber)?.doubleValue,
                  x >= 0, y >= 0, w > 0, h > 0, x + w <= 1.0001, y + h <= 1.0001 else { return }
            watcher.keep(frame: frame, area: CGRect(x: x, y: y, width: w, height: h))
        case "compare":
            if let frame = (command["frame"] as? NSNumber)?.uint64Value { watcher.compare(frame: frame) }
        case "analyze":
            if let frame = (command["frame"] as? NSNumber)?.uint64Value { watcher.analyze(frame: frame) }
        case "screen":
            guard let frame = (command["frame"] as? NSNumber)?.uint64Value,
                  let x = (command["x"] as? NSNumber)?.doubleValue, let y = (command["y"] as? NSNumber)?.doubleValue,
                  let w = (command["w"] as? NSNumber)?.doubleValue, let h = (command["h"] as? NSNumber)?.doubleValue,
                  x >= 0, y >= 0, w > 0, h > 0, x + w <= 1.0001, y + h <= 1.0001 else {
                // A cut that is not one has no gate: the app drops the frame.
                if let frame = (command["frame"] as? NSNumber)?.uint64Value { wire.event(["event": "faces", "frame": frame]) }
                return
            }
            watcher.screen(frame: frame, area: CGRect(x: x, y: y, width: w, height: h))
        case "stop":
            watcher.stop()
        case "quit":
            watcher.stop()
            exit(0)
        default:
            break
        }
    }
    signal(SIGPIPE, SIG_IGN)
    wire.event(["event": "ready"])
    Thread.detachNewThread {
        readCommands(handle) { watcher.stop() }
    }
    RunLoop.main.run()
}
