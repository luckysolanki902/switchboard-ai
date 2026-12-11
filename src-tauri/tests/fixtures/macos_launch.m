#import <AppKit/AppKit.h>

@interface Fixture : NSObject <NSApplicationDelegate>
@property (nonatomic, strong) NSWindow *window;
@end

@implementation Fixture

- (void)applicationDidFinishLaunching:(NSNotification *)notification {
    NSBundle *bundle = NSBundle.mainBundle;
    NSString *directory = [bundle objectForInfoDictionaryKey:@"FixtureEvents"];
    NSProcessInfo *process = NSProcessInfo.processInfo;
    NSMutableDictionary *launch = [@{
        @"pid": @(process.processIdentifier),
        @"arguments": process.arguments,
        @"bundle": bundle.bundleIdentifier
    } mutableCopy];
    for (NSString *key in @[@"CODEX_HOME", @"CODEX_ELECTRON_USER_DATA_PATH", @"CLAUDE_CONFIG_DIR"]) {
        NSString *value = process.environment[key];
        if (value != nil) {
            launch[key] = value;
        }
    }
    NSData *record = [NSJSONSerialization dataWithJSONObject:launch options:0 error:NULL];
    NSString *name = [NSString stringWithFormat:@"%d.json", process.processIdentifier];
    if (![record writeToFile:[directory stringByAppendingPathComponent:name] atomically:YES]) {
        exit(2);
    }

    self.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 360, 180)
        styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
    self.window.title = [NSString stringWithFormat:@"Switchboard launch fixture — %@", name];
    [self.window center];
    [self.window makeKeyAndOrderFront:nil];

    NSString *stop = [directory stringByAppendingPathComponent:
        [NSString stringWithFormat:@"stop-%d", process.processIdentifier]];
    [NSTimer scheduledTimerWithTimeInterval:0.1 repeats:YES block:^(NSTimer *timer) {
        if (![NSFileManager.defaultManager fileExistsAtPath:directory] ||
            [NSFileManager.defaultManager fileExistsAtPath:stop]) {
            [timer invalidate];
            exit(0);
        }
    }];
}

- (void)applicationDidBecomeActive:(NSNotification *)notification {
    NSString *directory = [NSBundle.mainBundle objectForInfoDictionaryKey:@"FixtureEvents"];
    NSString *pid = [NSString stringWithFormat:@"%d", NSProcessInfo.processInfo.processIdentifier];
    [pid writeToFile:[directory stringByAppendingPathComponent:@"frontmost"]
        atomically:YES encoding:NSUTF8StringEncoding error:NULL];
}

@end

int main(void) {
    @autoreleasepool {
        Fixture *delegate = [Fixture new];
        NSApplication *app = NSApplication.sharedApplication;
        app.delegate = delegate;
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        [app run];
    }
    return 0;
}
