# AppKit overlay experiment

From the repository root, run `swift docs/design/whiteboard/native/main.swift` in a graphical macOS login. The check briefly opens its own windows and exits. It uses Window Server hit testing and registers a temporary Control–Option–Command–B shortcut. It does not record the screen, post system mouse events, or require Accessibility.

For a hands-on trial, append `--interactive`. Drag to draw on the screen. Press the shortcut to toggle cursor mode and click the underlying counter. Drag the toolbar by its title bar. Board opens a separate resizable white canvas, and Expand switches between the usable display bounds and its prior frame. Click Quit to close every window.

On Apple silicon, macOS 26.6.2, the operating system identified the ink window at an unmarked point in draw mode, the underlying test window at that same point in cursor mode, then the ink window again. The board won hit testing while visible, expanded and restored to the measured frame, and parked to reveal the underlying target. The shortcut registered and two app-local Carbon shortcut events exercised the installed handler. The transparent surface uses a 1% black fill to provide a continuous hit region.

The automatic check measures the OS mouse-down target. Physical key delivery, drag and scroll in another process, toolbar dragging, full-screen Spaces, multiple monitors, screen sharing and Monterey still require hands-on checks. Expanded board bounds exclude the Dock and menu bar. This experiment does not test production drawing, persistence, privacy on lock or Tauri integration.

See Apple’s [mouse event transparency property](https://developer.apple.com/documentation/appkit/nswindow/ignoresmouseevents) and the installed AppKit SDK’s documentation for `+[NSWindow windowNumberAtPoint:belowWindowWithWindowNumber:]`.
