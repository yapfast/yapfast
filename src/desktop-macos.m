#import <AppKit/AppKit.h>
#include <CoreGraphics/CoreGraphics.h>
#import <UserNotifications/UserNotifications.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

void yapfast_set_application_icon(const uint8_t* png, size_t len) {
    NSImage* icon = [[NSImage alloc] initWithData:[NSData dataWithBytes:png length:len]];
    if (icon) {
        NSApp.applicationIconImage = icon;
    }
}

bool yapfast_reset_application_icon(void) {
    // Outside Yapfast.app, as under cargo run, there is no bundle icon to show.
    if (![NSBundle.mainBundle.bundleURL.pathExtension isEqualToString:@"app"]) {
        return false;
    }
    NSApp.applicationIconImage = nil;
    return true;
}

bool yapfast_reduced_motion(void) {
    if (NSThread.isMainThread) {
        return NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
    }
    __block bool reduced;
    dispatch_sync(dispatch_get_main_queue(), ^{
      reduced = NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
    });
    return reduced;
}

void yapfast_watch_reduced_motion(void (*changed)(bool)) {
    static id observer;
    NSWorkspace* workspace = NSWorkspace.sharedWorkspace;
    if (!observer) {
        observer =
            [workspace.notificationCenter addObserverForName:NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification
                                                      object:nil
                                                       queue:NSOperationQueue.mainQueue
                                                  usingBlock:^(NSNotification* notification) {
                                                    (void)notification;
                                                    changed(yapfast_reduced_motion());
                                                  }];
    }
    changed(workspace.accessibilityDisplayShouldReduceMotion);
}

void yapfast_watch_for_termination(void (*callback)(void)) {
    static id observer;
    if (!observer) {
        // AppKit posts this after applicationWillTerminate: and before the
        // process exits, for Cmd+Q, the application menu's Quit and a logout.
        observer = [NSNotificationCenter.defaultCenter
            addObserverForName:NSApplicationWillTerminateNotification
                        object:nil
                         queue:nil
                    usingBlock:^(NSNotification* notification) {
                      (void)notification;
                      callback();
                    }];
    }
}

typedef void (*YapfastKeyCallback)(void* context, uint32_t key, bool down, bool mouse);

typedef struct {
    CFMachPortRef port;
    CFRunLoopSourceRef source;
    YapfastKeyCallback callback;
    void* context;
} YapfastKeyTap;

static CGEventFlags modifier_mask(uint32_t key) {
    // The device-specific masks distinguish the left and right modifiers.
    switch (key) {
        case 0x36:
            return 0x10; // Right Command
        case 0x37:
            return 0x08; // Left Command
        case 0x38:
            return 0x02; // Left Shift
        case 0x3a:
            return 0x20; // Left Option
        case 0x3b:
            return 0x01; // Left Control
        case 0x3c:
            return 0x04; // Right Shift
        case 0x3d:
            return 0x40; // Right Option
        case 0x3e:
            return 0x2000; // Right Control
        case 0x39:
            return kCGEventFlagMaskAlphaShift;
        case 0x3f:
            return kCGEventFlagMaskSecondaryFn;
        default:
            return 0;
    }
}

static CGEventRef key_event(CGEventTapProxy proxy, CGEventType type, CGEventRef event, void* context) {
    (void)proxy;
    YapfastKeyTap* tap = context;
    if (type == kCGEventTapDisabledByTimeout || type == kCGEventTapDisabledByUserInput) {
        tap->callback(tap->context, UINT32_MAX, false, false);
        CGEventTapEnable(tap->port, true);
    } else if (type == kCGEventOtherMouseDown || type == kCGEventOtherMouseUp) {
        uint32_t button = (uint32_t)CGEventGetIntegerValueField(event, kCGMouseEventButtonNumber);
        tap->callback(tap->context, button, type == kCGEventOtherMouseDown, true);
    } else {
        uint32_t key = (uint32_t)CGEventGetIntegerValueField(event, kCGKeyboardEventKeycode);
        if (type == kCGEventFlagsChanged) {
            CGEventFlags mask = modifier_mask(key);
            if (mask) {
                tap->callback(tap->context, key, (CGEventGetFlags(event) & mask) != 0, false);
            }
        } else {
            tap->callback(tap->context, key, type == kCGEventKeyDown, false);
        }
    }
    return event;
}

