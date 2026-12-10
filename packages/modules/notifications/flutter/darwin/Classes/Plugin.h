#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

#if TARGET_OS_IPHONE
#import <Flutter/Flutter.h>
#else
#import <FlutterMacOS/FlutterMacOS.h>
#endif

NS_ASSUME_NONNULL_BEGIN

/**
 * Darwin (iOS & macOS) Flutter notifications plugin bridging
 * `io.github.nativeview.notifications/host` (methods) and `io.github.nativeview.notifications/events`
 * (push events) directly to `NativeViewNotificationsAppleCore` (`nv_notifications_apple_*`).
 * Spec structs cross the channels as their generated wire encoding.
 */
@interface NvNotificationsFlutterPlugin : NSObject <FlutterPlugin>

+ (NSString *)channelName;
+ (NSString *)eventsChannelName;
+ (BOOL)isBundled;

- (instancetype)initWithChannel:(FlutterMethodChannel *_Nullable)channel
                   eventChannel:(FlutterEventChannel *_Nullable)eventChannel NS_DESIGNATED_INITIALIZER;
- (void)detach;

@end

NS_ASSUME_NONNULL_END
