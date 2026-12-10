/* Compiles the canonical NativeViewNotificationsAppleCore in CocoaPods builds without duplicating
 * UserNotifications logic. Define NV_NOTIFICATIONS_EXTERNAL_APPLE_CORE if already linked. */
#ifndef NV_NOTIFICATIONS_EXTERNAL_APPLE_CORE
#import "../../../apple/Sources/NativeViewNotificationsAppleCore/core.m"
#import "../../../apple/Sources/NativeViewNotificationsAppleCore/content.m"
#import "../../../apple/Sources/NativeViewNotificationsAppleCore/push.m"
#endif