void* yapfast_key_tap_new(YapfastKeyCallback callback, void* context, bool watch_mouse) {
    if (![NSThread isMainThread] || !CGPreflightListenEventAccess()) {
        return NULL;
    }
    YapfastKeyTap* tap = calloc(1, sizeof(*tap));
    if (!tap) {
        return NULL;
    }
    tap->callback = callback;
    tap->context = context;
    CGEventMask mask =
        CGEventMaskBit(kCGEventKeyDown) | CGEventMaskBit(kCGEventKeyUp) | CGEventMaskBit(kCGEventFlagsChanged);
    if (watch_mouse) {
        mask |= CGEventMaskBit(kCGEventOtherMouseDown) | CGEventMaskBit(kCGEventOtherMouseUp);
    }
    tap->port =
        CGEventTapCreate(kCGSessionEventTap, kCGHeadInsertEventTap, kCGEventTapOptionListenOnly, mask, key_event, tap);
    if (!tap->port) {
        free(tap);
        return NULL;
    }
    tap->source = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, tap->port, 0);
    if (!tap->source) {
        CFMachPortInvalidate(tap->port);
        CFRelease(tap->port);
        free(tap);
        return NULL;
    }
    CFRunLoopAddSource(CFRunLoopGetMain(), tap->source, kCFRunLoopCommonModes);
    return tap;
}

void yapfast_key_tap_drop(void* handle) {
    YapfastKeyTap* tap = handle;
    CFMachPortInvalidate(tap->port);
    CFRunLoopRemoveSource(CFRunLoopGetMain(), tap->source, kCFRunLoopCommonModes);
    CFRelease(tap->source);
    CFRelease(tap->port);
    free(tap);
}

void yapfast_request_input_monitoring(void) {
    if (!CGPreflightListenEventAccess()) {
        CGRequestListenEventAccess();
    }
}

static NSURL* login_file(void) {
    return [NSURL
        fileURLWithPath:[NSHomeDirectory()
                            stringByAppendingPathComponent:@"Library/LaunchAgents/io.github.yapfast.Yapfast.plist"]];
}

static NSDictionary* read_login_agent(NSURL* file) {
    NSData* data = [NSData dataWithContentsOfURL:file options:0 error:NULL];
    if (!data) {
        return nil;
    }
    id agent = [NSPropertyListSerialization propertyListWithData:data
                                                         options:NSPropertyListImmutable
                                                          format:NULL
                                                           error:NULL];
    return [agent isKindOfClass:NSDictionary.class] ? agent : nil;
}

int32_t yapfast_login_mode(void) {
    @autoreleasepool {
        NSDictionary* agent = read_login_agent(login_file());
        NSArray* arguments = agent[@"ProgramArguments"];
        if (![arguments isKindOfClass:NSArray.class] || arguments.count == 0) {
            return 0;
        }
        return [arguments containsObject:@"--background"] ? 2 : 1;
    }
}

bool yapfast_login_write(const char* const* arguments, size_t count) {
    @autoreleasepool {
        NSMutableArray<NSString*>* command = [NSMutableArray array];
        NSURL* bundle = NSBundle.mainBundle.bundleURL;
        if ([bundle.pathExtension isEqualToString:@"app"]) {
            [command addObject:@"/usr/bin/open"];
            if (count > 1 && strcmp(arguments[1], "--background") == 0) {
                [command addObject:@"-g"];
            }
            [command addObjectsFromArray:@[ @"-a", bundle.path ]];
            if (count > 1) {
                [command addObject:@"--args"];
            }
        }
        for (size_t index = command.count ? 1 : 0; index < count; ++index) {
            NSString* argument = [NSString stringWithUTF8String:arguments[index]];
            if (!argument) {
                return false;
            }
            [command addObject:argument];
        }
        NSDictionary* agent =
            @{@"Label" : @"io.github.yapfast.Yapfast",
              @"ProgramArguments" : command,
              @"RunAtLoad" : @YES};
        NSURL* file = login_file();
        if ([agent isEqual:read_login_agent(file)]) {
            return true;
        }
        if (![NSFileManager.defaultManager createDirectoryAtURL:[file URLByDeletingLastPathComponent]
                                    withIntermediateDirectories:YES
                                                     attributes:nil
                                                          error:NULL]) {
            return false;
        }
        return [agent writeToURL:file error:NULL];
    }
}

