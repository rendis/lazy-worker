// The private virtual display of Core Graphics, as other projects declare it (DeskPad, BetterDisplay, Chromium's tests).
// Apple does not document it: `mirror` looks the class up at run time and reports "unsupported" when it is missing.
#import <Cocoa/Cocoa.h>

@class CGVirtualDisplay;

@interface CGVirtualDisplayMode : NSObject
- (instancetype)initWithWidth:(NSUInteger)width height:(NSUInteger)height refreshRate:(CGFloat)refreshRate;
@end

@interface CGVirtualDisplaySettings : NSObject
@property(retain, nonatomic) NSArray<CGVirtualDisplayMode *> *modes;
@property(nonatomic) unsigned int hiDPI;
@end

@interface CGVirtualDisplayDescriptor : NSObject
@property(retain, nonatomic) dispatch_queue_t queue;
@property(retain, nonatomic) NSString *name;
@property(nonatomic) unsigned int maxPixelsHigh;
@property(nonatomic) unsigned int maxPixelsWide;
@property(nonatomic) CGSize sizeInMillimeters;
@property(nonatomic) unsigned int serialNum;
@property(nonatomic) unsigned int productID;
@property(nonatomic) unsigned int vendorID;
@end

@interface CGVirtualDisplay : NSObject
@property(readonly, nonatomic) CGDirectDisplayID displayID;
- (instancetype)initWithDescriptor:(CGVirtualDisplayDescriptor *)descriptor;
- (BOOL)applySettings:(CGVirtualDisplaySettings *)settings;
@end

#include "DisplaySlots.h"

static inline int LWMirrorPairOnline(uint32_t primary, uint32_t desk) {
    CGDirectDisplayID ids[128];
    uint32_t count = 0;
    if (CGGetOnlineDisplayList(128, ids, &count) != kCGErrorSuccess || count >= 128) return -1;
    for (uint32_t i = 0; i < count; ++i) {
        if (CGDisplayVendorNumber(ids[i]) != 0x4c57 || CGDisplayModelNumber(ids[i]) != 0x4c57) continue;
        uint32_t serial = CGDisplaySerialNumber(ids[i]);
        if (serial == primary || serial == desk) return 1;
    }
    return 0;
}

static inline LWMirrorPair LWReserveHostDisplays(const char *directory) {
    return LWReserveMirrorPair(directory, LWMirrorPairOnline);
}
