// The screen mode of the capture helper of Meetings (`meeting-capture-helper --screen`). It looks at the window of
// a meeting program and describes it to the app. It decides nothing about what is shared content or who a person is:
// that is the app's rule (`meetings::screens::rule`). It reads what the system's own tools can read:
//   - the window, found by its id (ScreenCaptureKit), and watched one frame a second while it changes;
//   - faces, rectangles of the size of a tile, and lines of text with their places (Vision);
//   - the tile that Zoom or Meet marks as the one that speaks (a thin border of one color).
// The pixels stay here, in memory: the latest frame that changed, until the app asks for a cut of it (`keep`) or the next
// frame replaces it. A reading for a name (`read`) takes one picture of the window, reads it, and drops it at once.
// Nothing is written to a file, and no title of a window leaves this program.
//
// Frames use the same shape as the audio mode (see main.swift): [kind u8][length u32 little endian][payload].
// App to helper, kind 1: a JSON command.
//   {"cmd":"watch","bundles":[..],"browsers":[..],"pictures":true}   find the window of those programs
//   {"cmd":"read"}                                                    one reading of the window now (frame 0)
//   {"cmd":"keep","frame":N,"x":..,"y":..,"w":..,"h":..}               the cut of frame N (fractions of the window)
//   {"cmd":"stop"}  {"cmd":"quit"}
// Helper to app:
//   kind 2: {"event":"ready"|"window"(layout)|"nowindow"|"denied"|"failed"|"dropped"(frame)}. "dropped" answers a
//           `keep` that sends no picture, so the app does not wait for it.
//   kind 3: a look (JSON): frame, layout, w, h, change, faces, tiles, texts [{t, r}], highlight. Rectangles are
//           [x, y, w, h] as fractions of the window from its top left.
//   kind 4: a picture: frame u64, width u32, height u32, then red, green, blue, alpha bytes.

import CoreGraphics
import CoreImage
import Foundation
import ScreenCaptureKit
import Vision

/// The largest picture that leaves this program, in pixels.
let maxPicturePixels = 4096 * 2304
/// The window is looked for again this often, so a window that opens or closes is followed.
let windowEvery: TimeInterval = 2
/// A frame is analyzed only when this share of its coarse grid changed since the last one that was sent (the app has its
/// own, higher bar: this one only keeps a still window from being read every second).
let preGate = 0.005

let gridWidth = 96
let gridHeight = 54

/// Words that say a window of Zoom is a meeting (and not its home window with the chat and the contacts), in the
/// languages of Zoom's interface: a title in another language is not found, and no layout, picture or name follows.
let zoomMeetingWords = [
    "meeting", "webinar", "reunión", "reunion", "seminario", "reunião", "réunion", "besprechung", "riunione", "vergadering",
    "spotkanie", "toplantı", "встреча", "собрание", "会议", "會議", "会議", "ミーティング", "회의", "미팅",
]

// MARK: - the grid

/// A coarse gray picture of an image, to tell whether it changed.
func grayGrid(_ image: CGImage) -> [UInt8] {
    var data = [UInt8](repeating: 0, count: gridWidth * gridHeight)
    data.withUnsafeMutableBytes { raw in
        guard let context = CGContext(data: raw.baseAddress, width: gridWidth, height: gridHeight, bitsPerComponent: 8, bytesPerRow: gridWidth, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue) else { return }
        context.interpolationQuality = .medium
        context.draw(image, in: CGRect(x: 0, y: 0, width: gridWidth, height: gridHeight))
    }
    return data
}

/// The share of the cells inside `area` (fractions of the window from its top left) that moved by more than 6 levels.
func change(_ a: [UInt8], _ b: [UInt8], in area: CGRect? = nil) -> Double {
    guard a.count == b.count, !a.isEmpty else { return 1 }
    var cells = 0
    var moved = 0
    for y in 0..<gridHeight {
        for x in 0..<gridWidth {
            if let area {
                let cx = (Double(x) + 0.5) / Double(gridWidth)
                let cy = (Double(y) + 0.5) / Double(gridHeight)
                if !area.contains(CGPoint(x: cx, y: cy)) { continue }
            }
            cells += 1
            if abs(Int(a[y * gridWidth + x]) - Int(b[y * gridWidth + x])) > 6 { moved += 1 }
        }
    }
    return cells == 0 ? 1 : Double(moved) / Double(cells)
}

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
    rectangles.minimumAspectRatio = 1.2
    rectangles.maximumAspectRatio = 2.0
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