bool yapfast_login_remove(void) {
    @autoreleasepool {
        NSError* error;
        return [NSFileManager.defaultManager removeItemAtURL:login_file() error:&error] ||
               ([error.domain isEqualToString:NSCocoaErrorDomain] &&
                (error.code == NSFileNoSuchFileError || error.code == NSFileReadNoSuchFileError));
    }
}

typedef void (*YapfastStringCallback)(const char* value);

@interface YapfastNotificationDelegate : NSObject <UNUserNotificationCenterDelegate>
@property(nonatomic, copy) NSString* profile;
@property(nonatomic) YapfastStringCallback opened;
@end

@implementation YapfastNotificationDelegate
- (void)userNotificationCenter:(UNUserNotificationCenter*)center
       willPresentNotification:(UNNotification*)notification
         withCompletionHandler:(void (^)(UNNotificationPresentationOptions))completion {
    (void)center;
    (void)notification;
    // Yapfast already checks its window focus before sending desktop alerts.
    completion(UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionList);
}

- (void)userNotificationCenter:(UNUserNotificationCenter*)center
    didReceiveNotificationResponse:(UNNotificationResponse*)response
             withCompletionHandler:(void (^)(void))completion {
    (void)center;
    if ([response.actionIdentifier isEqualToString:UNNotificationDefaultActionIdentifier]) {
        NSDictionary* info = response.notification.request.content.userInfo;
        NSString* room = info[@"room"];
        if ([info[@"profile"] isEqual:self.profile] && [room isKindOfClass:NSString.class]) {
            const char* value = room.UTF8String;
            if (value) {
                self.opened(value);
            }
        }
    }
    completion();
}
@end

static YapfastNotificationDelegate* notifications;

bool yapfast_notifications_start(const char* profile, YapfastStringCallback opened) {
    // UserNotifications expects an application bundle, including in the
    // test package. A bare Cargo binary can still use the sound and tray.
    if (![NSBundle.mainBundle.bundleURL.pathExtension isEqualToString:@"app"]) {
        return false;
    }
    notifications = [[YapfastNotificationDelegate alloc] init];
    notifications.profile = [NSString stringWithUTF8String:profile];
    if (!notifications.profile) {
        return false;
    }
    notifications.opened = opened;
    UNUserNotificationCenter.currentNotificationCenter.delegate = notifications;
    return true;
}

static void deliver_notification(UNUserNotificationCenter* center, UNNotificationRequest* request) {
    [center addNotificationRequest:request
             withCompletionHandler:^(NSError* error) {
               if (error) {
                   NSLog(@"Yapfast could not show a notification: %@", error.localizedDescription);
               }
             }];
}

void yapfast_notification_show(const char* title, const char* body, const char* room) {
    UNMutableNotificationContent* content = [[UNMutableNotificationContent alloc] init];
    content.title = [NSString stringWithUTF8String:title];
    content.body = [NSString stringWithUTF8String:body];
    content.userInfo = @{@"profile" : notifications.profile, @"room" : [NSString stringWithUTF8String:room]};
    // Yapfast plays its own message sounds and rings calls itself.
    UNNotificationRequest* request = [UNNotificationRequest requestWithIdentifier:NSUUID.UUID.UUIDString
                                                                          content:content
                                                                          trigger:nil];
    UNUserNotificationCenter* center = UNUserNotificationCenter.currentNotificationCenter;
    [center getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings* settings) {
      switch (settings.authorizationStatus) {
          case UNAuthorizationStatusAuthorized:
          case UNAuthorizationStatusProvisional:
              deliver_notification(center, request);
              break;
          case UNAuthorizationStatusNotDetermined: {
              dispatch_async(dispatch_get_main_queue(), ^{
                static UNNotificationRequest* pending;
                bool asking = pending != nil;
                // Keep the latest alert while the system permission prompt is open.
                pending = request;
                if (!asking) {
                    [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert
                                          completionHandler:^(BOOL granted, NSError* error) {
                                            if (error) {
                                                NSLog(@"Yapfast could not request notification permission: %@",
                                                      error.localizedDescription);
                                            }
                                            dispatch_async(dispatch_get_main_queue(), ^{
                                              if (granted) {
                                                  deliver_notification(center, pending);
                                              }
                                              pending = nil;
                                            });
                                          }];
                }
              });
              break;
          }
          default:
              break;
      }
    }];
}

