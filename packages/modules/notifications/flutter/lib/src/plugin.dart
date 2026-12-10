/// Flutter [NotificationsPlatformAdapter] bridging `io.github.nativeview.notifications/host`
/// directly to `NativeViewNotificationsAppleCore` (iOS/macOS) and `NativeNotificationsHost`
/// (Android), with fallback to [UnsupportedNotificationsAdapter] on unsupported platforms or when
/// the native plugin is unavailable.
///
/// Pure Flutter / Dart (zero `dart:ffi` imports), safe on Flutter Web.
library;

import 'dart:async';
import 'dart:collection';

import 'package:flutter/foundation.dart' show TargetPlatform, defaultTargetPlatform, kIsWeb;
import 'package:flutter/services.dart';
import 'package:nativeview_flutter/platform_errors.dart' show nvMapPlatformException;
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_dart/web.dart';

/// Default Flutter MethodChannel name for the native notifications plugin.
const String nvNotificationsFlutterChannelName = 'io.github.nativeview.notifications/host';

/// Callback observing asynchronous notification channel errors dispatched from sync adapter methods.
typedef NotificationsAsyncErrorHandler = void Function(Object error, StackTrace stackTrace);

bool _isServicesBindingInitialized() {
  try {
    ServicesBinding.instance;
    return true;
  } on Object catch (_) {
    return false;
  }
}

bool _isNativePluginPlatform(TargetPlatform platform) =>
    !kIsWeb &&
    (platform == TargetPlatform.android ||
        platform == TargetPlatform.iOS ||
        platform == TargetPlatform.macOS);

/// Flutter [NotificationsPlatformAdapter] over `MethodChannel('io.github.nativeview.notifications/host')`.
///
/// - On Android, iOS, and macOS, invokes the native platform plugin directly.
/// - On unsupported platforms (Web, Linux, Windows, Fuchsia) or when the plugin throws
///   [MissingPluginException], delegates to [fallback] ([UnsupportedNotificationsAdapter] by default).
/// - Validates all identifiers, requests, and decoded events strictly against [NvNotificationsPolicy].
/// - Serializes all `pollEvents` channel calls (sync background refreshes and [pollEventsAsync])
///   so events are always delivered in strict FIFO order.
/// - Cold-start synchronous methods on a supported platform cannot synchronously await a
///   [MethodChannel]; on the first call before [primeCache] or any `*Async()` call, a missing
///   native plugin triggers [MissingPluginException] asynchronously (delegating to [fallback],
///   reporting any fallback error to [onAsyncError], and latching unavailable mode so subsequent
///   sync calls delegate to [fallback] synchronously). Call [primeCache] or prefer `*Async()`
///   methods when deterministic cold-start probing is required.
final class FlutterNotificationsAdapter implements NotificationsPlatformAdapter {
  FlutterNotificationsAdapter({
    MethodChannel channel = const MethodChannel(nvNotificationsFlutterChannelName),
    NotificationsPlatformAdapter fallback = const UnsupportedNotificationsAdapter(),
    TargetPlatform? platformOverride,
    this.onAsyncError,
  })  : _channel = channel,
        _fallback = fallback,
        _platformOverride = platformOverride;

  final MethodChannel _channel;
  final NotificationsPlatformAdapter _fallback;
  final TargetPlatform? _platformOverride;

  /// Optional observer for asynchronous channel failures triggered from sync adapter methods.
  final NotificationsAsyncErrorHandler? onAsyncError;

  final Set<Future<void>> _pendingCalls = <Future<void>>{};
  final Queue<NotificationEventRecord> _bufferedEvents = Queue<NotificationEventRecord>();
  Future<void> _pollChain = Future<void>.value();
  NotificationPermission _cachedPermission = NotificationPermission.notDetermined;
  bool _pluginUnavailable = false;

  /// Underlying [MethodChannel] (`io.github.nativeview.notifications/host` by default).
  MethodChannel get channel => _channel;

  /// Maps a Flutter [PlatformException] (`NV_<status>` or symbolic code) back to [DirectException].
  static DirectException mapPlatformException(PlatformException e) => nvMapPlatformException(e);

  bool get _isSupportedPlatform => _isNativePluginPlatform(_platformOverride ?? defaultTargetPlatform);

