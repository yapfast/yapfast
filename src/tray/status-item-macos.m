#import <AppKit/AppKit.h>
#include <stdbool.h>
#include <stdint.h>

typedef void (*YapfastTrayCallback)(const void* context, int32_t action);

@interface YapfastStatusItem : NSObject
@property(nonatomic, strong) NSStatusItem* item;
@property(nonatomic, strong) NSMenuItem* disconnect;
@property(nonatomic) YapfastTrayCallback callback;
@property(nonatomic) const void* context;
- (void)choose:(NSMenuItem*)sender;
@end

@implementation YapfastStatusItem
- (void)choose:(NSMenuItem*)sender {
    if (sender.tag == 0) {
        [NSApp activate];
    }
    self.callback(self.context, (int32_t)sender.tag);
}
@end

void* yapfast_status_item_new(YapfastTrayCallback callback, const void* context) {
    if (![NSThread isMainThread]) {
        return NULL;
    }
    YapfastStatusItem* tray = [[YapfastStatusItem alloc] init];
    tray.item = [[NSStatusBar systemStatusBar] statusItemWithLength:NSVariableStatusItemLength];
    if (!tray.item) {
        return NULL;
    }
    tray.callback = callback;
    tray.context = context;
    tray.item.button.title = @"Yapfast";
    tray.item.button.toolTip = @"Yapfast";
    tray.item.button.imagePosition = NSImageLeft;
    NSMenu* menu = [[NSMenu alloc] init];
    NSArray<NSString*>* titles = @[ @"Open Yapfast", @"Disconnect", @"Check for updates", @"Restart Yapfast", @"Quit" ];
    for (NSUInteger index = 0; index < titles.count; ++index) {
        NSMenuItem* entry = [menu addItemWithTitle:titles[index] action:@selector(choose:) keyEquivalent:@""];
        entry.target = tray;
        entry.tag = (NSInteger)index;
        if (index == 1) {
            entry.hidden = YES;
            tray.disconnect = entry;
        }
    }
    tray.item.menu = menu;
    return (__bridge_retained void*)tray;
}

void yapfast_status_item_set_icon(void* handle, const uint8_t* png, size_t len) {
    YapfastStatusItem* tray = (__bridge YapfastStatusItem*)handle;
    NSImage* image = [[NSImage alloc] initWithData:[NSData dataWithBytes:png length:len]];
    if (image) {
        image.size = NSMakeSize(18, 18);
        if (!tray.item.button.image && [tray.item.button.title isEqualToString:@"Yapfast"]) {
            tray.item.button.title = @"";
        }
        tray.item.button.image = image;
    }
}

void yapfast_status_item_show(void* handle, uint8_t unread, bool call) {
    YapfastStatusItem* tray = (__bridge YapfastStatusItem*)handle;
    tray.disconnect.hidden = !call;
    if (unread == 0) {
        tray.item.button.title = tray.item.button.image ? @"" : @"Yapfast";
    } else {
        tray.item.button.title = unread > 99 ? @"99+" : [NSString stringWithFormat:@"%u", (unsigned int)unread];
    }
}

void yapfast_status_item_drop(void* handle) {
    YapfastStatusItem* tray = (__bridge_transfer YapfastStatusItem*)handle;
    tray.item.menu = nil;
    [[NSStatusBar systemStatusBar] removeStatusItem:tray.item];
}
