/// Dart Direct-First Hybrid FFI Notifications host leaf (`HybridNotificationsHost`).
library;

import 'dart:async';
import 'dart:collection';
import 'dart:convert';

import 'package:nativeview_host/ffi.dart' show NvSurfaceToken, nvSurfaceToken;
import 'package:nativeview_host/nativeview_host.dart';

import 'notifications_hybrid.generated.dart';
import 'nv_notifications_policy.generated.dart';

/// Platform notifications backend bound by a Dart/Flutter host.
abstract interface class NotificationsPlatformAdapter {
  /// Synchronously queries the current OS notification permission state without prompting.
  NotificationPermission checkPermissionSync();

  /// Prompts the user for notification permission when supported, returning the resulting state.
  Future<NotificationPermission> requestPermissionAsync();

  /// Schedules or immediately displays [request], replacing any active notification with the same `id`.
  void scheduleOrShowSync(NotificationRequest request);

  /// Cancels the pending or delivered notification identified by [id].
  void cancelNotificationSync(String id);

  /// Cancels every pending and delivered notification owned by this application.
  void cancelAllSync();

  /// Atomically drains queued click and dismiss events in FIFO order.
  List<NotificationEventRecord> pollEventsSync();
}

bool _isDisallowedControlOrBidi(int cp) =>
    (cp >= 0x0080 && cp <= 0x009F) ||
    cp == 0x061C ||
    (cp >= 0x200E && cp <= 0x200F) ||
    (cp >= 0x2028 && cp <= 0x202E) ||
    (cp >= 0x2066 && cp <= 0x2069);

bool _isZeroWidthInvisible(int cp) =>
    cp == 0x00AD ||
    cp == 0x034F ||
    cp == 0x180E ||
    (cp >= 0x200B && cp <= 0x200D) ||
    cp == 0x2060 ||
    cp == 0xFEFF;

bool _isAsciiControl(int cp) => cp < 0x20 || cp == 0x7F;

bool _hasVisibleContent(String value) {
  for (final cp in value.runes) {
    if (_isAsciiControl(cp) ||
        cp == 0x20 ||
        _isDisallowedControlOrBidi(cp) ||
        _isZeroWidthInvisible(cp)) {
      continue;
    }
    final ch = String.fromCharCode(cp);
    if (ch.trim().isNotEmpty) {
      return true;
    }
  }
  return false;
}

/// Validates a notification identifier (`id` or `tag`) against [NvNotificationsPolicy].
void validateNotificationId(String id) {
  const maxBytes = NvNotificationsPolicy.maxNotificationIdBytes;
  if (id.isEmpty || utf8.encode(id).length > maxBytes) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'notification id must be 1..=$maxBytes UTF-8 bytes',
    );
  }
  for (final cp in id.runes) {
    if (cp <= 0x20 ||
        cp == 0x7F ||
        _isDisallowedControlOrBidi(cp) ||
        _isZeroWidthInvisible(cp) ||
        String.fromCharCode(cp).trim().isEmpty) {
      throw DirectException(
        ModStatus.invalidArg.code,
        'notification id must not contain whitespace, control, or invisible characters',
      );
    }
  }
}

/// Validates a [NotificationRequest] against [NvNotificationsPolicy] and the shared contract.
void validateNotificationRequest(NotificationRequest request) {
  validateNotificationId(request.id);
  if (request.title.contains('\u0000') || !_hasVisibleContent(request.title)) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'notification title must have visible content and no NUL bytes',
    );
  }
  if (request.body.contains('\u0000')) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'notification body must not contain NUL bytes',
    );
  }
  if (request.subtitle case final sub? when sub.contains('\u0000')) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'notification subtitle must not contain NUL bytes',
    );
  }
  if (request.tag case final tag?) {
    validateNotificationId(tag);
  }
  const maxActions = NvNotificationsPolicy.maxNotificationActionLabels;
  if (request.actionLabels.length > maxActions) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'notification actionLabels must contain at most $maxActions entries',
    );
  }
  for (final label in request.actionLabels) {
    if (label.contains('\u0000') || !_hasVisibleContent(label)) {
      throw DirectException(
        ModStatus.invalidArg.code,
        'notification action label must have visible content and no NUL bytes',
      );
    }
  }
}

/// Honest default adapter when no OS/Flutter notifications backend is bound.
final class UnsupportedNotificationsAdapter implements NotificationsPlatformAdapter {
  const UnsupportedNotificationsAdapter();

  Never _unsupported() => throw DirectException(
        ModStatus.unsupported.code,
        'no OS notifications adapter bound',
      );

  @override
  NotificationPermission checkPermissionSync() => _unsupported();

  @override
  Future<NotificationPermission> requestPermissionAsync() =>
      Future<NotificationPermission>.error(
        DirectException(ModStatus.unsupported.code, 'no OS notifications adapter bound'),
      );

  @override
  void scheduleOrShowSync(NotificationRequest request) => _unsupported();

