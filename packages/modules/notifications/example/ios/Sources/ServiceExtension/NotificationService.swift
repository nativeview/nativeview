import NativeViewNotificationsExtensionApple

/// Notification Service Extension principal class (`NSExtensionPrincipalClass`). Downloads the
/// `image_url` media of `mutable-content` pushes, records a receipt in the shared App Group, and
/// sets the icon badge from the shared unread counter.
final class NotificationService: NvNotificationServiceHandler, @unchecked Sendable {
    override var appGroupIdentifier: String? { "group.io.github.nativeview.notifications-showcase" }
    override var incrementsUnreadBadge: Bool { true }
}