  bool get _canUseChannel =>
      _isSupportedPlatform &&
      !_pluginUnavailable &&
      _isServicesBindingInitialized();

  Future<T> _invokeChannel<T>(
    Future<T> Function() op,
    FutureOr<T> Function() onUnavailable,
  ) async {
    if (!_isSupportedPlatform || !_isServicesBindingInitialized()) {
      return await onUnavailable();
    }
    try {
      final value = await op();
      _pluginUnavailable = false;
      return value;
    } on MissingPluginException {
      _pluginUnavailable = true;
      return await onUnavailable();
    } on PlatformException catch (e) {
      throw nvMapPlatformException(e);
    }
  }

  void _trackBackground(Future<void> op) {
    late final Future<void> tracked;
    tracked = op.then<void>(
      (_) {
        _pendingCalls.remove(tracked);
      },
      onError: (Object err, StackTrace st) {
        _pendingCalls.remove(tracked);
        onAsyncError?.call(err, st);
      },
    );
    _pendingCalls.add(tracked);
    unawaited(tracked);
  }

  Future<void> _runSerializedPoll(Future<void> Function() task) {
    final next = _pollChain.then<void>((_) => task());
    _pollChain = next.catchError((Object _, StackTrace __) {});
    return next;
  }

  void _enqueueBufferedEvents(Iterable<NotificationEventRecord> records) {
    const cap = NvNotificationsPolicy.maxNotificationPendingEvents;
    for (final rec in records) {
      while (_bufferedEvents.length >= cap) {
        _bufferedEvents.removeFirst();
      }
      _bufferedEvents.addLast(rec);
    }
  }

  static NotificationPermission _decodePermission(Object? raw, String method) {
    if (raw is! int) {
      throw DirectException(ModStatus.codec.code, '$method returned non-integer permission');
    }
    try {
      return NotificationPermission.fromRaw(raw);
    } on ArgumentError {
      throw DirectException(ModStatus.codec.code, '$method returned invalid permission $raw');
    }
  }

  static List<NotificationEventRecord> _decodeEvents(List<Object?>? raw) {
    if (raw == null || raw.isEmpty) {
      return const <NotificationEventRecord>[];
    }
    const maxPending = NvNotificationsPolicy.maxNotificationPendingEvents;
    if (raw.length > maxPending) {
      throw DirectException(
        ModStatus.codec.code,
        'pollEvents exceeded $maxPending pending events',
      );
    }
    final out = <NotificationEventRecord>[];
    for (final entry in raw) {
      if (entry is! Map<Object?, Object?>) {
        throw DirectException(ModStatus.codec.code, 'pollEvents returned non-map event record');
      }
      final rawKind = entry['kind'];
      final rawId = entry['id'];
      final rawActionIndex = entry['actionIndex'];
      final rawActionId = entry['actionId'];
      if (rawKind is! int || rawId is! String) {
        throw DirectException(ModStatus.codec.code, 'pollEvents event missing valid kind or id');
      }
      final NotificationEventKind kind;
      try {
        kind = NotificationEventKind.fromRaw(rawKind);
      } on ArgumentError {
        throw DirectException(ModStatus.codec.code, 'pollEvents returned invalid kind $rawKind');
      }
      try {
        validateNotificationId(rawId);
      } on DirectException catch (e) {
        throw DirectException(ModStatus.codec.code, e.message);
      }
      final isDismiss = kind == NotificationEventKind.dismissed;
      int? actionIndex;
      if (rawActionIndex != null) {
        if (rawActionIndex is! int ||
            rawActionIndex < 0 ||
            rawActionIndex >= NvNotificationsPolicy.maxNotificationActions) {
          throw DirectException(
            ModStatus.codec.code,
            'pollEvents returned invalid actionIndex $rawActionIndex',
          );
        }
        actionIndex = isDismiss ? null : rawActionIndex;
      }
      String? actionId;
      if (rawActionId != null) {
        if (rawActionId is! String) {
          throw DirectException(ModStatus.codec.code, 'pollEvents returned non-string actionId');
        }
        try {
          validateNotificationActionId(rawActionId);
        } on DirectException catch (e) {
          throw DirectException(ModStatus.codec.code, e.message);
        }
        actionId = isDismiss ? null : rawActionId;
      }
      out.add(notificationEvent(kind, rawId, actionId: actionId, actionIndex: actionIndex));
    }
    return out;
  }

