import Foundation
import NativeViewNotificationsAppleCore

/// Forwards `UIApplicationDelegate` / `NSApplicationDelegate` remote-notification callbacks into
/// the notifications core. Every `AppleNotificationsHost` in the process receives the results.
///
/// ```swift
/// final class AppDelegate: NSObject, UIApplicationDelegate {
///     func application(_ app: UIApplication,
///                      didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
///         NvApplePushDelegateBridge.install()
///         return true
///     }
///     func application(_ app: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken token: Data) {
///         NvApplePushDelegateBridge.didRegisterForRemoteNotifications(deviceToken: token)
///     }
///     func application(_ app: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
///         NvApplePushDelegateBridge.didFailToRegisterForRemoteNotifications(error: error)
///     }
///     func application(_ app: UIApplication, didReceiveRemoteNotification userInfo: [AnyHashable: Any],
///                      fetchCompletionHandler done: @escaping (UIBackgroundFetchResult) -> Void) {
///         done(NvApplePushDelegateBridge.didReceiveRemoteNotification(userInfo) ? .newData : .noData)
///     }
/// }
/// ```
public enum NvApplePushDelegateBridge {
    /// Installs the shared `UNUserNotificationCenterDelegate` immediately. Call it before
    /// `didFinishLaunching` returns so a notification tap that launched the app is buffered and
    /// delivered to the first host instead of being lost.
    public static func install() {
        nv_notifications_apple_install()
    }

    /// Hex-encodes the APNs device token, completes pending `registerPush` calls, and emits
    /// `push_token_changed` when the token rotated.
    public static func didRegisterForRemoteNotifications(deviceToken: Data) {
        deviceToken.withUnsafeBytes { raw in
            let bytes = raw.bindMemory(to: UInt8.self)
            nv_notifications_apple_push_did_register(bytes.baseAddress, bytes.count)
        }
    }

    /// Fails pending `registerPush` calls with an I/O error.
    public static func didFailToRegisterForRemoteNotifications(error: Error) {
        nv_notifications_apple_push_did_fail(Int32(truncatingIfNeeded: (error as NSError).code))
    }

    /// Emits `push_received` for `content-available: 1` payloads (`silent` when the payload has no
    /// alert). Returns `true` when an event was produced, suitable for `UIBackgroundFetchResult.newData`.
    @discardableResult
    public static func didReceiveRemoteNotification(_ userInfo: [AnyHashable: Any]) -> Bool {
        nv_notifications_apple_push_did_receive(userInfo) != 0
    }
}
