// A display that exists only in memory, so the app has a screen of its own that is always drawn.
// It uses the private CGVirtualDisplay class (see VirtualDisplay.h).

import AppKit

final class VirtualScreen {
    let display: CGVirtualDisplay

    /// True when this system has the private class at all.
    static var available: Bool { NSClassFromString("CGVirtualDisplay") != nil }

    init?(width: Int, height: Int, serial: UInt32) {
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
        self.display = display
        for _ in 0..<40 where CGDisplayIsOnline(display.displayID) == 0 || CGDisplayBounds(display.displayID).width == 0 { usleep(50_000) }
        guard CGDisplayIsOnline(display.displayID) != 0, CGDisplayBounds(display.displayID).width > 0 else { return nil }
        // The display the person sees stays the main one (the one at 0,0); the new one goes to the right of every
        // other display, so two applications shown at once never get the same place.
        var count: UInt32 = 0
        var online = [CGDirectDisplayID](repeating: 0, count: 128)
        guard CGGetOnlineDisplayList(128, &online, &count) == .success, count > 0 else { return nil }
        let edge = online.prefix(Int(count)).filter { $0 != display.displayID }.map { CGDisplayBounds($0).maxX }.max() ?? 0
        var config: CGDisplayConfigRef?
        guard CGBeginDisplayConfiguration(&config) == .success else { return nil }
        if (main != 0 && main != display.displayID && CGConfigureDisplayOrigin(config, main, 0, 0) != .success)
            || CGConfigureDisplayOrigin(config, display.displayID, Int32(edge), 0) != .success {
            CGCancelDisplayConfiguration(config)
            return nil
        }
        guard CGCompleteDisplayConfiguration(config, .forSession) == .success else { return nil }
    }

    var bounds: CGRect { CGDisplayBounds(display.displayID) }
}
