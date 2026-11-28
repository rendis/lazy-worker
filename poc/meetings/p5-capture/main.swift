// P5: meeting window pictures and the privacy cover.
// Subcommands (run through `open -n build/P5Capture.app --args ...` so macOS asks for this app):
//   access                              report and request Screen Recording
//   windows                             list on-screen windows (owner, title length, id)
//   target --seconds N --every S        a window whose "slide" changes every S seconds, with a ticking clock
//   watch --window ID --seconds N [--fps 1] [--threshold 0.015] [--png DIR] [--max-png 4]
//                                       capture one window, keep a picture only on change; shows our floating panel
//   cover --seconds N [--mode cover|hide] [--poll 0.05] [--sharing none]
//                                       marker window with a cover; detects another capture and covers
//   record --seconds N [--fps 30] [--png DIR] [--max-png 6]
//                                       capture the main display and count marker (magenta) pixels per frame
// Every subcommand writes JSON to --out FILE (or stdout).
import AppKit
import ApplicationServices
import CoreMedia
import CoreVideo
import Foundation
import ImageIO
import ScreenCaptureKit
import UniformTypeIdentifiers
import VideoToolbox

// MARK: - helpers

var args = Array(CommandLine.arguments.dropFirst())
let command = args.first ?? "help"
func opt(_ name: String) -> String? {
    guard let i = args.firstIndex(of: "--" + name), i + 1 < args.count else { return nil }
    return args[i + 1]
}
func num(_ name: String, _ fallback: Double) -> Double { opt(name).flatMap(Double.init) ?? fallback }

var timebase = mach_timebase_info_data_t()
_ = mach_timebase_info(&timebase)
func seconds(mach: UInt64) -> Double { Double(mach) * Double(timebase.numer) / Double(timebase.denom) / 1e9 }
func now() -> Double { seconds(mach: mach_absolute_time()) }

func cpuSeconds() -> Double {
    var u = rusage()
    getrusage(RUSAGE_SELF, &u)
    return Double(u.ru_utime.tv_sec) + Double(u.ru_utime.tv_usec) / 1e6
        + Double(u.ru_stime.tv_sec) + Double(u.ru_stime.tv_usec) / 1e6
}

func finish(_ report: [String: Any]) -> Never {
    let data = try! JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    if let out = opt("out") {
        try! data.write(to: URL(fileURLWithPath: out))
    } else {
        FileHandle.standardOutput.write(data)
        FileHandle.standardOutput.write("\n".data(using: .utf8)!)
    }
    exit(0)
}

func fail(_ message: String, _ extra: [String: Any] = [:]) -> Never {
    var r = extra
    r["error"] = message
    r["screenRecordingPreflight"] = CGPreflightScreenCaptureAccess()
    finish(r)
}

let markerColor = NSColor(srgbRed: 1, green: 0, blue: 1, alpha: 1)

/// Counts marker pixels (sRGB magenta) on a sparse grid of a BGRA buffer.
func magentaCount(_ pb: CVPixelBuffer, step: Int = 4) -> Int {
    CVPixelBufferLockBaseAddress(pb, .readOnly)
    defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
    guard let base = CVPixelBufferGetBaseAddress(pb) else { return 0 }
    let w = CVPixelBufferGetWidth(pb), h = CVPixelBufferGetHeight(pb)
    let row = CVPixelBufferGetBytesPerRow(pb)
    let p = base.assumingMemoryBound(to: UInt8.self)
    var count = 0
    var y = 0
    while y < h {
        var x = 0
        while x < w {
            let o = y * row + x * 4
            let b = p[o], g = p[o + 1], r = p[o + 2]
            if r > 200 && b > 200 && g < 90 { count += 1 }
            x += step
        }
        y += step
    }
    return count
}

