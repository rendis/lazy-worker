// A display that exists only in memory, so the app has a screen of its own that is always drawn.
// It uses the private CGVirtualDisplay class (see VirtualDisplay.h).

import AppKit

final class VirtualScreen {
    let display: CGVirtualDisplay

    /// True when this system has the private class at all.
    static var available: Bool { NSClassFromString("CGVirtualDisplay") != nil }

    private init(display: CGVirtualDisplay) { self.display = display }

    /// Makes a display and waits until it is online. The wait gives the main thread back between looks: on a device
    /// with no screen the new display replaces the one macOS keeps in reserve, and this program only sees that after
    /// it answers the window server from its application loop.
    @MainActor
    static func make(width: Int, height: Int, serial: UInt32) async throws -> VirtualScreen? {
        guard VirtualScreen.available else { return nil }
        let main = CGMainDisplayID()
        let descriptor = CGVirtualDisplayDescriptor()
        descriptor.queue = DispatchQueue.main
        descriptor.name = serial % 2 == 1 ? OwnDisplay.name : OwnDisplay.deskName
        descriptor.maxPixelsWide = UInt32(width * 2)
        descriptor.maxPixelsHigh = UInt32(height * 2)
        descriptor.sizeInMillimeters = CGSize(width: Double(width) * 25.4 / 110, height: Double(height) * 25.4 / 110)
        descriptor.productID = OwnDisplay.maker
        descriptor.vendorID = OwnDisplay.maker
        descriptor.serialNum = serial
        guard let display = CGVirtualDisplay(descriptor: descriptor) else { return nil }
        let settings = CGVirtualDisplaySettings()
        settings.hiDPI = 1
        // 120 Hz takes about 9 ms off the time the app needs; the capture runs at 60 frames a second.
        settings.modes = [CGVirtualDisplayMode(width: UInt(width), height: UInt(height), refreshRate: 120)]
        guard display.apply(settings) else { return nil }
        var ready: Bool { CGDisplayIsOnline(display.displayID) != 0 && CGDisplayBounds(display.displayID).width > 0 }
        for _ in 0..<200 where !ready { try await Task.sleep(nanoseconds: 50_000_000) }
        guard ready else { return nil }
        // The display the person sees stays the main one (the one at 0,0); the new one goes to the right of every
        // other display, so two applications shown at once never get the same place.
        var count: UInt32 = 0
        var online = [CGDirectDisplayID](repeating: 0, count: 128)
        guard CGGetOnlineDisplayList(128, &online, &count) == .success, count > 0 else { return nil }
        let others = online.prefix(Int(count)).filter { $0 != display.displayID }
        // Alone, it is already the main one.
        guard let edge = others.map({ CGDisplayBounds($0).maxX }).max() else { return VirtualScreen(display: display) }
        var config: CGDisplayConfigRef?
        guard CGBeginDisplayConfiguration(&config) == .success else { return nil }
        // The one that was main may be gone: the display in reserve leaves when another one comes.
        if (others.contains(main) && CGConfigureDisplayOrigin(config, main, 0, 0) != .success)
            || CGConfigureDisplayOrigin(config, display.displayID, Int32(edge), 0) != .success {
            CGCancelDisplayConfiguration(config)
            return nil
        }
        guard CGCompleteDisplayConfiguration(config, .forSession) == .success else { return nil }
        return VirtualScreen(display: display)
    }

    var bounds: CGRect { CGDisplayBounds(display.displayID) }
}
