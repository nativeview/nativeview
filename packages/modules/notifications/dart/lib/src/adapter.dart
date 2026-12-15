/// Web-safe (zero `dart:ffi`) Notifications platform adapter contract and the honest
/// [UnsupportedNotificationsAdapter] default.
library;

import 'package:nativeview_host/nativeview_host.dart';

import 'builders.dart';
import 'notifications_hybrid_types.generated.dart';

export 'builders.dart';
export 'memory.dart';
export 'streams.dart';
export 'validation.dart';

/// Platform notifications backend bound by a Dart/Flutter host.
///
/// Callers ([DartNotificationsHost], Flutter plugins) validate and sanitize every argument
/// before delegating, so adapters receive policy-clean values.
abstract interface class NotificationsPlatformAdapter {
  /// Reports which notification features this backend renders.
  NotificationsCapabilities capabilitiesSync();

  /// Synchronously queries the current OS notification permission state without prompting.
  NotificationPermission checkPermissionSync();

  /// Prompts the user for notification permission when supported, returning the resulting state.
  Future<NotificationPermission> requestPermissionAsync();

  /// Schedules or immediately displays [request], replacing any notification with the same `id`.
  void scheduleOrShowSync(NotificationRequest request);

  /// Cancels the pending or delivered notification identified by [id].
  void cancelNotificationSync(String id);

  /// Cancels every pending, delivered, and live notification owned by this notifications module.
  void cancelAllSync();

  /// Explicitly cancels every notification across the entire application package/bundle.
  void cancelAllPackageSync();

  /// Lists scheduled, not-yet-delivered local notifications.
  List<PendingNotificationInfo> listPendingSync();

  /// Lists identifiers of notifications currently shown in the OS notification tray.
  List<String> listDeliveredSync();

  /// Creates or updates a user-configurable notification channel.
  void upsertChannelSync(NotificationChannelSpec channel);

  /// Deletes the notification channel identified by [channelId].
  void deleteChannelSync(String channelId);

  /// Sets (or clears with `null` / `0`) the application icon badge count.
  void setBadgeCountSync(int? count);

  /// Configures how notifications are presented while the app is foregrounded.
  void setForegroundPresentationSync(ForegroundPresentation policy);

  /// Registers this device for remote push notifications.
  Future<PushRegistration> registerPushAsync(PushRegisterConfig config);

  /// Unregisters this device from remote push notifications.
  Future<void> unregisterPushAsync();

  /// Returns the cached remote push registration, if any.
  PushRegistration? currentPushRegistrationSync();

  /// Atomically drains queued click, reply, and dismiss events in FIFO order.
  List<NotificationEventRecord> pollEventsSync();

  /// Atomically drains queued inbound remote push messages in FIFO order.
  List<PushMessageRecord> pollPushMessagesSync();

  // Live events, delivered in addition to (never instead of) the poll queues. Backends without
  // live delivery return empty streams.

  /// Notification body clicks, action taps, and inline replies.
  Stream<NotificationsClickedEvent> get clicked;

  /// Notification dismissals.
  Stream<NotificationsDismissedEvent> get dismissed;

  /// Push token registrations and rotations.
  Stream<NotificationsPushTokenChangedEvent> get pushTokenChanged;

  /// Remote push payloads received in the foreground or woken in the background.
  Stream<NotificationsPushReceivedEvent> get pushReceived;
}

/// Honest default adapter when no OS/Flutter notifications backend is bound: reports no
/// capabilities and fails every other operation with [ModStatus.unsupported].
final class UnsupportedNotificationsAdapter implements NotificationsPlatformAdapter {
  const UnsupportedNotificationsAdapter();

  static DirectException _error() =>
      DirectException(ModStatus.unsupported.code, 'no OS notifications adapter bound');

  Never _unsupported() => throw _error();

  @override
  NotificationsCapabilities capabilitiesSync() => notificationsCapabilities();

  @override
  NotificationPermission checkPermissionSync() => _unsupported();

  @override
  Future<NotificationPermission> requestPermissionAsync() =>
      Future<NotificationPermission>.error(_error());

  @override
  void scheduleOrShowSync(NotificationRequest request) => _unsupported();

  @override
  void cancelNotificationSync(String id) => _unsupported();

  @override
  void cancelAllSync() => _unsupported();

  @override
  void cancelAllPackageSync() => _unsupported();

  @override
  List<PendingNotificationInfo> listPendingSync() => _unsupported();

  @override
  List<String> listDeliveredSync() => _unsupported();

  @override
  void upsertChannelSync(NotificationChannelSpec channel) => _unsupported();

  @override
  void deleteChannelSync(String channelId) => _unsupported();

  @override
  void setBadgeCountSync(int? count) => _unsupported();

  @override
  void setForegroundPresentationSync(ForegroundPresentation policy) => _unsupported();

  @override
  Future<PushRegistration> registerPushAsync(PushRegisterConfig config) =>
      Future<PushRegistration>.error(_error());

  @override
  Future<void> unregisterPushAsync() => Future<void>.error(_error());

  @override
  PushRegistration? currentPushRegistrationSync() => _unsupported();

  @override
  List<NotificationEventRecord> pollEventsSync() => _unsupported();

  @override
  List<PushMessageRecord> pollPushMessagesSync() => _unsupported();

  @override
  Stream<NotificationsClickedEvent> get clicked => const Stream<NotificationsClickedEvent>.empty();

  @override
  Stream<NotificationsDismissedEvent> get dismissed =>
      const Stream<NotificationsDismissedEvent>.empty();

  @override
  Stream<NotificationsPushTokenChangedEvent> get pushTokenChanged =>
      const Stream<NotificationsPushTokenChangedEvent>.empty();

  @override
  Stream<NotificationsPushReceivedEvent> get pushReceived =>
      const Stream<NotificationsPushReceivedEvent>.empty();
}