  static Map<String, Object?> _encodeRequest(NotificationRequest request) => <String, Object?>{
        'id': request.id,
        'title': request.title,
        'body': request.body,
        'subtitle': request.subtitle,
        'tag': request.tag,
        'urgency': request.urgency.rawValue,
        'silent': request.silent,
        'actions': <Map<String, Object?>>[
          for (final action in request.actions)
            <String, Object?>{
              'id': action.id,
              'label': action.label,
              'kind': action.kind.rawValue,
              'destructive': action.destructive,
              'foreground': action.foreground,
              'inputPlaceholder': action.inputPlaceholder,
              'submitLabel': action.submitLabel,
            },
        ],
      };

  /// Queries OS notification permission asynchronously and updates the synchronous cache.
  Future<NotificationPermission> checkPermissionAsync() async {
    final perm = await _invokeChannel<NotificationPermission>(
      () async {
        final raw = await _channel.invokeMethod<int>('checkPermission');
        return _decodePermission(raw, 'checkPermission');
      },
      _fallback.checkPermissionSync,
    );
    _cachedPermission = perm;
    return perm;
  }

  /// Hydrates the cached permission state from the OS plugin.
  Future<NotificationPermission> primeCache() => checkPermissionAsync();

  /// Waits for all in-flight channel calls dispatched from synchronous methods to settle.
  Future<void> flushPending() async {
    while (_pendingCalls.isNotEmpty) {
      await Future.wait<void>(List<Future<void>>.of(_pendingCalls));
    }
  }

  /// Validates and displays/schedules [request] asynchronously over the platform channel.
  Future<void> scheduleOrShowAsync(NotificationRequest request) async {
    final clean = sanitizeNotificationRequest(request);
    await _invokeChannel<void>(
      () => _channel.invokeMethod<void>('scheduleOrShow', _encodeRequest(clean)),
      () => _fallback.scheduleOrShowSync(clean),
    );
  }

  /// Validates [id] and cancels that notification asynchronously over the platform channel.
  Future<void> cancelNotificationAsync(String id) async {
    validateNotificationId(id);
    await _invokeChannel<void>(
      () => _channel.invokeMethod<void>('cancelNotification', <String, Object?>{'id': id}),
      () => _fallback.cancelNotificationSync(id),
    );
  }

  /// Cancels all notifications asynchronously over the platform channel.
  Future<void> cancelAllAsync() => _invokeChannel<void>(
        () => _channel.invokeMethod<void>('cancelAll'),
        _fallback.cancelAllSync,
      );

  /// Atomically drains queued click and dismiss events from the native plugin in strict FIFO order,
  /// awaiting any previously dispatched background sync poll before draining native events.
  Future<List<NotificationEventRecord>> pollEventsAsync() {
    final completer = Completer<List<NotificationEventRecord>>();
    unawaited(
      _runSerializedPoll(() async {
        try {
          final remote = await _invokeChannel<List<NotificationEventRecord>>(
            () async {
              final raw = await _channel.invokeListMethod<Object?>('pollEvents');
              return _decodeEvents(raw);
            },
            _fallback.pollEventsSync,
          );
          if (_bufferedEvents.isEmpty) {
            completer.complete(remote);
            return;
          }
          const cap = NvNotificationsPolicy.maxNotificationPendingEvents;
          final combined = <NotificationEventRecord>[..._bufferedEvents, ...remote];
          _bufferedEvents.clear();
          completer.complete(
            combined.length > cap ? combined.sublist(combined.length - cap) : combined,
          );
        } on Object catch (err, st) {
          completer.completeError(err, st);
        }
      }),
    );
    return completer.future;
  }

  /// Native plugins (Android `NotificationManager`, Apple `UNUserNotificationCenter`) render
  /// action buttons today; scheduling, channels, badges, and push are not yet bridged.
  @override
  NotificationsCapabilities capabilitiesSync() {
    if (!_canUseChannel) {
      return _fallback.capabilitiesSync();
    }
    return notificationsCapabilities(
      supportsActionButtons: true,
      maxActions: NvNotificationsPolicy.maxNotificationActions,
    );
  }

