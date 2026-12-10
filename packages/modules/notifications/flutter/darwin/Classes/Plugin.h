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

/**
 * APNs app-delegate forwarding. iOS forwards these automatically; a macOS `FlutterAppDelegate` has no
 * plugin hook for them, so it calls these from its own
 * `application:didRegisterForRemoteNotificationsWithDeviceToken:` and siblings:
 *
 *     override func application(_ app: NSApplication, didRegisterForRemoteNotificationsWithDeviceToken token: Data) {
 *         NvNotificationsFlutterPlugin.didRegisterForRemoteNotifications(deviceToken: token)
 *     }
 */

/** Completes pending `registerPush` calls and streams `pushTokenChanged` when the token rotated. An
 * empty or oversized token fails pending registrations. */
+ (void)didRegisterForRemoteNotificationsWithDeviceToken:(nullable NSData *)deviceToken
    NS_SWIFT_NAME(didRegisterForRemoteNotifications(deviceToken:));

/** Fails pending `registerPush` calls with an I/O error. */
+ (void)didFailToRegisterForRemoteNotificationsWithError:(nullable NSError *)error
    NS_SWIFT_NAME(didFailToRegisterForRemoteNotifications(error:));

/** Streams `pushReceived` for `content-available: 1` payloads; `YES` when it did (new data). */
+ (BOOL)didReceiveRemoteNotification:(nullable NSDictionary *)userInfo NS_SWIFT_NAME(didReceiveRemoteNotification(_:));

- (instancetype)initWithChannel:(FlutterMethodChannel *_Nullable)channel
                   eventChannel:(FlutterEventChannel *_Nullable)eventChannel NS_DESIGNATED_INITIALIZER;
- (void)detach;

@end

NS_ASSUME_NONNULL_END
