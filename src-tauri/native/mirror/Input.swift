// The input that the viewer sends, applied as real events (the pointer and keys of this device), and the
// Accessibility calls that find and size the app's window.

import AppKit
import ApplicationServices

@_silgen_name("_AXUIElementGetWindow")
func axWindowID(_ element: AXUIElement, _ id: UnsafeMutablePointer<CGWindowID>) -> AXError

func attribute(_ element: AXUIElement, _ name: String) -> AnyObject? {
    var value: AnyObject?
    return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
}

@available(macOS 12.3, *)
extension HostSession {
    /// The window as Accessibility names it, found by its window id, else by its place and size.
    func axWindow() -> AXUIElement? {
        if let element { return element }
        guard let frame = bounds() else { return nil }
        let candidates = attribute(AXUIElementCreateApplication(pid), kAXWindowsAttribute) as? [AXUIElement] ?? []
        for candidate in candidates {
            var id: CGWindowID = 0
            if axWindowID(candidate, &id) == .success, id == shownID {
                element = candidate
                return candidate
            }
        }
        for candidate in candidates {
            var point = CGPoint.zero, size = CGSize.zero
            guard let place = attribute(candidate, kAXPositionAttribute), let extent = attribute(candidate, kAXSizeAttribute) else { continue }
            AXValueGetValue(place as! AXValue, .cgPoint, &point)
            AXValueGetValue(extent as! AXValue, .cgSize, &size)
            if abs(point.x - frame.minX) < 2, abs(point.y - frame.minY) < 2, abs(size.width - frame.width) < 2, abs(size.height - frame.height) < 2 {
                element = candidate
                return candidate
            }
        }
        return nil
    }

    /// Takes the window out of full screen and waits until it has a steady place again.
    /// A window that is changing has no bounds for a moment, and a press would go to its corner.
    func leaveFullScreen() {
        guard let element = axWindow() else { return }
        guard attribute(element, "AXFullScreen") as? Bool == true else { return }
        wasFullScreen = true
        note("the window is in full screen, taking it out")
        AXUIElementSetAttributeValue(element, "AXFullScreen" as CFString, kCFBooleanFalse)
        var steady = 0, before = CGRect.null
        for _ in 0..<60 where steady < 4 {
            usleep(250_000)
            let now = bounds() ?? .null
            let out = attribute(element, "AXFullScreen") as? Bool == false
            steady = out && !now.isNull && now == before ? steady + 1 : 0
            before = now
        }
        if steady >= 4 { windowed = before }
        note(steady >= 4 ? "out of full screen, \(Int(before.width))x\(Int(before.height))" : "still in full screen")
    }

    /// Size and full screen of the window, as the viewer asks.
    func control(_ message: [String: Any]) {
        guard !inPlace else { return }
        guard let element = axWindow() else { note("Accessibility does not show the window"); return }
        if attribute(element, kAXMinimizedAttribute) as? Bool == true {
            wasMinimized = true
            AXUIElementSetAttributeValue(element, kAXMinimizedAttribute as CFString, kCFBooleanFalse)
        }
        if var full = message["full"] as? Bool {
            // On a display of its own the window already fills the screen. In full screen a press lands
            // 30 points low (the window is taller than the bounds the system reports), so it stays windowed there.
            if ownScreen != nil { full = false }
            AXUIElementSetAttributeValue(element, "AXFullScreen" as CFString, full ? kCFBooleanTrue : kCFBooleanFalse)
        }
        // Once the window has its place on its own display it keeps it: the mirror only scales the picture.
        guard fixed == nil else { return }
        if let x = number(message["x"]), let y = number(message["y"]) {
            var point = CGPoint(x: x, y: y)
            if let value = AXValueCreate(.cgPoint, &point) { AXUIElementSetAttributeValue(element, kAXPositionAttribute as CFString, value) }
        }
        if let width = number(message["w"]), let height = number(message["h"]), width > 0, height > 0 {
            var size = CGSize(width: width, height: height)
            if let value = AXValueCreate(.cgSize, &size) { AXUIElementSetAttributeValue(element, kAXSizeAttribute as CFString, value) }
        }
    }

    /// Tells the window under the pointer which window it is, as the system does for a real pointer.
    func address(_ event: CGEvent, to target: Spot) {
        let id = Int64(target.id)
        event.setIntegerValueField(.mouseEventWindowUnderMousePointer, value: id)
        event.setIntegerValueField(.mouseEventWindowUnderMousePointerThatCanHandleThisEvent, value: id)
    }

    /// Whether the shared app is in front now. Accessibility answers for this instant; the workspace's own value is
    /// only as new as the last turn of the main run loop.
    func inFront() -> Bool {
        var focused: CFTypeRef?
        if AXUIElementCopyAttributeValue(AXUIElementCreateSystemWide(), kAXFocusedApplicationAttribute as CFString, &focused) == .success,
           let focused, CFGetTypeID(focused) == AXUIElementGetTypeID() {
            var owner: pid_t = 0
            if AXUIElementGetPid(focused as! AXUIElement, &owner) == .success { return owner == pid }
        }
        return NSWorkspace.shared.frontmostApplication?.processIdentifier == pid
    }

