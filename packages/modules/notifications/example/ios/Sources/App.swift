import NativeViewNotificationsApple
import ShowcaseKit
import SwiftUI
import UIKit

/// Forwards the remote-notification callbacks UIKit only delivers to the application delegate.
final class ShowcaseAppDelegate: NSObject, UIApplicationDelegate {
    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        // Install before returning so a tap that launched the app is buffered, not lost.
        NvApplePushDelegateBridge.install()
        return true
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        NvApplePushDelegateBridge.didRegisterForRemoteNotifications(deviceToken: deviceToken)
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        NvApplePushDelegateBridge.didFailToRegisterForRemoteNotifications(error: error)
    }

    func application(
        _ application: UIApplication,
        didReceiveRemoteNotification userInfo: [AnyHashable: Any],
        fetchCompletionHandler completionHandler: @escaping (UIBackgroundFetchResult) -> Void
    ) {
        completionHandler(NvApplePushDelegateBridge.didReceiveRemoteNotification(userInfo) ? .newData : .noData)
    }
}

@main
struct NvNotificationsShowcaseApp: App {
    @UIApplicationDelegateAdaptor(ShowcaseAppDelegate.self) private var appDelegate
    @StateObject private var controller = NotificationsShowcaseController()

    var body: some Scene {
        WindowGroup {
            NotificationsShowcaseView(controller: controller)
        }
    }
}