  Never _notBridged(String method) => throw DirectException(
        ModStatus.unsupported.code,
        '$method is not bridged by the Flutter notifications plugin',
      );

  @override
  List<PendingNotificationInfo> listPendingSync() =>
      _canUseChannel ? _notBridged('listPending') : _fallback.listPendingSync();

  @override
  List<String> listDeliveredSync() =>
      _canUseChannel ? _notBridged('listDelivered') : _fallback.listDeliveredSync();

  @override
  void upsertChannelSync(NotificationChannelSpec channel) => _canUseChannel
      ? _notBridged('upsertChannel')
      : _fallback.upsertChannelSync(sanitizeNotificationChannel(channel));

  @override
  void deleteChannelSync(String channelId) {
    validateNotificationChannelId(channelId);
    _canUseChannel ? _notBridged('deleteChannel') : _fallback.deleteChannelSync(channelId);
  }

  @override
  void setBadgeCountSync(int? count) {
    validateNotificationBadge(count);
    _canUseChannel ? _notBridged('setBadgeCount') : _fallback.setBadgeCountSync(count);
  }

  @override
  void setForegroundPresentationSync(ForegroundPresentation policy) => _canUseChannel
      ? _notBridged('setForegroundPresentation')
      : _fallback.setForegroundPresentationSync(policy);

  @override
  Future<PushRegistration> registerPushAsync(PushRegisterConfig config) async {
    validatePushRegisterConfig(config);
    return _canUseChannel ? _notBridged('registerPush') : _fallback.registerPushAsync(config);
  }

  @override
  Future<void> unregisterPushAsync() async =>
      _canUseChannel ? _notBridged('unregisterPush') : _fallback.unregisterPushAsync();

  @override
  PushRegistration? currentPushRegistrationSync() =>
      _canUseChannel ? null : _fallback.currentPushRegistrationSync();

  @override
  List<PushMessageRecord> pollPushMessagesSync() =>
      _canUseChannel ? const <PushMessageRecord>[] : _fallback.pollPushMessagesSync();

  @override
  NotificationPermission checkPermissionSync() {
    if (!_canUseChannel) {
      return _fallback.checkPermissionSync();
    }
    _trackBackground(checkPermissionAsync().then<void>((_) {}));
    return _cachedPermission;
  }

  @override
  Future<NotificationPermission> requestPermissionAsync() async {
    final perm = await _invokeChannel<NotificationPermission>(
      () async {
        final raw = await _channel.invokeMethod<int>('requestPermission');
        return _decodePermission(raw, 'requestPermission');
      },
      _fallback.requestPermissionAsync,
    );
    _cachedPermission = perm;
    return perm;
  }

  @override
  void scheduleOrShowSync(NotificationRequest request) {
    final clean = sanitizeNotificationRequest(request);
    if (!_canUseChannel) {
      _fallback.scheduleOrShowSync(clean);
      return;
    }
    _trackBackground(scheduleOrShowAsync(clean));
  }

  @override
  void cancelNotificationSync(String id) {
    validateNotificationId(id);
    if (!_canUseChannel) {
      _fallback.cancelNotificationSync(id);
      return;
    }
    _trackBackground(cancelNotificationAsync(id));
  }

  @override
  void cancelAllSync() {
    if (!_canUseChannel) {
      _fallback.cancelAllSync();
      return;
    }
    _trackBackground(cancelAllAsync());
  }

  @override
  List<NotificationEventRecord> pollEventsSync() {
    if (!_canUseChannel) {
      return _fallback.pollEventsSync();
    }
    final drained = _bufferedEvents.isEmpty
        ? const <NotificationEventRecord>[]
        : _bufferedEvents.toList(growable: false);
    _bufferedEvents.clear();
    _trackBackground(
      _runSerializedPoll(() async {
        final records = await _invokeChannel<List<NotificationEventRecord>>(
          () async {
            final raw = await _channel.invokeListMethod<Object?>('pollEvents');
            return _decodeEvents(raw);
          },
          _fallback.pollEventsSync,
        );
        _enqueueBufferedEvents(records);
      }),
    );
    return drained;
  }
}