/// Downscaled grayscale thumbnail: the mean of 16 samples in each cell of a 64x36 grid.
let gridW = 64, gridH = 36
func thumbnail(_ pb: CVPixelBuffer) -> [UInt8] {
    CVPixelBufferLockBaseAddress(pb, .readOnly)
    defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
    guard let base = CVPixelBufferGetBaseAddress(pb) else { return [] }
    let w = CVPixelBufferGetWidth(pb), h = CVPixelBufferGetHeight(pb)
    let row = CVPixelBufferGetBytesPerRow(pb)
    let p = base.assumingMemoryBound(to: UInt8.self)
    var out = [UInt8](repeating: 0, count: gridW * gridH)
    for gy in 0..<gridH {
        for gx in 0..<gridW {
            var sum = 0
            for sy in 0..<4 {
                let y = min(h - 1, (gy * 4 + sy) * h / (gridH * 4))
                for sx in 0..<4 {
                    let x = min(w - 1, (gx * 4 + sx) * w / (gridW * 4))
                    let o = y * row + x * 4
                    sum += (Int(p[o + 2]) * 77 + Int(p[o + 1]) * 150 + Int(p[o]) * 29) >> 8
                }
            }
            out[gy * gridW + gx] = UInt8(sum / 16)
        }
    }
    return out
}

/// Change score: the share of grid cells whose mean gray moved by more than 6 levels.
func changeScore(_ a: [UInt8], _ b: [UInt8]) -> Double {
    guard a.count == b.count, !a.isEmpty else { return 1 }
    var changed = 0
    for i in 0..<a.count where abs(Int(a[i]) - Int(b[i])) > 6 { changed += 1 }
    return Double(changed) / Double(a.count)
}

func png(_ pb: CVPixelBuffer) -> Data? {
    var cg: CGImage?
    VTCreateCGImageFromCVPixelBuffer(pb, options: nil, imageOut: &cg)
    guard let image = cg else { return nil }
    let data = NSMutableData()
    guard let dest = CGImageDestinationCreateWithData(data, UTType.png.identifier as CFString, 1, nil) else { return nil }
    CGImageDestinationAddImage(dest, image, nil)
    guard CGImageDestinationFinalize(dest) else { return nil }
    return data as Data
}