  @override
  void cancelNotificationSync(String id) => _unsupported();

  @override
  void cancelAllSync() => _unsupported();

  @override
  List<NotificationEventRecord> pollEventsSync() => _unsupported();
}

/// Deterministic opt-in in-memory [NotificationsPlatformAdapter] for tests and headless VM runners.
final class InMemoryNotificationsAdapter implements NotificationsPlatformAdapter {
  InMemoryNotificationsAdapter({
    NotificationPermission initialPermission = NotificationPermission.notDetermined,
    NotificationPermission? requestPermissionResult = NotificationPermission.granted,
    this.asyncRequestPermissionHook,
  })  : _permission = initialPermission,
        _requestPermissionResult = requestPermissionResult;

  NotificationPermission _permission;
  NotificationPermission? _requestPermissionResult;
  final List<NotificationRequest> _active = <NotificationRequest>[];
  final List<NotificationRequest> _deliveredHistory = <NotificationRequest>[];
  final List<String> _cancelledIds = <String>[];
  int _cancelAllCount = 0;
  final Queue<NotificationEventRecord> _events = Queue<NotificationEventRecord>();

  /// Optional test hook overriding [requestPermissionAsync] (e.g. to inject latency for cancel tests).
  Future<NotificationPermission> Function(NotificationPermission current)? asyncRequestPermissionHook;

  NotificationPermission get permission => _permission;

  set permission(NotificationPermission value) {
    _permission = value;
  }

  NotificationPermission? get requestPermissionResult => _requestPermissionResult;

  set requestPermissionResult(NotificationPermission? value) {
    _requestPermissionResult = value;
  }

  /// Snapshot of currently active (undismissed, uncancelled) notifications.
  List<NotificationRequest> get activeNotifications => List<NotificationRequest>.unmodifiable(_active);

  /// Full chronological history of delivered notifications.
  List<NotificationRequest> get deliveredHistory =>
      List<NotificationRequest>.unmodifiable(_deliveredHistory);

  /// Identifiers passed to [cancelNotificationSync].
  List<String> get cancelledIds => List<String>.unmodifiable(_cancelledIds);

  /// Number of times [cancelAllSync] was invoked.
  int get cancelAllCount => _cancelAllCount;

  /// Current number of queued, undrained interaction events.
  int get pendingEventCount => _events.length;

  /// Simulates the user clicking notification [id] (optionally action button [actionIndex]).
  void simulateClick(String id, {int? actionIndex}) {
    validateNotificationId(id);
    _active.removeWhere((n) => n.id == id);
    _enqueueEvent(
      NotificationEventRecord(
        kind: NotificationEventKind.clicked,
        id: id,
        actionIndex: actionIndex,
      ),
    );
  }

  /// Simulates the user dismissing notification [id].
  void simulateDismiss(String id) {
    validateNotificationId(id);
    _active.removeWhere((n) => n.id == id);
    _enqueueEvent(
      NotificationEventRecord(
        kind: NotificationEventKind.dismissed,
        id: id,
        actionIndex: null,
      ),
    );
  }

  void _enqueueEvent(NotificationEventRecord record) {
    const cap = NvNotificationsPolicy.maxNotificationPendingEvents;
    while (_events.length >= cap) {
      _events.removeFirst();
    }
    _events.addLast(record);
  }

  @override
  NotificationPermission checkPermissionSync() => _permission;

  @override
  Future<NotificationPermission> requestPermissionAsync() {
    final hook = asyncRequestPermissionHook;
    if (hook != null) {
      return hook(_permission).then((next) {
        _permission = next;
        return next;
      });
    }
    if (_requestPermissionResult case final target?) {
      _permission = target;
    }
    return Future<NotificationPermission>.value(_permission);
  }

  @override
  void scheduleOrShowSync(NotificationRequest request) {
    validateNotificationRequest(request);
    if (_permission == NotificationPermission.denied) {
      throw DirectException(
        ModStatus.permissionDenied.code,
        'notifications permission denied',
      );
    }
    final idx = _active.indexWhere((n) => n.id == request.id);
    if (idx >= 0) {
      _active[idx] = request;
    } else {
      _active.add(request);
    }
    _deliveredHistory.add(request);
  }

  @override
  void cancelNotificationSync(String id) {
    validateNotificationId(id);
    _active.removeWhere((n) => n.id == id);
    _cancelledIds.add(id);
  }

  @override
  void cancelAllSync() {
    _active.clear();
    _cancelAllCount++;
  }

  @override
  List<NotificationEventRecord> pollEventsSync() {
    if (_events.isEmpty) {
      return const <NotificationEventRecord>[];
    }
    final out = _events.toList(growable: false);
    _events.clear();
    return out;
  }
}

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
      if (requestId != 0) {
        _pending.remove(requestId);
      }
      completer.completeError(err, st);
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
    validateNotificationRequest(request);
    _adapter.scheduleOrShowSync(request);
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
