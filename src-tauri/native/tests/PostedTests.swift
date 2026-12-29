import Foundation

// Run: sh scripts/test-posted.sh (also included in npm run test:macos).
@main struct PostedTests {
    static var failed = 0

    static func check(_ ok: Bool, _ what: String) {
        if !ok {
            failed += 1
            print("FAIL \(what)")
        }
    }

    static func main() {
        let args = CommandLine.arguments
        if args.count == 3, args[1] == "--mark" {
            let token = Posted.open(args[2])
            Posted.mark(token: token)
            Posted.close(token)
            exit(token == nil ? 1 : 0)
        }

        // 1. Pure local-input rules.
        check(!Posted.isLocalInput(idle: 0.05, within: 0.5, remoteAge: 45.0, postedAge: 0.06),
              "Keep Active jiggle after 45s idle must not count as local input")
        check(Posted.isLocalInput(idle: 0.05, within: 0.5, remoteAge: 45.0, postedAge: 45.0),
              "real local input after 45s idle must yield")
        check(Posted.isLocalInput(idle: 0.02, within: 0.5, remoteAge: 45.2, postedAge: 0.20),
              "real local input after the margin past a jiggle must yield")
        check(!Posted.isLocalInput(idle: 0.05, within: 0.5, remoteAge: 0.06, postedAge: .infinity),
              "viewer's own input must not yield even before any Posted mark")
        check(!Posted.isLocalInput(idle: 0.60, within: 0.5, remoteAge: 45.0, postedAge: 45.0),
              "stale input outside the window must not yield")
        check(Posted.isLocalInput(idle: 0.05, within: 0.5, remoteAge: 10.0, postedAge: .infinity),
              "local input with no Posted mark must yield")

        // 2. Configurable idle auto-close rules (`0` = never, the default).
        let minute: UInt64 = 60 * 1_000_000_000
        let t0: UInt64 = 100 * minute
        check(Posted.idleClose(minutes: 0, shown: false, hiddenSinceNs: t0, lastActiveNs: t0, now: t0 + 24 * 60 * minute) == nil,
              "default Never (0) must never close when minimized")
        check(Posted.idleClose(minutes: 0, shown: true, hiddenSinceNs: 0, lastActiveNs: t0, now: t0 + 24 * 60 * minute) == nil,
              "default Never (0) must never close when idle")
        check(Posted.idleClose(minutes: 10, shown: false, hiddenSinceNs: t0, lastActiveNs: t0, now: t0 + 9 * minute) == nil,
              "minimized shorter than configured 10m must stay open")
        check(Posted.idleClose(minutes: 10, shown: false, hiddenSinceNs: t0, lastActiveNs: t0, now: t0 + 10 * minute) == .hidden,
              "minimized for configured 10m must close as hidden")
        check(Posted.idleClose(minutes: 30, shown: true, hiddenSinceNs: 0, lastActiveNs: t0, now: t0 + 29 * minute) == nil,
              "visible idle shorter than configured 30m must stay open")
        check(Posted.idleClose(minutes: 30, shown: true, hiddenSinceNs: 0, lastActiveNs: t0, now: t0 + 30 * minute) == .idle,
              "visible idle for configured 30m must close as idle")
        check(Posted.idleClose(minutes: 60, shown: true, hiddenSinceNs: 0, lastActiveNs: t0 + 50 * minute, now: t0 + 60 * minute) == nil,
              "recent activity resets configured 1h idle timer")
        check(Posted.idleClose(minutes: 10, shown: true, hiddenSinceNs: 0, lastActiveNs: t0 + 1, now: t0) == nil,
              "lastActiveNs newer than now must clamp instead of wrapping UInt64")
        check(Posted.idleClose(minutes: 10, shown: false, hiddenSinceNs: t0 + 1, lastActiveNs: t0, now: t0) == nil,
              "hiddenSinceNs newer than now must clamp instead of wrapping UInt64")

        // 3. Cross-process macOS notifyd state sharing (models activity-helper -> app-mirror-helper).
        let channel = "lazy-worker.app-mirror.posted.test.\(getuid()).\(getpid())"
        let reader = Posted.open(channel)
        defer { Posted.close(reader) }
        check(reader != nil, "reader opened test notify channel")
        check(Posted.age(token: reader) == .infinity, "fresh channel reports infinite age before any mark")

        let child = Process()
        child.executableURL = URL(fileURLWithPath: args[0])
        child.arguments = ["--mark", channel]
        do {
            try child.run()
            child.waitUntilExit()
        } catch {
            check(false, "spawn child marker process: \(error)")
        }
        check(child.terminationStatus == 0, "child marker exited cleanly")

        let age = Posted.age(token: reader)
        check(age >= 0 && age < 1.0, "reader observes fresh cross-process mark (got \(age)s)")
        check(!Posted.isLocalInput(idle: 0.02, within: 0.5, remoteAge: 45.0, postedAge: age),
              "fresh cross-process mark suppresses false local-input pause")

        var never = ViewerWatch()
        check(!(0..<1_000).contains { _ in never.gone(heard: false) }, "a viewer that never sent a pulse is not judged")
        var viewer = ViewerWatch()
        _ = viewer.gone(heard: true)
        check(!(1..<ViewerWatch.limit).contains { _ in viewer.gone(heard: false) }, "a viewer that is quiet for less than the limit stays")
        check(!viewer.gone(heard: true), "one pulse starts the count again")
        check(!(1..<ViewerWatch.limit).contains { _ in viewer.gone(heard: false) }, "and the whole limit is left after it")
        check(viewer.gone(heard: false), "a viewer that is quiet for the whole limit is gone")

        print(failed == 0 ? "ok" : "\(failed) failed")
        exit(failed == 0 ? 0 : 1)
    }
}