func frameInfo(_ sb: CMSampleBuffer) -> (SCFrameStatus?, UInt64?) {
    guard let list = CMSampleBufferGetSampleAttachmentsArray(sb, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
          let a = list.first else { return (nil, nil) }
    let status = (a[.status] as? Int).flatMap(SCFrameStatus.init(rawValue:))
    return (status, a[.displayTime] as? UInt64)
}

final class Output: NSObject, SCStreamOutput, SCStreamDelegate {
    var onFrame: (CMSampleBuffer) -> Void = { _ in }
    var stopError: String?
    func stream(_ stream: SCStream, didOutputSampleBuffer sb: CMSampleBuffer, of type: SCStreamOutputType) {
        if type == .screen { onFrame(sb) }
    }
    func stream(_ stream: SCStream, didStopWithError error: Error) { stopError = "\(error)" }
}

func shareable() async -> SCShareableContent {
    do {
        return try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
    } catch {
        fail("SCShareableContent refused: \(error.localizedDescription)")
    }
}

func cocoaRect(fromCG r: CGRect) -> NSRect {
    let primary = NSScreen.screens.first?.frame.height ?? 0
    return NSRect(x: r.minX, y: primary - r.maxY, width: r.width, height: r.height)
}

func markerView(_ text: String, size: NSSize) -> NSView {
    let v = NSView(frame: NSRect(origin: .zero, size: size))
    v.wantsLayer = true
    v.layer?.backgroundColor = markerColor.cgColor
    let label = NSTextField(labelWithString: text)
    label.font = .boldSystemFont(ofSize: 28)
    label.textColor = .black
    label.sizeToFit()
    label.frame.origin = NSPoint(x: 16, y: size.height / 2 - label.frame.height / 2)
    v.addSubview(label)
    return v
}

/// Window list entries from Core Graphics, the way a detector without ScreenCaptureKit sees them.
func cgWindows() -> [[String: Any]] {
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
    return list.map { w in
        let b = w[kCGWindowBounds as String] as? [String: Any] ?? [:]
        return [
            "id": w[kCGWindowNumber as String] as? Int ?? 0,
            "owner": w[kCGWindowOwnerName as String] as? String ?? "",
            "pid": w[kCGWindowOwnerPID as String] as? Int ?? 0,
            "name": w[kCGWindowName as String] as? String ?? "",
            "layer": w[kCGWindowLayer as String] as? Int ?? 0,
            "bounds": "\(b["X"] ?? 0),\(b["Y"] ?? 0) \(b["Width"] ?? 0)x\(b["Height"] ?? 0)",
            "sharing": w[kCGWindowSharingState as String] as? Int ?? -1
        ]
    }
}

// MARK: - Accessibility signal (a reduced copy of src-tauri/native/Presentation.swift)

func indicatorLabel(_ label: String) -> Bool {
    ["screen sharing", "screen recording", "screen capture", "is sharing", "compartir pantalla",
     "compartiendo pantalla", "grabación de pantalla", "grabando la pantalla", "is recording", "está grabando"]
        .contains { label.contains($0) }
}

func axIndicator() -> String? {
    guard AXIsProcessTrusted(),
          let cc = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.controlcenter").first
    else { return nil }
    let app = AXUIElementCreateApplication(cc.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 0.03)
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(app, kAXExtrasMenuBarAttribute as CFString, &value) == .success,
          let v = value, CFGetTypeID(v) == AXUIElementGetTypeID() else { return nil }
    var queue: [(AXUIElement, Int)] = [(unsafeBitCast(v, to: AXUIElement.self), 0)]
    var i = 0
    while i < queue.count && i < 64 {
        let (node, depth) = queue[i]; i += 1
        for name in [kAXTitleAttribute, kAXDescriptionAttribute, kAXIdentifierAttribute, kAXHelpAttribute] {
            var l: CFTypeRef?
            if AXUIElementCopyAttributeValue(node, name as CFString, &l) == .success, let s = l as? String,
               indicatorLabel(s.lowercased()) { return s }
        }
        if depth < 2 {
            var c: CFTypeRef?
            if AXUIElementCopyAttributeValue(node, kAXChildrenAttribute as CFString, &c) == .success,
               let children = c as? [AXUIElement] {
                queue.append(contentsOf: children.prefix(24).map { ($0, depth + 1) })
            }
        }
    }
    return nil
}

// MARK: - subcommands

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
var keep: [AnyObject] = []

func access() {
    let before = CGPreflightScreenCaptureAccess()
    let asked = before ? true : CGRequestScreenCaptureAccess()
    finish(["preflight": before, "request": asked, "accessibility": AXIsProcessTrusted(),
            "bundle": Bundle.main.bundleIdentifier ?? "", "path": Bundle.main.bundlePath])
}

@MainActor func windows() async {
    let content = await shareable()
    let list = content.windows.filter { $0.windowLayer == 0 && $0.frame.width > 50 }.map { w -> [String: Any] in
        ["id": w.windowID, "owner": w.owningApplication?.applicationName ?? "",
         "bundle": w.owningApplication?.bundleIdentifier ?? "", "titleLength": w.title?.count ?? 0,
         "frame": "\(Int(w.frame.minX)),\(Int(w.frame.minY)) \(Int(w.frame.width))x\(Int(w.frame.height))",
         "active": w.isActive]
    }
    finish(["windows": list, "displays": content.displays.map { ["id": $0.displayID, "w": $0.width, "h": $0.height] }])
}

func target() {
    let secs = num("seconds", 30), every = num("every", 5)
    let w = NSWindow(contentRect: NSRect(x: 200, y: 200, width: 800, height: 450),
                     styleMask: [.titled], backing: .buffered, defer: false)
    w.title = "P5 target"
    let slide = NSTextField(labelWithString: "Slide 1")
    slide.font = .boldSystemFont(ofSize: 72)
    slide.frame = NSRect(x: 40, y: 160, width: 720, height: 120)
    let clock = NSTextField(labelWithString: "0")
    clock.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)
    clock.frame = NSRect(x: 740, y: 10, width: 50, height: 16)
    w.contentView?.addSubview(slide)
    w.contentView?.addSubview(clock)
    w.makeKeyAndOrderFront(nil)
    app.activate(ignoringOtherApps: true)
    keep.append(w)
    if let file = opt("idfile") { try? "\(w.windowNumber)".write(toFile: file, atomically: true, encoding: .utf8) }
    let start = now()
    var slides: [Double] = []
    Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { t in
        let e = now() - start
        clock.stringValue = "\(Int(e))"
        let n = Int(e / every) + 1
        if slide.stringValue != "Slide \(n)" {
            slide.stringValue = "Slide \(n)"
            // Make the slide change large: a new background tone too.
            w.contentView?.wantsLayer = true
            w.contentView?.layer?.backgroundColor = NSColor(white: n % 2 == 0 ? 0.75 : 0.95, alpha: 1).cgColor
            slides.append(e)
        }
        if e >= secs { t.invalidate(); finish(["windowID": w.windowNumber, "slideChangesAt": slides]) }
    }
}

