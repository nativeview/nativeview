/// Flutter [NotificationsPlatformAdapter] bridging `io.github.nativeview.notifications/host`
/// directly to `NativeViewNotificationsAppleCore` (iOS/macOS) and `NativeNotificationsHost`
/// (Android), with fallback to [UnsupportedNotificationsAdapter] on unsupported platforms or when
/// the native plugin is unavailable.
library;

import 'dart:async';
import 'dart:collection';

import 'package:flutter/foundation.dart' show TargetPlatform, defaultTargetPlatform, kIsWeb;
import 'package:flutter/services.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart' show nvMapPlatformException;
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_dart/nativeview_notifications_dart.dart';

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
      int? actionIndex;
      if (rawActionIndex != null) {
        if (rawActionIndex is! int ||
            rawActionIndex < 0 ||
            rawActionIndex >= NvNotificationsPolicy.maxNotificationActionLabels) {
          throw DirectException(
            ModStatus.codec.code,
            'pollEvents returned invalid actionIndex $rawActionIndex',
          );
        }
        actionIndex = kind == NotificationEventKind.clicked ? rawActionIndex : null;
      }
      out.add(NotificationEventRecord(kind: kind, id: rawId, actionIndex: actionIndex));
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
        'actionLabels': List<String>.of(request.actionLabels),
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
    validateNotificationRequest(request);
    await _invokeChannel<void>(
      () => _channel.invokeMethod<void>('scheduleOrShow', _encodeRequest(request)),
      () => _fallback.scheduleOrShowSync(request),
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

  /// Atomically drains queued click and dismiss events from the native plugin in FIFO order.
  Future<List<NotificationEventRecord>> pollEventsAsync() async {
    final remote = await _invokeChannel<List<NotificationEventRecord>>(
      () async {
        final raw = await _channel.invokeListMethod<Object?>('pollEvents');
        return _decodeEvents(raw);
      },
      _fallback.pollEventsSync,
    );
    if (_bufferedEvents.isEmpty) {
      return remote;
    }
    const cap = NvNotificationsPolicy.maxNotificationPendingEvents;
    final combined = <NotificationEventRecord>[..._bufferedEvents, ...remote];
    _bufferedEvents.clear();
    if (combined.length > cap) {
      return combined.sublist(combined.length - cap);
    }
    return combined;
  }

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
    validateNotificationRequest(request);
    if (!_canUseChannel) {
      _fallback.scheduleOrShowSync(request);
      return;
    }
    _trackBackground(scheduleOrShowAsync(request));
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
      _invokeChannel<List<NotificationEventRecord>>(
        () async {
          final raw = await _channel.invokeListMethod<Object?>('pollEvents');
          return _decodeEvents(raw);
        },
        _fallback.pollEventsSync,
      ).then<void>(_enqueueBufferedEvents),
    );
    return drained;
  }
}

/// Convenience factory creating a [DartNotificationsHost] backed by [FlutterNotificationsAdapter].
DartNotificationsHost createFlutterNotificationsHost({
  MethodChannel channel = const MethodChannel(nvNotificationsFlutterChannelName),
  NotificationsPlatformAdapter fallback = const UnsupportedNotificationsAdapter(),
  TargetPlatform? platformOverride,
  NotificationsAsyncErrorHandler? onAsyncError,
}) =>
    DartNotificationsHost(
      adapter: FlutterNotificationsAdapter(
        channel: channel,
        fallback: fallback,
        platformOverride: platformOverride,
        onAsyncError: onAsyncError,
      ),
    );