    /// Real keys go to the app in front, and a right click does not bring an app to the front. A helper in the
    /// background may not activate another app, so Accessibility puts it in front. Answers whether it is in front.
    /// A try that failed is not repeated at once: every message waits its turn here, so a wait on each one while
    /// something else holds the front would put the pointer seconds behind.
    @discardableResult
    func bringToFront() -> Bool {
        if inFront() { return true }
        guard nowNs() &- lastFrontFailNs > 2_000_000_000 else { return false }
        if inPlace, let appURL {
            // Without Accessibility the system brings it to the front, as a click on its Dock icon does.
            let opening = NSWorkspace.OpenConfiguration()
            opening.activates = true
            NSWorkspace.shared.openApplication(at: appURL, configuration: opening, completionHandler: nil)
        } else {
            AXUIElementSetAttributeValue(AXUIElementCreateApplication(pid), kAXFrontmostAttribute as CFString, kCFBooleanTrue)
        }
        var waited = 0
        while !inFront(), waited < 150 { usleep(10_000); waited += 1 }
        if inFront() { return true }
        lastFrontFailNs = nowNs()
        return false
    }

    /// Keys go to the window of the application that has the keyboard. When that is a window on another display
    /// (the person there used it last), the window in the mirror takes the keyboard, so nothing is typed into a
    /// window that the mirror does not show. A dialog or a second window on the mirror's own display keeps it.
    /// Looked at once a second at most.
    func focusShown() {
        let now = nowNs()
        guard now &- lastRaiseNs > 1_000_000_000, let ownScreen, let element = axWindow() else { return }
        lastRaiseNs = now
        guard let focused = attribute(AXUIElementCreateApplication(pid), kAXFocusedWindowAttribute),
              CFGetTypeID(focused) == AXUIElementGetTypeID(), !CFEqual(focused, element),
              let place = attribute(focused as! AXUIElement, kAXPositionAttribute), let extent = attribute(focused as! AXUIElement, kAXSizeAttribute)
        else { return }
        var point = CGPoint.zero, size = CGSize.zero
        AXValueGetValue(place as! AXValue, .cgPoint, &point)
        AXValueGetValue(extent as! AXValue, .cgSize, &size)
        guard !CGRect(origin: point, size: size).intersects(ownScreen) else { return }
        AXUIElementPerformAction(element, kAXRaiseAction as CFString)
        AXUIElementSetAttributeValue(element, kAXMainAttribute as CFString, kCFBooleanTrue)
        note("the window in the mirror took the keyboard from another window of the application")
    }

    /// The mirror ends: every key and button that is still down comes up. It waits for nothing, so it runs from
    /// any thread whatever the input queue is doing.
    func letGo() {
        heldLock.lock()
        let (keys, buttons) = (heldKeys, heldButtons)
        heldKeys = []
        heldButtons = []
        heldLock.unlock()
        for key in keys {
            CGEvent(keyboardEventSource: source, virtualKey: CGKeyCode(key), keyDown: false)?.post(tap: .cghidEventTap)
        }
        if let here = CGEvent(source: nil)?.location {
            for button in buttons {
                let kind: CGEventType = [.leftMouseUp, .rightMouseUp, .otherMouseUp][button]
                CGEvent(mouseEventSource: source, mouseType: kind, mouseCursorPosition: here, mouseButton: [.left, .right, .center][button])?.post(tap: .cghidEventTap)
            }
        }
        note("ending: \(keys.count) keys and \(buttons.count) buttons let go")
    }

    /// The mirror ends: the window goes back to the place, the size and the state the person there left it in.
    func restore() {
        guard let original, let element else { return }
        fixed = nil
        // A window that was in full screen first gets the frame it had as a window, so leaving full screen later
        // gives the person there the window they had.
        let frame = wasFullScreen ? windowed : original
        if let frame {
            var (point, size) = (frame.origin, frame.size)
            if let value = AXValueCreate(.cgSize, &size) { AXUIElementSetAttributeValue(element, kAXSizeAttribute as CFString, value) }
            if let value = AXValueCreate(.cgPoint, &point) { AXUIElementSetAttributeValue(element, kAXPositionAttribute as CFString, value) }
        }
        if wasFullScreen { AXUIElementSetAttributeValue(element, "AXFullScreen" as CFString, kCFBooleanTrue) }
        if wasMinimized { AXUIElementSetAttributeValue(element, kAXMinimizedAttribute as CFString, kCFBooleanTrue) }
        note("the window went back to \(Int(original.minX)),\(Int(original.minY)) \(Int(original.width))x\(Int(original.height))\(wasFullScreen ? ", full screen" : "")\(wasMinimized ? ", minimized" : "")")
    }

    /// What the viewer says it reads. It may come before the picture is ready, when no other message counts yet.
    func greet(_ message: [String: Any]) {
        guard message["t"] as? String == "hello", message["badge"] as? Bool == true else { return }
        scanQueue.async {
            self.readsBadge = true
            self.badge()
        }
    }