@MainActor func watch() async {
    guard let id = opt("window").flatMap(UInt32.init) else { fail("--window ID needed") }
    let secs = num("seconds", 20), fps = num("fps", 1), threshold = num("threshold", 0.015)
    let pngDir = opt("png"), maxPNG = Int(num("max-png", 4))
    let content = await shareable()
    guard let win = content.windows.first(where: { $0.windowID == id }) else { fail("window \(id) not found") }
    let filter = SCContentFilter(desktopIndependentWindow: win)
    let scale = CGFloat(filter.pointPixelScale)
    let config = SCStreamConfiguration()
    config.width = Int(filter.contentRect.width * scale)
    config.height = Int(filter.contentRect.height * scale)
    config.minimumFrameInterval = CMTime(value: 1000, timescale: CMTimeScale(fps * 1000))
    config.pixelFormat = kCVPixelFormatType_32BGRA
    config.colorSpaceName = CGColorSpace.sRGB
    config.showsCursor = false
    config.queueDepth = 3

    // Our floating panel, placed over the middle of the watched window.
    let panelSize = NSSize(width: 420, height: 120)
    let wr = cocoaRect(fromCG: win.frame)
    let panel = NSPanel(contentRect: NSRect(x: wr.midX - panelSize.width / 2, y: wr.midY - panelSize.height / 2,
                                            width: panelSize.width, height: panelSize.height),
                        styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
    panel.level = .floating
    panel.isFloatingPanel = true
    panel.hidesOnDeactivate = false
    panel.contentView = markerView("P5PANEL-QZX7", size: panelSize)
    panel.orderFrontRegardless()
    keep.append(panel)

    var complete = 0, idle = 0, other = 0, kept = 0, keptBytes = 0, written = 0, panelHits = 0
    var pictures: [Data] = []  // in memory only
    var scores: [Double] = []
    var last: [UInt8] = []
    var callbackSeconds = 0.0
    let out = Output()
    out.onFrame = { sb in
        let (status, _) = frameInfo(sb)
        guard status == .complete, let pb = sb.imageBuffer else {
            if status == .idle { idle += 1 } else { other += 1 }
            return
        }
        let t0 = now()
        complete += 1
        if magentaCount(pb) > 0 { panelHits += 1 }
        let thumb = thumbnail(pb)
        let score = last.isEmpty ? 1 : changeScore(last, thumb)
        scores.append((score * 1000).rounded() / 1000)
        if score > threshold, let data = png(pb) {
            last = thumb
            kept += 1
            keptBytes += data.count
            pictures.append(data)
            if let dir = pngDir, written < maxPNG {
                try? data.write(to: URL(fileURLWithPath: dir).appendingPathComponent("watch-\(kept).png"))
                written += 1
            }
        }
        callbackSeconds += now() - t0
    }
    let stream = SCStream(filter: filter, configuration: config, delegate: out)
    keep.append(stream)
    keep.append(out)
    do {
        try stream.addStreamOutput(out, type: .screen, sampleHandlerQueue: .main)
    } catch { fail("addStreamOutput: \(error)") }
    let cpu0 = cpuSeconds(), wall0 = now()
    do { try await stream.startCapture() } catch { fail("startCapture refused: \(error.localizedDescription)") }
    let started = now() - wall0

    // Control: one display screenshot while the panel is up. It should contain the panel.
    var control: Int = -1
    try? await Task.sleep(nanoseconds: UInt64(min(3, secs / 2) * 1e9))
    if let display = content.displays.first(where: { $0.frame.contains(CGPoint(x: win.frame.midX, y: win.frame.midY)) }) {
        let c = SCStreamConfiguration()
        c.width = display.width; c.height = display.height
        c.pixelFormat = kCVPixelFormatType_32BGRA
        c.colorSpaceName = CGColorSpace.sRGB
        if let sb = try? await SCScreenshotManager.captureSampleBuffer(
            contentFilter: SCContentFilter(display: display, excludingWindows: []), configuration: c),
           let pb = sb.imageBuffer {
            control = magentaCount(pb)
            if let dir = pngDir, let d = png(pb) {
                try? d.write(to: URL(fileURLWithPath: dir).appendingPathComponent("control-display.png"))
            }
        }
    }
    let indicator = cgWindows().filter { ($0["owner"] as? String) == "Control Center" }
    try? await Task.sleep(nanoseconds: UInt64(max(0, secs - min(3, secs / 2)) * 1e9))
    try? await stream.stopCapture()
    let wall = now() - wall0
    finish([
        "window": ["id": id, "owner": win.owningApplication?.applicationName ?? "", "size": "\(config.width)x\(config.height)"],
        "fps": fps, "threshold": threshold, "seconds": wall, "startCaptureSeconds": started,
        "framesComplete": complete, "framesIdle": idle, "framesOther": other,
        "picturesKept": kept, "bytesKept": keptBytes, "bytesInMemory": pictures.reduce(0) { $0 + $1.count },
        "cpuSeconds": cpuSeconds() - cpu0, "callbackSeconds": callbackSeconds,
        "scores": scores, "panelMarkerFramesInWindowCapture": panelHits,
        "controlDisplayMarkerPixels": control, "controlCenterWindowsDuringCapture": indicator,
        "stopError": out.stopError ?? ""
    ])
}

func cover() {
    let secs = num("seconds", 20), poll = num("poll", 0.05), mode = opt("mode") ?? "cover"
    let size = NSSize(width: 640, height: 320)
    let w = NSWindow(contentRect: NSRect(x: 300, y: 300, width: size.width, height: size.height),
                     styleMask: [.titled], backing: .buffered, defer: false)
    w.title = "P5 cover"
    if opt("sharing") == "none" { w.sharingType = .none }
    let root = NSView(frame: NSRect(origin: .zero, size: size))
    root.addSubview(markerView("P5COVER-MARKER-7QX", size: size))
    let shield = NSView(frame: root.bounds)
    shield.wantsLayer = true
    shield.layer?.backgroundColor = NSColor(white: 0.2, alpha: 1).cgColor
    let note = NSTextField(labelWithString: "Hidden while the screen is shared")
    note.textColor = .white
    note.sizeToFit()
    note.frame.origin = NSPoint(x: 20, y: 20)
    shield.addSubview(note)
    shield.isHidden = true
    root.addSubview(shield)
    w.contentView = root
    w.makeKeyAndOrderFront(nil)
    app.activate(ignoringOtherApps: true)
    keep.append(w)

    // Baseline: every window that is on screen before any other capture starts.
    func key(_ x: [String: Any]) -> String { "\(x["owner"] ?? "")|\(x["name"] ?? "")|\(x["layer"] ?? "")|\(x["id"] ?? "")" }
    let baseline = Set(cgWindows().map(key))
    var seen = baseline
    var events: [[String: Any]] = []
    var coveredAt: Double?, detectedAt: Double?, detectedBy = ""
    var pollCost = 0.0, polls = 0, axCost = 0.0
    let start = now()
    Timer.scheduledTimer(withTimeInterval: poll, repeats: true) { _ in
        let t0 = now()
        let list = cgWindows()
        pollCost += now() - t0
        polls += 1
        for x in list where !seen.contains(key(x)) {
            seen.insert(key(x))
            var e = x; e["t"] = now()
            events.append(e)
            // Signal: a new Control Center window in the menu bar (the capture indicator).
            if detectedAt == nil, (x["owner"] as? String) == "Control Center", (x["layer"] as? Int ?? 0) >= 24 {
                detectedAt = now(); detectedBy = "cgwindow: \(x["name"] ?? "") \(x["bounds"] ?? "")"
            }
        }
        let a0 = now()
        if detectedAt == nil, let label = axIndicator() { detectedAt = now(); detectedBy = "ax: \(label)" }
        axCost += now() - a0
        if detectedAt != nil && coveredAt == nil {
            if mode == "hide" { w.orderOut(nil) } else { shield.isHidden = false; root.display() }
            CATransaction.flush()
            coveredAt = now()
        }
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + secs) {
        finish(["mode": mode, "startedAt": start, "detectedAt": detectedAt ?? 0, "coveredAt": coveredAt ?? 0,
                "detectedBy": detectedBy, "newWindows": events, "polls": polls,
                "cgPollMsMean": polls > 0 ? pollCost / Double(polls) * 1000 : 0,
                "axPollMsMean": polls > 0 ? axCost / Double(polls) * 1000 : 0,
                "accessibility": AXIsProcessTrusted(), "sharingType": w.sharingType.rawValue,
                "windowID": w.windowNumber])
    }
}

@MainActor func record() async {
    let secs = num("seconds", 6), fps = num("fps", 30)
    let pngDir = opt("png"), maxPNG = Int(num("max-png", 6))
    let content = await shareable()
    guard let display = content.displays.first(where: { $0.displayID == CGMainDisplayID() }) ?? content.displays.first
    else { fail("no display") }
    let config = SCStreamConfiguration()
    config.width = display.width; config.height = display.height
    config.minimumFrameInterval = CMTime(value: 1000, timescale: CMTimeScale(fps * 1000))
    config.pixelFormat = kCVPixelFormatType_32BGRA
    config.colorSpaceName = CGColorSpace.sRGB
    config.queueDepth = 5
    var frames: [[String: Any]] = []
    var written = 0, firstFrame = 0.0
    let out = Output()
    out.onFrame = { sb in
        let (status, display) = frameInfo(sb)
        guard status == .complete, let pb = sb.imageBuffer else { return }
        let t = display.map(seconds(mach:)) ?? now()
        if firstFrame == 0 { firstFrame = t }
        let m = magentaCount(pb)
        frames.append(["t": t, "arrived": now(), "marker": m])
        if let dir = pngDir, written < maxPNG, m > 0 || frames.count == 1, let d = png(pb) {
            try? d.write(to: URL(fileURLWithPath: dir).appendingPathComponent("record-\(frames.count).png"))
            written += 1
        }
    }
    let stream = SCStream(filter: SCContentFilter(display: display, excludingWindows: []), configuration: config, delegate: out)
    keep.append(stream); keep.append(out)
    do { try stream.addStreamOutput(out, type: .screen, sampleHandlerQueue: .main) } catch { fail("\(error)") }
    let startCall = now()
    do { try await stream.startCapture() } catch { fail("startCapture refused: \(error.localizedDescription)") }
    let startReturned = now()
    // One screenshot through the single-shot API too.
    var shot = -1
    if let sb = try? await SCScreenshotManager.captureSampleBuffer(
        contentFilter: SCContentFilter(display: display, excludingWindows: []), configuration: config),
       let pb = sb.imageBuffer { shot = magentaCount(pb) }
    try? await Task.sleep(nanoseconds: UInt64(secs * 1e9))
    try? await stream.stopCapture()
    let leaked = frames.filter { ($0["marker"] as? Int ?? 0) > 0 }
    finish(["startCaptureCalled": startCall, "startCaptureReturned": startReturned, "firstFrame": firstFrame,
            "frames": frames.count, "framesWithMarker": leaked.count,
            "lastMarkerFrame": leaked.last?["t"] ?? 0, "screenshotMarkerPixels": shot,
            "display": "\(display.width)x\(display.height)", "timeline": frames.prefix(40).map { $0 },
            "stopError": out.stopError ?? ""])
}

// MARK: - main

switch command {
case "access": access()
case "windows": Task { await windows() }
case "target": target()
case "watch": Task { await watch() }
case "cover": cover()
case "record": Task { await record() }
default:
    print("usage: p5 access|windows|target|watch|cover|record [--out FILE] ...")
    exit(2)
}
app.run()
