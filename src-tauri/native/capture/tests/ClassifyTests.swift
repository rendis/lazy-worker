import Foundation

// Run: npm run test:capture. Window titles are fixtures; the real ones are device checks.
@main struct ClassifyTests {
    static var failed = 0

    static func check(_ got: String?, _ want: String?, _ what: String) {
        if got != want { failed += 1; print("FAIL \(what): got \(got ?? "nil"), want \(want ?? "nil")") }
    }

    static func checkFlag(_ got: Bool, _ want: Bool, _ what: String) {
        if got != want { failed += 1; print("FAIL \(what): got \(got), want \(want)") }
    }

    static func main() {
        let screen = CGRect(x: 0, y: 0, width: 1512, height: 982)
        let window = CGRect(x: 100, y: 100, width: 800, height: 600)
        checkFlag(onDisplay(frame: window, onScreen: true, displays: [screen]), true, "a window on the display")
        checkFlag(onDisplay(frame: CGRect(x: 1400, y: 900, width: 800, height: 600), onScreen: true, displays: [screen]), true, "a window half off the display")
        checkFlag(onDisplay(frame: window, onScreen: false, displays: [screen]), false, "a window that is not on screen")
        checkFlag(onDisplay(frame: CGRect(x: 5000, y: 100, width: 800, height: 600), onScreen: true, displays: [screen]), false, "a window beside every display")
        checkFlag(onDisplay(frame: .zero, onScreen: true, displays: [screen]), false, "an empty frame")
        checkFlag(onDisplay(frame: window, onScreen: true, displays: []), false, "no display")
        let browsers: Set<String> = ["com.google.Chrome", "com.apple.Safari", "org.mozilla.firefox", "com.microsoft.edgemac", "com.brave.Browser", "company.thebrowser.Browser"]
        let cases: [(String, String, Double, Double, String?)] = [
            ("us.zoom.xos", "Zoom Meeting", 1280, 720, "zoom"),
            ("us.zoom.xos", "Reunión de Zoom", 1280, 720, "zoom"),
            ("us.zoom.xos", "Zoom Workplace", 900, 600, nil),
            ("com.microsoft.teams2", "Weekly sync | Microsoft Teams", 1100, 700, "teams"),
            ("com.microsoft.teams2", "Sincronización semanal | Microsoft Teams", 1100, 700, "teams"),
            ("com.microsoft.teams2", "Chat | Pedro Ruiz | Microsoft Teams", 1400, 900, nil),
            ("com.microsoft.teams2", "Calendario | Microsoft Teams", 1400, 900, nil),
            ("com.microsoft.teams2", "Microsoft Teams", 600, 400, nil),
            ("com.microsoft.teams2", "Weekly sync | Microsoft Teams", 320, 200, nil),
            ("com.microsoft.teams2", "", 1100, 700, nil),
            ("com.microsoft.teams", "Meeting with Laura | Microsoft Teams", 1000, 700, "teams"),
            ("com.google.Chrome", "Meet - abc-defg-hij - Google Chrome", 1440, 900, "meet"),
            ("com.apple.Safari", "Meet – abc-defg-hij", 1440, 900, "meet"),
            ("org.mozilla.firefox", "Meet - abc-defg-hij — Mozilla Firefox", 1440, 900, "meet"),
            ("com.google.Chrome", "Meet - Docs - Google Docs", 1440, 900, nil),
            ("com.google.Chrome", "meet notes - Google Docs", 1440, 900, nil),
            ("com.google.Chrome", "Meet the team - YouTube", 1440, 900, nil),
            ("com.google.Chrome", "Google Meet", 1440, 900, nil),
            ("com.google.Chrome", "Weekly sync | Microsoft Teams - Google Chrome", 1440, 900, "teams"),
            ("com.apple.Safari", "Chat | Microsoft Teams", 1440, 900, nil),
            ("org.mozilla.firefox", "Reunión semanal | Microsoft Teams — Mozilla Firefox", 1440, 900, "teams"),
            ("com.google.Chrome", "Zoom Meeting - Google Chrome", 1440, 900, "zoom"),
            ("com.microsoft.edgemac", "Reunión de Zoom", 1440, 900, "zoom"),
            ("com.google.Chrome", "Zoom meeting tips - YouTube", 1440, 900, nil),
            ("com.google.Chrome", "Inbox - Gmail", 1440, 900, nil),
            ("com.brave.Browser", "Meet - abc-defg-hij", 1440, 900, "meet"),
            ("com.apple.Notes", "Meet - abc-defg-hij", 1440, 900, nil),
            ("com.tinyspeck.slackmacgap", "Weekly sync | Microsoft Teams", 1440, 900, nil),
        ]
        for (bundle, title, w, h, want) in cases {
            check(classifyWindow(bundle: bundle, title: title, width: w, height: h, browsers: browsers), want, "\(bundle) \"\(title)\" \(Int(w))x\(Int(h))")
        }
        // The ring of the speaker: Teams indigo is Teams only, green is Zoom only, blue is Meet only.
        let names: [(String, String, String?)] = [
            ("teams", "Weekly sync | Microsoft Teams", "Weekly sync"),
            ("teams", "Weekly sync | Microsoft Teams - Google Chrome", "Weekly sync"),
            ("teams", "Reunión semanal | Microsoft Teams — Mozilla Firefox", "Reunión semanal"),
            ("teams", "Microsoft Teams", nil),
            ("teams", "Chat | Microsoft Teams", nil),
            ("teams", "Chat | Pedro | Microsoft Teams", nil),
            ("teams", "Daily Norte", "Daily Norte"),
            ("teams", "  Daily Norte - Microsoft Teams - Google Chrome", "Daily Norte"),
            ("teams", "Microsoft Teams - Google Chrome", nil),
            ("teams", "Microsoft Teams (work or school)", nil),
            ("teams", "Microsoft Teams (work or school) - Microsoft Teams", nil),
            ("teams", "microsoft teams", nil),
            ("meet", "Meet - Planning Q3 - Google Chrome", "Planning Q3"),
            ("meet", "Meet – Planning Q3", "Planning Q3"),
            ("meet", "Meet - abc-defg-hij - Google Chrome", nil),
            ("meet", "Meet – abc-defg-hij", nil),
            ("zoom", "Zoom Meeting", nil),
            ("teams", String(repeating: "a", count: 300) + " | Microsoft Teams", String(repeating: "a", count: meetingNameLimit)),
            ("teams", "Line\nbreak | Microsoft Teams", "Linebreak"),
        ]
        for (layout, title, want) in names {
            check(meetingName(layout: layout, title: title), want, "name of \(title.prefix(40))")
            if let want { check(meetingKey(layout: layout, title: title), want, "key of \(title.prefix(40))") }
        }
        check(meetingKey(layout: "meet", title: "Meet - abc-defg-hij - Google Chrome"), "abc-defg-hij", "a room with no name")
        check(meetingKey(layout: "zoom", title: "Zoom Meeting"), nil, "Zoom does not tell its meetings apart")
        checkFlag(isCallProgram(bundle: "com.microsoft.teams2", browsers: browsers), true, "Teams is a program")
        checkFlag(isCallProgram(bundle: "com.google.Chrome.app.abc", browsers: browsers), false, "a page of Chrome is not")
        let assertions: [(String, String, String, Bool)] = [
            ("com.microsoft.teams2", "Microsoft Teams Call in progress", "PreventUserIdleDisplaySleep", true),
            ("com.microsoft.teams2", "Video Wake Lock", "PreventUserIdleDisplaySleep", false),
            ("com.microsoft.teams", "call in progress", "NoIdleSleepAssertion", true),
            ("us.zoom.xos", "Zoom Video Communication", "NoIdleSleepAssertion", true),
            ("us.zoom.xos", "Describe Activity Type", "PreventUserIdleDisplaySleep", true),
            ("us.zoom.xos", "Describe Activity Type", "PreventUserIdleSystemSleep", false),
            ("Cisco-Systems.Spark", "On a call", "PreventUserIdleDisplaySleep", true),
            ("Cisco-Systems.Spark", "Playing video", "PreventUserIdleDisplaySleep", false),
            ("com.google.Chrome", "call in progress", "PreventUserIdleDisplaySleep", false),
            ("com.spotify.client", "Spotify is playing", "PreventUserIdleSystemSleep", false),
        ]
        for (bundle, name, type, want) in assertions {
            checkFlag(isCallAssertion(bundle: bundle, name: name, type: type), want, "\(bundle) \(name) \(type)")
        }
        check(outermostApp("/Applications/Microsoft Teams.app/Contents/Helpers/Microsoft Teams WebView.app/Contents/MacOS/x"), "/Applications/Microsoft Teams.app", "a helper belongs to its program")
        check(outermostApp("/Applications/zoom.us.app"), "/Applications/zoom.us.app", "an app")
        check(outermostApp("/usr/bin/caffeinate"), nil, "no app")
        let hues: [(String, Int, Int, Int, Bool)] = [
            ("teams", 0x5B, 0x5F, 0xC7, true), ("teams", 0x62, 0x64, 0xA7, true), ("teams", 0x7F, 0x85, 0xF5, true),
            ("teams", 0x1A, 0x73, 0xE8, false), ("teams", 0x20, 0xC0, 0x40, false), ("teams", 0x80, 0x80, 0x80, false), ("teams", 0xC0, 0x30, 0x80, false),
            ("zoom", 0x5B, 0x5F, 0xC7, false), ("zoom", 0x2D, 0xC8, 0x4D, true), ("meet", 0x5B, 0x5F, 0xC7, false), ("meet", 0x1A, 0x73, 0xE8, true),
        ]
        for (layout, r, g, b, want) in hues {
            check(isMark(layout, r, g, b) ? "mark" : nil, want ? "mark" : nil, "\(layout) \(r),\(g),\(b)")
        }
        print(failed == 0 ? "ok" : "\(failed) failed")
        exit(failed == 0 ? 0 : 1)
    }
}
