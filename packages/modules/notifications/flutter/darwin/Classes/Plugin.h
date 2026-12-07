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
 * `io.github.nativeview.notifications/host` directly to `NativeViewNotificationsAppleCore`
 * (`nv_notifications_apple_*`) with zero duplicated OS notification logic.
 */
@interface NvNotificationsFlutterPlugin : NSObject <FlutterPlugin>

+ (NSString *)channelName;
+ (BOOL)isBundled;

- (instancetype)initWithChannel:(FlutterMethodChannel * _Nullable)channel NS_DESIGNATED_INITIALIZER;
- (void)detach;

/** Records an event into the bounded FIFO ring (used by native unit tests to verify overflow/drain). */
- (void)recordEventKind:(uint8_t)kind
                     id:(NSString *)notificationId
            actionIndex:(uint32_t)actionIndex;

/** Tracks a synthetic pending permission result (used by native tests to verify detach cleanup). */
- (void)registerPendingPermissionForTesting:(FlutterResult)result;

@end

NS_ASSUME_NONNULL_END