    func input(_ body: Data) {
        guard let message = try? JSONSerialization.jsonObject(with: body) as? [String: Any],
              let type = message["t"] as? String
        else { return }
        let flags = CGEventFlags(rawValue: (message["f"] as? UInt64) ?? 0)
        var point = CGPoint.zero
        // A pointer message is posted only at a place inside the picture: one without a place would land at the
        // corner of the main display.
        var placed = false
        var target = Spot(pid: pid, id: shownID, frame: bounds() ?? .zero)
        if let x = number(message["x"], within: 10), let y = number(message["y"], within: 10) {
            // No bounds while the window changes: a pointer event would land on its corner, so it is dropped.
            guard target.frame.width > 1 else { return }
            let frame = target.frame
            // A position outside the picture (a drag past its edge) stays at the edge, never on another display.
            point = CGPoint(x: frame.minX + min(max(x, 0), 1) * frame.width, y: frame.minY + min(max(y, 0), 1) * frame.height)
            target = self.target(at: point)
            placed = true
        }
        // A press and a key need the app in front. A pointer that only moves or drags does not, and never waits.
        let pressed = message["d"] as? Bool ?? true
        if (type == "key" && pressed) || (type == "mouse" && message["k"] as? String == "down") { bringToFront() }
        if type == "key", pressed { focusShown() }
        switch type {
        case "window": control(message)
        case "hello": greet(message)
        case "shown":
            let on = message["on"] as? Bool ?? true
            frames.async {
                self.shown = on
                // The picture starts again from a whole frame.
                if on, let last = self.last {
                    self.needKey = true
                    self.encode(last, at: self.lastTime, again: true)
                }
            }
        case "quality": frames.async { self.quality(message["level"] as? String ?? "sharp") }
        case "mouse":
            guard placed else { return }
            let button = min(max(message["b"] as? Int ?? 0, 0), 2)
            let kinds: [String: [CGEventType]] = [
                "down": [.leftMouseDown, .rightMouseDown, .otherMouseDown],
                "up": [.leftMouseUp, .rightMouseUp, .otherMouseUp],
                "drag": [.leftMouseDragged, .rightMouseDragged, .otherMouseDragged],
                "move": [.mouseMoved, .mouseMoved, .mouseMoved],
            ]
            let name = message["k"] as? String ?? ""
            // A drag of the app's top bar went to the viewer: the rest of that press is not for the app.
            if name == "down" { handed = false }
            if handed, button == 0, name == "drag" || name == "up" { return }
            guard let kind = kinds[name]?[button],
                  let event = CGEvent(mouseEventSource: source, mouseType: kind, mouseCursorPosition: point, mouseButton: [.left, .right, .center][button])
            else { return }
            // Messages that the network held back arrive together; an app drops a press and a release that come
            // in the same instant, so button events keep a least distance.
            if name == "down" || name == "up" {
                let since = nowNs() &- lastButtonNs
                if since < 12_000_000 { usleep(UInt32((12_000_000 - since) / 1000)) }
                lastButtonNs = nowNs()
            }
            heldLock.lock()
            if name == "down" { heldButtons.insert(button) } else if name == "up" { heldButtons.remove(button) }
            heldLock.unlock()
            event.setIntegerValueField(.mouseEventClickState, value: Int64(min(max(message["n"] as? Int ?? (name == "move" ? 0 : 1), 0), 10)))
            event.setDoubleValueField(.mouseEventPressure, value: name == "down" || name == "drag" ? 1 : 0)
            event.flags = flags
            address(event, to: target)
            event.post(tap: .cghidEventTap)
        case "scroll":
            guard placed else { return }
            let precise = message["p"] as? Bool ?? true
            let dy = Int32(max(-100_000, min(100_000, (number(message["dy"]) ?? 0).rounded())))
            let dx = Int32(max(-100_000, min(100_000, (number(message["dx"]) ?? 0).rounded())))
            guard let event = CGEvent(
                scrollWheelEvent2Source: source, units: precise ? .pixel : .line, wheelCount: 2, wheel1: dy, wheel2: dx, wheel3: 0)
            else { return }
            if let phase = message["ph"] as? Int { event.setIntegerValueField(.scrollWheelEventScrollPhase, value: Int64(phase)) }
            if let phase = message["mp"] as? Int { event.setIntegerValueField(.scrollWheelEventMomentumPhase, value: Int64(phase)) }
            event.location = point
            event.flags = flags
            address(event, to: target)
            event.post(tap: .cghidEventTap)
        case "key":
            guard let code = message["c"] as? Int, let key = UInt16(exactly: code) else { return }
            if pressed {
                // A real key goes to whichever app is in front, so one that would reach another app is dropped.
                guard inFront() else { return }
                heldLock.lock(); heldKeys.insert(key); heldLock.unlock()
            } else {
                // A key that went down always comes up, wherever the front is now: a lost release leaves it held.
                heldLock.lock(); let held = heldKeys.remove(key) != nil; heldLock.unlock()
                guard held else { return }
            }
            guard let event = CGEvent(keyboardEventSource: source, virtualKey: CGKeyCode(key), keyDown: pressed) else { return }
            event.flags = flags
            event.post(tap: .cghidEventTap)
        default: break
        }
    }
}