// MARK: - the mark of the speaker

/// Hue, saturation and value of a pixel, in 0...1 (hue in degrees).
func hsv(_ r: Int, _ g: Int, _ b: Int) -> (h: Double, s: Double, v: Double) {
    let (red, green, blue) = (Double(r) / 255, Double(g) / 255, Double(b) / 255)
    let high = max(red, green, blue)
    let low = min(red, green, blue)
    let delta = high - low
    guard delta > 0 else { return (0, 0, high) }
    var hue: Double
    if high == red { hue = 60 * ((green - blue) / delta).truncatingRemainder(dividingBy: 6) }
    else if high == green { hue = 60 * ((blue - red) / delta + 2) }
    else { hue = 60 * ((red - green) / delta + 4) }
    if hue < 0 { hue += 360 }
    return (hue, high == 0 ? 0 : delta / high, high)
}

/// Whether a pixel has the color that a layout draws around the tile of the speaker: Zoom green, Meet blue.
func isMark(_ layout: String, _ r: Int, _ g: Int, _ b: Int) -> Bool {
    let color = hsv(r, g, b)
    switch layout {
    case "zoom": return color.h >= 100 && color.h <= 150 && color.s >= 0.55 && color.v >= 0.45
    case "meet": return color.h >= 200 && color.h <= 232 && color.s >= 0.45 && color.v >= 0.6
    default: return false
    }
}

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

