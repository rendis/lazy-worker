import AppKit
import WebKit

// Exercise the local study inside the same system web engine used by the Mac app.
let darkMode = CommandLine.arguments.contains("--dark")
let ocrMode = CommandLine.arguments.contains("--ocr")
let boardMode = CommandLine.arguments.contains("--board")
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
if darkMode { app.appearance = NSAppearance(named: .darkAqua) }
let config = WKWebViewConfiguration()
let args = CommandLine.arguments
let reopen = args.contains("--reopen")
let profile = args.firstIndex(of: "--profile").flatMap { args.indices.contains($0+1) ? UUID(uuidString: args[$0+1]) : nil }
if let profile, #available(macOS 14, *) {
    config.websiteDataStore = WKWebsiteDataStore(forIdentifier: profile)
} else {
    config.websiteDataStore = .nonPersistent()
}
config.userContentController.addUserScript(WKUserScript(source: """
window.addEventListener('error', e => window.startupIssue = e.message || 'resource error', true)
""", injectionTime: .atDocumentStart, forMainFrameOnly: true))
let compact = CommandLine.arguments.contains("--compact")
let web = WKWebView(frame: NSRect(x: 0, y: 0, width: compact ? 478 : 1200, height: compact ? 408 : 750), configuration: config)
final class Check: NSObject, WKNavigationDelegate {
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        webView.window?.makeKey()
        webView.window?.makeFirstResponder(webView)
        webView.callAsyncJavaScript(boardMode ? """
              while (!document.querySelector('#tools button')) {
                if (window.startupIssue) throw Error(window.startupIssue)
                await new Promise(requestAnimationFrame)
              }
              if (\(profile != nil)) return await (await import('/session-check.js')).sessionCheck(\(reopen))
              const start = performance.now()
              while (!document.hasFocus() && performance.now() - start < 1800)
                await new Promise(resolve => setTimeout(resolve, 30))
              const suite = await import('/board-check.js')
              if (\(compact)) return suite.checkToolbar()
              return await suite.check(\(darkMode), \(ocrMode))
              """ : """
              const $ = id => document.getElementById(id)
              const frame = () => new Promise(resolve => requestAnimationFrame(resolve))
              const pixels = () => {
                const c = $('board')
                return c.getContext('2d').getImageData(0,0,c.width,c.height).data
                  .filter((v,i) => i%4===3 && v>0).length
              }
              while (!$('home').open) {
                if (window.startupIssue) throw Error(window.startupIssue)
                await frame()
              }
              $('example').click()
              await frame()
              const full = pixels()
              $('expand').click()
              await frame()
              const small = pixels()
              $('expand').click()
              await frame()
              const restored = pixels()
              $('back').click()
              document.querySelector('[data-key=x]').click()
              return full > 10000 && small > 1000 && small < full && full === restored && $('finish').open
              """, arguments: [:], in: nil, in: .page) { result in
                  guard case .success(let ok) = result, ok as? Bool == true else { print("WebKit check failed \(result)"); exit(1) }
                  print(profile != nil ? "PASS session preferences and named board" : compact && boardMode ? "PASS compact toolbar" : boardMode ? "PASS infinite board, routing, selection, history and raster export" : "PASS WKWebView drew the board, resized and restored ink coverage, opened dirty close")
                  exit(0)
        }
    }
}
let check = Check()
web.navigationDelegate = check
// CSS focus indicators need a key window even when the study runs behind other windows.
final class StudyWindow: NSWindow {
    override var canBecomeKey: Bool { true }
}
let window = StudyWindow(contentRect: web.frame, styleMask: [.borderless], backing: .buffered, defer: false)
window.contentView = web
window.ignoresMouseEvents = true
window.hasShadow = false
window.alphaValue = 0.01
window.orderBack(nil)
window.makeKey()
window.makeFirstResponder(web)
web.load(URLRequest(url: URL(string: boardMode ? "http://127.0.0.1:5189/board.html" : "http://127.0.0.1:5189/")!))
DispatchQueue.main.asyncAfter(deadline: .now() + 30) { print("WebKit timeout. Check the demo server."); exit(1) }
app.run()