@interface YapfastURLHandler : NSObject
@property(nonatomic) YapfastStringCallback callback;
- (void)openURL:(NSAppleEventDescriptor*)event withReplyEvent:(NSAppleEventDescriptor*)reply;
@end

@implementation YapfastURLHandler
- (void)openURL:(NSAppleEventDescriptor*)event withReplyEvent:(NSAppleEventDescriptor*)reply {
    (void)reply;
    NSString* url = [event paramDescriptorForKeyword:'----'].stringValue;
    const char* link = url.UTF8String;
    if (link) {
        self.callback(link);
    }
}
@end

void yapfast_listen_for_urls(YapfastStringCallback callback) {
    static YapfastURLHandler* handler;
    if (!handler) {
        handler = [[YapfastURLHandler alloc] init];
        handler.callback = callback;
        [NSAppleEventManager.sharedAppleEventManager setEventHandler:handler
                                                         andSelector:@selector(openURL:withReplyEvent:)
                                                       forEventClass:'GURL'
                                                          andEventID:'GURL'];
    }
}

static NSURL* discord_url(void) {
    return [NSURL URLWithString:@"discord://-/"];
}

static bool is_yapfast(NSURL* application) {
    return application &&
           [[NSBundle bundleWithURL:application].bundleIdentifier isEqualToString:NSBundle.mainBundle.bundleIdentifier];
}

bool yapfast_supports_discord_links(void) {
    return [NSBundle.mainBundle.bundleURL.pathExtension isEqualToString:@"app"] &&
           [NSBundle.mainBundle objectForInfoDictionaryKey:@"CFBundleURLTypes"] != nil;
}

bool yapfast_discord_links_enabled(void) {
    return is_yapfast([NSWorkspace.sharedWorkspace URLForApplicationToOpenURL:discord_url()]);
}

void yapfast_set_discord_links(bool enabled, YapfastStringCallback completion) {
    static bool changing;
    if (changing) {
        return;
    }
    NSWorkspace* workspace = NSWorkspace.sharedWorkspace;
    NSUserDefaults* defaults = NSUserDefaults.standardUserDefaults;
    NSString* key = @"PreviousDiscordLinkHandler";
    NSURL* current = [workspace URLForApplicationToOpenURL:discord_url()];
    if (enabled == is_yapfast(current)) {
        completion(NULL);
        return;
    }

    NSURL* target = NSBundle.mainBundle.bundleURL;
    NSString* previous = current ? [NSBundle bundleWithURL:current].bundleIdentifier : nil;
    if (!enabled) {
        target = nil;
        NSString* saved = [defaults stringForKey:key];
        for (NSURL* candidate in [workspace URLsForApplicationsToOpenURL:discord_url()]) {
            if (is_yapfast(candidate)) {
                continue;
            }
            if (saved && [[NSBundle bundleWithURL:candidate].bundleIdentifier isEqualToString:saved]) {
                target = candidate;
                break;
            }
            if (!target) {
                target = candidate;
            }
        }
        if (!target) {
            completion("No other installed app can open Discord links");
            return;
        }
    }

    changing = true;
    [workspace setDefaultApplicationAtURL:target
                     toOpenURLsWithScheme:@"discord"
                        completionHandler:^(NSError* error) {
                          dispatch_async(dispatch_get_main_queue(), ^{
                            changing = false;
                            if (!error) {
                                if (enabled && previous) {
                                    [defaults setObject:previous forKey:key];
                                } else {
                                    [defaults removeObjectForKey:key];
                                }
                            }
                            completion(error.localizedDescription.UTF8String);
                          });
                        }];
}