/// How the window of a program is told apart from the others of the same program. A title is read here and never sent.
func layoutOf(_ window: SCWindow, browsers: Set<String>) -> String? {
    guard let bundle = window.owningApplication?.bundleIdentifier else { return nil }
    let title = (window.title ?? "").lowercased()
    if bundle == "us.zoom.xos" || bundle.hasPrefix("us.zoom.xos.") {
        return zoomMeetingWords.contains { title.contains($0) } ? "zoom" : nil
    }
    if browsers.contains(where: { bundle == $0 || bundle.hasPrefix($0 + ".") }) {
        // A Meet page is titled "Meet - abc-defg-hij". No other page of a browser is a meeting.
        return title.hasPrefix("meet -") || title.hasPrefix("meet –") || title.hasPrefix("meet:") ? "meet" : nil
    }
    return nil
}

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
    /// The grid of the last frame that was sent, and the frame that the app may ask a cut of.
    private var lastSent: [UInt8]?
    private var held: (number: UInt64, image: CGImage, grid: [UInt8])?
    /// What the last kept picture looked like: where, and its grid, so only a change of that content counts.
    private var baseline: (area: CGRect, grid: [UInt8])?
    private var busy = false
    private var listFailed = false

    func watch(bundles: [String], browsers: [String], pictures: Bool) {
        work.async {
            self.stopLocked()
            self.bundles = bundles
            self.browsers = Set(browsers)
            self.pictures = pictures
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
        lastSent = nil
        baseline = nil
    }

    private func endStream() {
        if let stream { stream.stopCapture { _ in } }
        stream = nil
        output = nil
    }

    /// Looks for the window of the meeting, and follows it when it changes.
    private func refresh() {
        guard running else { return }
        SCShareableContent.getExcludingDesktopWindows(true, onScreenWindowsOnly: true) { content, error in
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
                let candidates = content.windows.filter { window in
                    window.windowLayer == 0 && window.frame.width >= 300 && window.frame.height >= 200 && window.owningApplication.map { app in
                        self.bundles.contains { app.bundleIdentifier == $0 || app.bundleIdentifier.hasPrefix($0 + ".") }
                    } == true
                }
                let found = candidates.compactMap { window in layoutOf(window, browsers: self.browsers).map { (window, $0) } }
                    .max { $0.0.frame.width * $0.0.frame.height < $1.0.frame.width * $1.0.frame.height }
                if let found, let window = self.window, found.0.windowID == window.windowID {
                    // The same window: follow it when it was resized, since the picture is scaled to the size the stream
                    // was configured for and the fractions of the app would no longer match the window.
                    if abs(found.0.frame.width - window.frame.width) >= 1 || abs(found.0.frame.height - window.frame.height) >= 1 {
                        self.endStream()
                        self.window = found.0
                        self.held = nil
                        self.lastSent = nil
                        self.baseline = nil
                        if self.pictures { self.begin(found.0) }
                    }
                    return
                }
                if found == nil && self.window == nil { return }
                self.endStream()
                self.held = nil
                self.lastSent = nil
                self.baseline = nil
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

    private func begin(_ window: SCWindow) {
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
                self.lastSent = nil
                self.baseline = nil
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

    /// A frame of the watched window arrived.
    private func frame(_ image: CGImage) {
        guard running, pictures, !busy else { return }
        let grid = grayGrid(image)
        var moved: Double
        if let baseline {
            moved = change(grid, baseline.grid, in: baseline.area)
            // The same content as the last picture: nothing to describe.
            if moved < preGate { return }
        } else {
            moved = lastSent.map { change(grid, $0) } ?? 1
            if moved < preGate && lastSent != nil { return }
        }
        lastSent = grid
        number += 1
        held = (number, image, grid)
        busy = true
        let layout = self.layout
        let at = number
        DispatchQueue.global(qos: .utility).async {
            let described = describe(image, accurate: false, tiles: true, faces: true)
            self.work.async {
                self.busy = false
                // A newer frame or a stopped watch made this one stale.
                guard self.running, self.held?.number == at else { return }
                wire.send(kind: 3, Self.json(["frame": at, "layout": layout, "w": image.width, "h": image.height, "change": moved, "faces": described.faces, "tiles": described.tiles, "texts": described.texts, "highlight": NSNull()]), droppable: false)
            }
        }
    }

    /// The app wants the cut of a frame. Only that area leaves this program, and the frame is dropped.
    func keep(frame: UInt64, area: CGRect) {
        work.async {
            // Whatever stops the cut, the app is told, so it does not wait for a picture that never comes.
            guard let held = self.held, held.number == frame else { wire.event(["event": "dropped", "frame": frame]); return }
            self.held = nil
            let width = Double(held.image.width)
            let height = Double(held.image.height)
            let rect = CGRect(x: (area.minX * width).rounded(), y: (area.minY * height).rounded(), width: (area.width * width).rounded(), height: (area.height * height).rounded())
                .intersection(CGRect(x: 0, y: 0, width: width, height: height))
            guard rect.width >= 8, rect.height >= 8, let cut = held.image.cropping(to: rect), let bytes = rgbaBytes(cut) else {
                wire.event(["event": "dropped", "frame": frame])
                return
            }
            self.baseline = (area, held.grid)
            var payload = Data(capacity: 16 + bytes.data.count)
            withUnsafeBytes(of: frame.littleEndian) { payload.append(contentsOf: $0) }
            withUnsafeBytes(of: UInt32(bytes.width).littleEndian) { payload.append(contentsOf: $0) }
            withUnsafeBytes(of: UInt32(bytes.height).littleEndian) { payload.append(contentsOf: $0) }
            payload.append(bytes.data)
            wire.send(kind: 4, payload, droppable: false)
        }
    }

    /// One reading of the window for a name. The picture is read and dropped here, and nothing of it is kept.
    func read() {
        work.async {
            guard self.running, let window = self.window, !self.readingNow else { return }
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
                    wire.send(kind: 3, Self.json(["frame": 0, "layout": layout, "w": image.width, "h": image.height, "change": 1, "faces": [], "tiles": [], "texts": described.texts, "highlight": tile]), droppable: false)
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
