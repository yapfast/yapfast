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
- (void)reopen:(NSAppleEventDescriptor*)event withReplyEvent:(NSAppleEventDescriptor*)reply;
- (void)listenForReopen:(id)sender;
@end

@implementation YapfastStatusItem
- (void)choose:(NSMenuItem*)sender {
    if (sender.tag == 0) {
        [NSApp activate];
    }
    self.callback(self.context, (int32_t)sender.tag);
}

- (void)reopen:(NSAppleEventDescriptor*)event withReplyEvent:(NSAppleEventDescriptor*)reply {
    (void)event;
    (void)reply;
    self.callback(self.context, 0);
}

- (void)listenForReopen:(id)sender {
    (void)sender;
    // The Dock's Reopen Application event. NSApplication sets its own handler
    // as it finishes launching, after the tray starts, so this is scheduled
    // for the first run-loop turn.
    [[NSAppleEventManager sharedAppleEventManager] setEventHandler:self
                                                       andSelector:@selector(reopen:withReplyEvent:)
                                                     forEventClass:'aevt'
                                                        andEventID:'rapp'];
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
    // The tray starts before the event loop, ahead of launch; see
    // -listenForReopen:.
    [tray performSelector:@selector(listenForReopen:) withObject:nil afterDelay:0];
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
    [NSObject cancelPreviousPerformRequestsWithTarget:tray];
    [[NSAppleEventManager sharedAppleEventManager] removeEventHandlerForEventClass:'aevt' andEventID:'rapp'];
    tray.item.menu = nil;
    [[NSStatusBar systemStatusBar] removeStatusItem:tray.item];
}

@interface YapfastWindowMenu : NSObject
- (void)scheduleWindowMenu:(NSNotification*)notification;
- (void)installWindowMenu:(id)sender;
- (void)closeWindow:(id)sender;
@end

@implementation YapfastWindowMenu
- (void)scheduleWindowMenu:(NSNotification*)notification {
    (void)notification;
    // winit sets the main menu as AppKit posts this notification, so install
    // Close Window on the next turn.
    [self performSelector:@selector(installWindowMenu:) withObject:nil afterDelay:0];
}

- (void)installWindowMenu:(id)sender {
    (void)sender;
    static BOOL installed = NO;
    if (installed) {
        return;
    }
    NSApplication* app = NSApp;
    if (!app) {
        return;
    }
    NSMenu* menubar = app.mainMenu;
    if (!menubar) {
        return;
    }
    installed = YES;
    NSMenu* menu = [[NSMenu alloc] initWithTitle:@"Window"];
    NSMenuItem* item = [[NSMenuItem alloc] initWithTitle:@"Window" action:nil keyEquivalent:@""];
    item.submenu = menu;
    [menubar addItem:item];
    NSMenuItem* close = [[NSMenuItem alloc] initWithTitle:@"Close Window"
                                                   action:@selector(closeWindow:)
                                            keyEquivalent:@"w"];
    close.keyEquivalentModifierMask = NSEventModifierFlagCommand;
    close.target = self;
    [menu insertItem:close atIndex:0];
}

- (void)closeWindow:(id)sender {
    (void)sender;
    NSWindow* window = NSApp.keyWindow;
    if (!window) {
        return;
    }
    // As the red button does: winit's windowShouldClose: sends
    // CloseRequested, which closes to the tray or quits. Yapfast's window
    // has no native close button when it draws its own title bar, where
    // -performClose: does nothing, so ask the delegate directly.
    id<NSWindowDelegate> delegate = window.delegate;
    if ([delegate respondsToSelector:@selector(windowShouldClose:)]) {
        if ([delegate windowShouldClose:window]) {
            [window close];
        }
        return;
    }
    [window performClose:nil];
}
@end

void yapfast_install_window_menu(void) {
    if (![NSThread isMainThread]) {
        return;
    }
    static YapfastWindowMenu* target = nil;
    if (target) {
        return;
    }
    target = [[YapfastWindowMenu alloc] init];
    [[NSNotificationCenter defaultCenter] addObserver:target
                                             selector:@selector(scheduleWindowMenu:)
                                                 name:NSApplicationDidFinishLaunchingNotification
                                               object:nil];
    if (NSApp) {
        [target performSelector:@selector(installWindowMenu:) withObject:nil afterDelay:0];
    }
}
