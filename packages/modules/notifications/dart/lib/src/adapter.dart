/// Web-safe (zero `dart:ffi`) Notifications platform adapter contract and the honest
/// [UnsupportedNotificationsAdapter] default.
library;

import 'dart:async';

import 'package:nativeview_host/nativeview_host.dart';

import 'builders.dart';
import 'notifications_hybrid_types.generated.dart';
import 'validation.dart';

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

final class _AdapterLocalProvider implements NotificationsLocalProvider {
  _AdapterLocalProvider(this._adapter);
  final NotificationsPlatformAdapter _adapter;

  @override
  NotificationsCapabilities capabilities() => _adapter.capabilitiesSync();

  @override
  NotificationPermission checkPermission() => _adapter.checkPermissionSync();

  @override
  Future<NotificationPermission> requestPermission({NvCancelToken? cancelToken}) =>
      _cancellable(() => _adapter.requestPermissionAsync(), cancelToken);

  @override
  void scheduleOrShow(NotificationRequest request) {
    _adapter.scheduleOrShowSync(sanitizeNotificationRequest(request));
  }

  @override
  void cancelNotification(String id) {
    validateNotificationId(id);
    _adapter.cancelNotificationSync(id);
  }

  @override
  void cancelAll() => _adapter.cancelAllSync();

  @override
  void cancelAllPackage() => _adapter.cancelAllPackageSync();

  @override
  List<PendingNotificationInfo> listPending() => _adapter.listPendingSync();

  @override
  List<String> listDelivered() => _adapter.listDeliveredSync();

  @override
  void upsertChannel(NotificationChannelSpec channel) {
    _adapter.upsertChannelSync(sanitizeNotificationChannel(channel));
  }

  @override
  void deleteChannel(String channelId) {
    validateNotificationChannelId(channelId);
    _adapter.deleteChannelSync(channelId);
  }

  @override
  void setBadgeCount(int? count) {
    if (count != null && (count < 0 || count > 0xFFFFFFFF)) {
      throw DirectException(ModStatus.invalidArg.code, 'badge count out of u32 range');
    }
    _adapter.setBadgeCountSync(count == 0 ? null : count);
  }

  @override
  void setForegroundPresentation(ForegroundPresentation policy) =>
      _adapter.setForegroundPresentationSync(policy);

  @override
  Future<PushRegistration> registerPush(PushRegisterConfig config, {NvCancelToken? cancelToken}) {
    validatePushRegisterConfig(config);
    return _cancellable(() => _adapter.registerPushAsync(config), cancelToken);
  }

  @override
  Future<void> unregisterPush({NvCancelToken? cancelToken}) =>
      _cancellable(() => _adapter.unregisterPushAsync(), cancelToken);

  @override
  PushRegistration? currentPushRegistration() => _adapter.currentPushRegistrationSync();

  @override
  List<NotificationEventRecord> pollEvents() => _adapter.pollEventsSync();

  @override
  List<PushMessageRecord> pollPushMessages() => _adapter.pollPushMessagesSync();

  static Future<T> _cancellable<T>(Future<T> Function() start, NvCancelToken? cancelToken) {
    if (cancelToken?.isCancelled ?? false) {
      return Future<T>.error(
        DirectException(ModStatus.cancelled.code, 'notifications request cancelled'),
      );
    }
    final completer = Completer<T>();
    final detach = cancelToken?.onCancel(() {
      if (!completer.isCompleted) {
        completer.completeError(
          DirectException(ModStatus.cancelled.code, 'notifications request cancelled'),
        );
      }
    });
    unawaited(
      start().then(
        (v) {
          detach?.call();
          if (!completer.isCompleted) completer.complete(v);
        },
        onError: (Object err, StackTrace st) {
          detach?.call();
          if (!completer.isCompleted) completer.completeError(err, st);
        },
      ),
    );
    return completer.future;
  }
}

/// Adapts any pure-Dart/Flutter [NotificationsPlatformAdapter] into a zero-FFI
/// [NotificationsClient].
extension NotificationsPlatformAdapterClientExt on NotificationsPlatformAdapter {
  /// Wraps this adapter as a [NotificationsLocalProvider] for `NvServiceRegistry` / in-process clients.
  NotificationsLocalProvider toLocalProvider() => _AdapterLocalProvider(this);

  /// Returns an in-process [NotificationsClient] backed by this adapter (web-safe, zero FFI hop).
  NotificationsClient toClient({NvServiceTransport? events}) =>
      NotificationsClient.inProcess(_AdapterLocalProvider(this), events: events);

  /// Registers this adapter as the default in-process provider for `NotificationsClient()`.
  void registerDefault() {
    NvServiceRegistry.registerProvider(
      NotificationsDirectConstants.serviceId,
      _AdapterLocalProvider(this),
    );
  }
}
