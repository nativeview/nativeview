/// Native-only `dart:ffi` Direct-First Hybrid FFI Notifications host leaf (`HybridNotificationsHost`).
library;

import 'dart:async';

import 'package:nativeview_host/ffi.dart' show NvSurfaceToken, nvSurfaceToken;
import 'package:nativeview_host/nativeview_host.dart';

import 'adapter.dart';
import 'notifications_hybrid.generated.dart';

export 'adapter.dart';

/// Dart Direct-FFI [HybridNotificationsHost] with `requestId`-tracked async cancellation.
class DartNotificationsHost extends HybridNotificationsHost {
  DartNotificationsHost({NotificationsPlatformAdapter? adapter})
      : _adapter = adapter ?? const UnsupportedNotificationsAdapter();

  static const int _maxCancelTombstones = 256;

  NotificationsPlatformAdapter _adapter;
  final Map<int, Completer<NotificationPermission>> _pending =
      <int, Completer<NotificationPermission>>{};
  final Set<int> _cancelledTombstones = <int>{};

  NotificationsPlatformAdapter get adapter => _adapter;

  /// Replaces the underlying platform adapter (e.g. when binding or detaching a host).
  set adapter(NotificationsPlatformAdapter value) {
    _adapter = value;
  }

  /// Number of currently in-flight async permission requests tracked by `requestId`.
  int get pendingRequestCount => _pending.length;

  @override
  NotificationPermission checkPermission(NvSurfaceToken surface) => _adapter.checkPermissionSync();

  @override
  Future<NotificationPermission> requestPermission(NvSurfaceToken surface, {int requestId = 0}) {
    if (requestId != 0 && _cancelledTombstones.remove(requestId)) {
      return Future<NotificationPermission>.error(
        DirectException(ModStatus.cancelled.code, 'notification permission request cancelled'),
      );
    }
    final completer = Completer<NotificationPermission>();
    if (requestId != 0) {
      final prior = _pending.remove(requestId);
      if (prior != null && !prior.isCompleted) {
        prior.completeError(
          DirectException(ModStatus.cancelled.code, 'superseded notification permission request'),
        );
      }
      _pending[requestId] = completer;
    }

    final Future<NotificationPermission> underlying;
    try {
      underlying = _adapter.requestPermissionAsync();
    } on Object catch (err, st) {
      if (requestId != 0 && identical(_pending[requestId], completer)) {
        _pending.remove(requestId);
      }
      if (!completer.isCompleted) {
        completer.completeError(err, st);
      }
      return completer.future;
    }

    unawaited(
      underlying.then(
        (value) {
          if (requestId != 0 && identical(_pending[requestId], completer)) {
            _pending.remove(requestId);
          }
          if (!completer.isCompleted) {
            completer.complete(value);
          }
        },
        onError: (Object err, StackTrace st) {
          if (requestId != 0 && identical(_pending[requestId], completer)) {
            _pending.remove(requestId);
          }
          if (!completer.isCompleted) {
            completer.completeError(err, st);
          }
        },
      ),
    );
    return completer.future;
  }

  @override
  void scheduleOrShow(NvSurfaceToken surface, NotificationRequest request) {
    final clean = sanitizeNotificationRequest(request);
    _adapter.scheduleOrShowSync(clean);
  }

  @override
  void cancelNotification(NvSurfaceToken surface, String id) {
    validateNotificationId(id);
    _adapter.cancelNotificationSync(id);
  }

  @override
  void cancelAll(NvSurfaceToken surface) => _adapter.cancelAllSync();

  @override
  List<NotificationEventRecord> pollEvents(NvSurfaceToken surface) => _adapter.pollEventsSync();

  @override
  void cancel(int requestId) {
    if (requestId == 0) {
      return;
    }
    final active = _pending.remove(requestId);
    if (active != null) {
      if (!active.isCompleted) {
        active.completeError(
          DirectException(ModStatus.cancelled.code, 'notification permission request cancelled'),
        );
      }
      return;
    }
    if (_cancelledTombstones.length >= _maxCancelTombstones) {
      _cancelledTombstones.remove(_cancelledTombstones.first);
    }
    _cancelledTombstones.add(requestId);
  }
}

/// Ergonomic in-memory [HybridNotificationsHost] for deterministic Dart tests and headless runs.
final class MemoryNotificationsHost extends DartNotificationsHost {
  MemoryNotificationsHost({
    NotificationPermission initialPermission = NotificationPermission.notDetermined,
    NotificationPermission? requestPermissionResult = NotificationPermission.granted,
    Future<NotificationPermission> Function(NotificationPermission current)?
        asyncRequestPermissionHook,
  }) : this._(
          InMemoryNotificationsAdapter(
            initialPermission: initialPermission,
            requestPermissionResult: requestPermissionResult,
            asyncRequestPermissionHook: asyncRequestPermissionHook,
          ),
        );

  MemoryNotificationsHost._(this.memory) : super(adapter: memory);

  /// Backing deterministic in-memory state.
  final InMemoryNotificationsAdapter memory;

  NotificationPermission get permission => memory.permission;

  set permission(NotificationPermission value) {
    memory.permission = value;
  }

  NotificationPermission? get requestPermissionResult => memory.requestPermissionResult;

  set requestPermissionResult(NotificationPermission? value) {
    memory.requestPermissionResult = value;
  }

  Future<NotificationPermission> Function(NotificationPermission current)?
      get asyncRequestPermissionHook => memory.asyncRequestPermissionHook;

  set asyncRequestPermissionHook(
    Future<NotificationPermission> Function(NotificationPermission current)? value,
  ) {
    memory.asyncRequestPermissionHook = value;
  }

  List<NotificationRequest> get activeNotifications => memory.activeNotifications;

  List<NotificationRequest> get deliveredHistory => memory.deliveredHistory;

  List<String> get cancelledIds => memory.cancelledIds;

  int get cancelAllCount => memory.cancelAllCount;

  void simulateClick(String id, {int? actionIndex}) =>
      memory.simulateClick(id, actionIndex: actionIndex);

  void simulateDismiss(String id) => memory.simulateDismiss(id);
}

/// Typed Dart client facade over a [HybridNotificationsHost] bound to a surface token.
final class NotificationsClient {
  NotificationsClient(this.host, {NvSurfaceToken? surface}) : _surface = surface;

  final HybridNotificationsHost host;
  final NvSurfaceToken? _surface;

  NvSurfaceToken get _effectiveSurface => _surface ?? nvSurfaceToken();

  NotificationPermission checkPermission() => host.checkPermission(_effectiveSurface);

  Future<NotificationPermission> requestPermission({int requestId = 0}) =>
      host.requestPermission(_effectiveSurface, requestId: requestId);

  void scheduleOrShow(NotificationRequest request) =>
      host.scheduleOrShow(_effectiveSurface, request);

  void cancelNotification(String id) => host.cancelNotification(_effectiveSurface, id);

  void cancelAll() => host.cancelAll(_effectiveSurface);

  List<NotificationEventRecord> pollEvents() => host.pollEvents(_effectiveSurface);

  void cancel(int requestId) => host.cancel(requestId);
}
