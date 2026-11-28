// P7 step 1: a plain WKWebView window that shows a transcript and a picture served from memory
// through an own URL scheme, then copies text, closes the window and quits.
// Usage (through run.sh): P7Webview.app/Contents/MacOS/P7Webview <config.json> [-NSQuitAlwaysKeepsWindows YES]
// The config names the store mode, whether the window is restorable, and the files the runner wrote
// (the page and the picture). The app reads them into memory once and serves them from there.
import AppKit
import WebKit

struct Config: Decodable {
    let mode: String          // "persistent" (default store) or "ephemeral" (nonPersistent)
    let restorable: Bool      // NSWindow.isRestorable
    let title: String         // native window title
    let page: String          // path of the HTML page
    let png: String           // path of the picture
    let report: String        // where the app writes its JSON report (no content)
    let close: Bool           // close the window before quitting (false: quit with it open)
}

let cfg = try! JSONDecoder().decode(Config.self, from: Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1])))
let pageData = try! Data(contentsOf: URL(fileURLWithPath: cfg.page))
let pngData = try! Data(contentsOf: URL(fileURLWithPath: cfg.png))
var report: [String: Any] = ["mode": cfg.mode, "restorable": cfg.restorable, "close": cfg.close,
                             "NSQuitAlwaysKeepsWindows": UserDefaults.standard.bool(forKey: "NSQuitAlwaysKeepsWindows")]

final class Scheme: NSObject, WKURLSchemeHandler {
    var served: [String] = []
    func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
        let url = task.request.url!
        let body: Data, mime: String
        switch url.path {
        case "/index.html": (body, mime) = (pageData, "text/html; charset=utf-8")
        case "/pic.png": (body, mime) = (pngData, "image/png")
        default:
            task.didFailWithError(NSError(domain: "p7", code: 404)); return
        }
        served.append(url.path)
        // Same headers in both modes, and cacheable on purpose: the worst case for the store.
        let response = HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1",
                                       headerFields: ["Content-Type": mime, "Content-Length": "\(body.count)",
                                                      "Cache-Control": "max-age=3600"])!
        task.didReceive(response)
        task.didReceive(body)
        task.didFinish()
    }
    func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {}
}

// Lets AppKit save the window for restoration, as a document or Tauri window would be.
final class Restorer: NSObject, NSWindowRestoration {
    static func restoreWindow(withIdentifier identifier: NSUserInterfaceItemIdentifier, state: NSCoder,
                              completionHandler: @escaping (NSWindow?, Error?) -> Void) {
        completionHandler(nil, nil)
    }
}

final class App: NSObject, NSApplicationDelegate, WKScriptMessageHandler {
    var window: NSWindow!
    var web: WKWebView!
    let scheme = Scheme()
    var saved: [[NSPasteboard.PasteboardType: Data]] = []

    func applicationDidFinishLaunching(_ note: Notification) {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = cfg.mode == "ephemeral" ? .nonPersistent() : .default()
        config.setURLSchemeHandler(scheme, forURLScheme: "lwmeet")
        config.userContentController.add(self, name: "p7")
        config.userContentController.add(self, name: "copy")
        report["isPersistent"] = config.websiteDataStore.isPersistent

        window = NSWindow(contentRect: NSRect(x: 200, y: 200, width: 720, height: 520),
                          styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
        window.title = cfg.title
        window.isRestorable = cfg.restorable
        window.identifier = NSUserInterfaceItemIdentifier("p7-meeting")
        window.restorationClass = Restorer.self
        window.invalidateRestorableState()
        web = WKWebView(frame: window.contentView!.bounds, configuration: config)
        web.autoresizingMask = [.width, .height]
        window.contentView!.addSubview(web)
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        web.load(URLRequest(url: URL(string: "lwmeet://meeting/index.html")!))
        // Safety net: never hang the runner.
        DispatchQueue.main.asyncAfter(deadline: .now() + 40) { report["timeout"] = true; self.finish() }
    }

    func userContentController(_ c: WKUserContentController, didReceive message: WKScriptMessage) {
        switch message.name {
        case "p7":
            report["page"] = message.body
            copyTests()
        case "copy":
            // The page intercepted a copy: write the text as the app's CopyText would, marked concealed.
            let pb = NSPasteboard.general
            pb.clearContents()
            let item = NSPasteboardItem()
            item.setString(message.body as? String ?? "", forType: .string)
            item.setData(Data(), forType: NSPasteboard.PasteboardType("org.nspasteboard.ConcealedType"))
            pb.writeObjects([item])
        default: break
        }
    }

    func types() -> [String] { NSPasteboard.general.types?.map(\.rawValue) ?? [] }

    func copyTests() {
        let pb = NSPasteboard.general
        // Keep the user's clipboard and put it back at the end.
        saved = (pb.pasteboardItems ?? []).map { item in
            var d: [NSPasteboard.PasteboardType: Data] = [:]
            for t in item.types { if let v = item.data(forType: t) { d[t] = v } }
            return d
        }
        // 1. WebKit's own copy of a selection (Edit > Copy / Cmd-C).
        web.evaluateJavaScript("selectEl('c1')") { _, _ in
            NSApp.sendAction(#selector(NSText.copy(_:)), to: self.web, from: nil)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.7) {
                report["copyPlainTypes"] = self.types()
                // 2. The page's copy listener stops WebKit and asks the app to write it concealed.
                self.web.evaluateJavaScript("intercept = true; selectEl('c2')") { _, _ in
                    NSApp.sendAction(#selector(NSText.copy(_:)), to: self.web, from: nil)
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.7) {
                        report["copyConcealedTypes"] = self.types()
                        self.restoreClipboard()
                        report["served"] = self.scheme.served
                        if cfg.close { self.window.close() }
                        // With the window open, give AppKit time to write the saved state.
                        DispatchQueue.main.asyncAfter(deadline: .now() + (cfg.close ? 1.5 : 6)) { self.finish() }
                    }
                }
            }
        }
    }

    func restoreClipboard() {
        let pb = NSPasteboard.general
        pb.clearContents()
        let items = saved.map { d -> NSPasteboardItem in
            let item = NSPasteboardItem()
            for (t, v) in d { item.setData(v, forType: t) }
            return item
        }
        if !items.isEmpty { pb.writeObjects(items) }
    }

    /// AppKit may delete the saved state on a normal quit, so look at it while the app still runs.
    func savedStateNow() -> [String: Any] {
        let dir = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Saved Application State/\(Bundle.main.bundleIdentifier!).savedState")
        let names = (try? FileManager.default.contentsOfDirectory(atPath: dir.path)) ?? []
        let needle = [cfg.title.data(using: .utf8)!, cfg.title.data(using: .utf16LittleEndian)!]
        let hits = names.filter { n in
            guard let d = try? Data(contentsOf: dir.appendingPathComponent(n)) else { return false }
            return needle.contains { d.range(of: $0) != nil }
        }
        return ["exists": FileManager.default.fileExists(atPath: dir.path), "files": names, "titleIn": hits]
    }

    func finish() {
        report["savedStateBeforeQuit"] = savedStateNow()
        let data = try! JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
        try! data.write(to: URL(fileURLWithPath: cfg.report))
        NSApp.terminate(nil)
    }
    func applicationShouldTerminateAfterLastWindowClosed(_ s: NSApplication) -> Bool { false }
    func applicationSupportsSecureRestorableState(_ app: NSApplication) -> Bool { true }
}

let app = NSApplication.shared
let delegate = App()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
