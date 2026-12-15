/// Native-only `dart:ffi` Direct-First Hybrid FFI Notifications host leaf (`HybridNotificationsHost`).
library;

import 'dart:async';

import 'package:nativeview_host/ffi.dart' show NvDirectEventSink, NvSurfaceToken, nvSurfaceToken;
import 'package:nativeview_host/nativeview_host.dart';

import 'adapter.dart';
import 'notifications_hybrid.generated.dart';

export 'adapter.dart';

/// Dart Direct-FFI [HybridNotificationsHost] with `requestId`-tracked async cancellation.
///
/// Validates and sanitizes every argument against [NvNotificationsPolicy] before delegating to
/// the bound [NotificationsPlatformAdapter]. Once [attachEventSink] binds the runtime's
/// [NvDirectEventSink], the adapter's live events reach the runtime as `clicked`, `dismissed`,
/// `pushTokenChanged`, and `pushReceived` push events, so Rust UI does not have to poll.
class DartNotificationsHost extends HybridNotificationsHost {
  DartNotificationsHost({NotificationsPlatformAdapter? adapter})
      : _adapter = adapter ?? const UnsupportedNotificationsAdapter();

  static const int _maxCancelTombstones = 256;

  NotificationsPlatformAdapter _adapter;
  final Map<int, void Function(DirectException)> _pending = <int, void Function(DirectException)>{};
  final Set<int> _cancelledTombstones = <int>{};
  NvDirectEventSink? _sink;
  void Function(Object error, StackTrace stackTrace)? _onEventError;
  List<StreamSubscription<Object>> _forwarding = <StreamSubscription<Object>>[];
  int _forwardGen = 0;
  bool _disposed = false;

  NotificationsPlatformAdapter get adapter => _adapter;

  /// Replaces the underlying platform adapter (e.g. when binding or detaching a host). An attached
  /// event sink moves to the new adapter's live events.
  set adapter(NotificationsPlatformAdapter value) {
    if (identical(value, _adapter)) return;
    _adapter = value;
    if (_sink != null) _forward();
  }

  /// Whether a runtime event sink is attached.
  bool get hasEventSink => _sink != null;

  /// Forwards the adapter's live events to [sink] (e.g. `RuntimeApi.directEventSink`), broadcast to
  /// every surface, until [detachEventSink] or [dispose]. Attaching again replaces the previous
  /// sink. Live events that fail to decode, fail to encode, or that the sink rejects go to
  /// [onError] (dropped when `null`); the poll queues hold every event either way. When an adapter
  /// stream throws on subscribe, the sink is detached and the error rethrown.
  void attachEventSink(
    NvDirectEventSink sink, {
    void Function(Object error, StackTrace stackTrace)? onError,
  }) {
    if (_disposed) throw StateError('DartNotificationsHost has been disposed');
    _sink = sink;
    _onEventError = onError;
    _forward();
  }

  /// Stops forwarding live events; nothing reaches the previous sink afterwards.
  void detachEventSink() {
    _sink = null;
    _onEventError = null;
    _cancelForwarding();
  }

  /// Detaches the event sink for good; [attachEventSink] throws afterwards.
  void dispose() {
    _disposed = true;
    detachEventSink();
  }

  /// Ends the current forwarding generation: late events of its subscriptions are ignored.
  void _cancelForwarding() {
    _forwardGen++;
    final subs = _forwarding;
    _forwarding = <StreamSubscription<Object>>[];
    subs.forEach(_cancelQuietly);
  }

  /// A failing adapter `cancel` leaves nothing to clean up; keep it out of the zone's error handler.
  static void _cancelQuietly(StreamSubscription<Object> sub) {
    try {
      unawaited(sub.cancel().then<void>((_) {}, onError: (Object _) {}));
    } on Object catch (_) {}
  }

  /// (Re)subscribes to the current adapter's live events; one subscription per stream, so an event
  /// is emitted once however often the sink or adapter is swapped. A re-entrant detach, dispose, or
  /// re-attach while subscribing (an adapter stream calling back synchronously) ends this
  /// generation; its subscriptions are cancelled, never leaked.
  void _forward() {
    _cancelForwarding();
    final gen = _forwardGen;
    final subs = _forwarding;
    StreamSubscription<Object> pipe<E extends Object>(
      Stream<E> stream,
      int Function(NvDirectEventSink sink, NvSurfaceToken target, E event) emit,
    ) =>
        stream.listen(
          (event) {
            final sink = _sink;
            if (gen != _forwardGen || sink == null) return;
            final onError = _onEventError;
            try {
              final rc = emit(sink, nvSurfaceToken(), event);
              if (rc < 0) {
                onError?.call(DirectException(rc, 'event sink rejected ${event.runtimeType}'), StackTrace.current);
              }
            } on Object catch (error, st) {
              onError?.call(error, st);
            }
          },
          onError: (Object error, StackTrace st) {
            if (gen == _forwardGen) _onEventError?.call(error, st);
          },
        );
    final adapter = _adapter;
    final opens = <StreamSubscription<Object> Function()>[
      () => pipe(adapter.clicked, emitNotificationsClicked),
      () => pipe(adapter.dismissed, emitNotificationsDismissed),
      () => pipe(adapter.pushTokenChanged, emitNotificationsPushTokenChanged),
      () => pipe(adapter.pushReceived, emitNotificationsPushReceived),
    ];
    try {
      for (final open in opens) {
        final sub = open();
        if (gen != _forwardGen) {
          _cancelQuietly(sub);
          return;
        }
        subs.add(sub);
      }
    } on Object {
      // A throwing adapter stream: nothing is forwarded and the sink is detached.
      if (gen == _forwardGen) detachEventSink();
      rethrow;
    }
  }

  /// Number of currently in-flight async requests tracked by `requestId`.
  int get pendingRequestCount => _pending.length;

  /// Runs async [start] under [requestId] tracking: a pre-arrival [cancel] rejects immediately,
  /// a duplicate `requestId` supersedes the prior op, and a mid-flight [cancel] rejects the
  /// returned future while ignoring the late adapter completion.
  Future<T> _track<T>(int requestId, String what, Future<T> Function() start) {
    if (requestId != 0 && _cancelledTombstones.remove(requestId)) {
      return Future<T>.error(DirectException(ModStatus.cancelled.code, '$what cancelled'));
    }
    final completer = Completer<T>();
    void fail(DirectException err) {
      if (!completer.isCompleted) completer.completeError(err);
    }

    if (requestId != 0) {
      _pending.remove(requestId)?.call(
            DirectException(ModStatus.cancelled.code, 'superseded $what'),
          );
      _pending[requestId] = fail;
    }
    void settle(void Function() complete) {
      if (requestId != 0 && identical(_pending[requestId], fail)) {
        _pending.remove(requestId);
      }
      if (!completer.isCompleted) complete();
    }

    final Future<T> underlying;
    try {
      underlying = start();
    } on Object catch (err, st) {
      settle(() => completer.completeError(err, st));
      return completer.future;
    }
    unawaited(
      underlying.then(
        (value) => settle(() => completer.complete(value)),
        onError: (Object err, StackTrace st) => settle(() => completer.completeError(err, st)),
      ),
    );
    return completer.future;
  }

  @override
  NotificationsCapabilities capabilities(NvSurfaceToken surface) => _adapter.capabilitiesSync();

  @override
  NotificationPermission checkPermission(NvSurfaceToken surface) => _adapter.checkPermissionSync();

  @override
  Future<NotificationPermission> requestPermission(NvSurfaceToken surface, {int requestId = 0}) =>
      _track(requestId, 'notification permission request', _adapter.requestPermissionAsync);

  @override
  void scheduleOrShow(NvSurfaceToken surface, NotificationRequest request) =>
      _adapter.scheduleOrShowSync(sanitizeNotificationRequest(request));

  @override
  void cancelNotification(NvSurfaceToken surface, String id) {
    validateNotificationId(id);
    _adapter.cancelNotificationSync(id);
  }

  @override
  void cancelAll(NvSurfaceToken surface) => _adapter.cancelAllSync();

  @override
  void cancelAllPackage(NvSurfaceToken surface) => _adapter.cancelAllPackageSync();

  @override
  List<PendingNotificationInfo> listPending(NvSurfaceToken surface) => _adapter.listPendingSync();

  @override
  List<String> listDelivered(NvSurfaceToken surface) => _adapter.listDeliveredSync();

  @override
  void upsertChannel(NvSurfaceToken surface, NotificationChannelSpec channel) =>
      _adapter.upsertChannelSync(sanitizeNotificationChannel(channel));

  @override
  void deleteChannel(NvSurfaceToken surface, String channelId) {
    validateNotificationChannelId(channelId);
    _adapter.deleteChannelSync(channelId);
  }

  @override
  void setBadgeCount(NvSurfaceToken surface, int? count) {
    validateNotificationBadge(count);
    _adapter.setBadgeCountSync(count);
  }

  @override
  void setForegroundPresentation(NvSurfaceToken surface, ForegroundPresentation policy) =>
      _adapter.setForegroundPresentationSync(policy);

  @override
  Future<PushRegistration> registerPush(
    NvSurfaceToken surface,
    PushRegisterConfig config, {
    int requestId = 0,
  }) =>
      _track(requestId, 'push registration', () {
        validatePushRegisterConfig(config);
        return _adapter.registerPushAsync(config);
      });

  @override
  Future<void> unregisterPush(NvSurfaceToken surface, {int requestId = 0}) =>
      _track(requestId, 'push unregistration', _adapter.unregisterPushAsync);

  @override
  PushRegistration? currentPushRegistration(NvSurfaceToken surface) =>
      _adapter.currentPushRegistrationSync();

  @override
  List<NotificationEventRecord> pollEvents(NvSurfaceToken surface) => _adapter.pollEventsSync();

  @override
  List<PushMessageRecord> pollPushMessages(NvSurfaceToken surface) =>
      _adapter.pollPushMessagesSync();

  @override
  void cancel(int requestId) {
    if (requestId == 0) {
      return;
    }
    final active = _pending.remove(requestId);
    if (active != null) {
      active(DirectException(ModStatus.cancelled.code, 'notification request cancelled'));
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

  int get cancelAllPackageCount => memory.cancelAllPackageCount;

  List<NotificationRequest> get pendingNotifications => memory.pendingNotifications;

  List<NotificationChannelSpec> get channels => memory.channels;

  int? get badgeCount => memory.badgeCount;

  ForegroundPresentation get foregroundPresentation => memory.foregroundPresentation;

  void simulateClick(String id, {int? actionIndex}) =>
      memory.simulateClick(id, actionIndex: actionIndex);

  void simulateReply(String id, int actionIndex, String replyText) =>
      memory.simulateReply(id, actionIndex, replyText);

  bool simulateFirePending(String id) => memory.simulateFirePending(id);

  void simulatePushReceived(PushMessageRecord message) => memory.simulatePushReceived(message);

  void simulatePushTokenRotation(PushRegistration registration) =>
      memory.simulatePushTokenRotation(registration);

  void simulateDismiss(String id) => memory.simulateDismiss(id);
}

/// Typed Dart client facade over a [HybridNotificationsHost] bound to a surface token.
final class NotificationsClient {
  NotificationsClient(this.host, {NvSurfaceToken? surface}) : _surface = surface;

  final HybridNotificationsHost host;
  final NvSurfaceToken? _surface;

  NvSurfaceToken get _effectiveSurface => _surface ?? nvSurfaceToken();

  NotificationsCapabilities capabilities() => host.capabilities(_effectiveSurface);

  NotificationPermission checkPermission() => host.checkPermission(_effectiveSurface);

  Future<NotificationPermission> requestPermission({int requestId = 0}) =>
      host.requestPermission(_effectiveSurface, requestId: requestId);

  void scheduleOrShow(NotificationRequest request) =>
      host.scheduleOrShow(_effectiveSurface, request);

  void cancelNotification(String id) => host.cancelNotification(_effectiveSurface, id);

  void cancelAll() => host.cancelAll(_effectiveSurface);

  void cancelAllPackage() => host.cancelAllPackage(_effectiveSurface);

  List<PendingNotificationInfo> listPending() => host.listPending(_effectiveSurface);

  List<String> listDelivered() => host.listDelivered(_effectiveSurface);

  void upsertChannel(NotificationChannelSpec channel) =>
      host.upsertChannel(_effectiveSurface, channel);

  void deleteChannel(String channelId) => host.deleteChannel(_effectiveSurface, channelId);

  void setBadgeCount(int? count) => host.setBadgeCount(_effectiveSurface, count);

  void setForegroundPresentation(ForegroundPresentation policy) =>
      host.setForegroundPresentation(_effectiveSurface, policy);

  Future<PushRegistration> registerPush(PushRegisterConfig config, {int requestId = 0}) =>
      host.registerPush(_effectiveSurface, config, requestId: requestId);

  Future<void> unregisterPush({int requestId = 0}) =>
      host.unregisterPush(_effectiveSurface, requestId: requestId);

  PushRegistration? currentPushRegistration() => host.currentPushRegistration(_effectiveSurface);

  List<NotificationEventRecord> pollEvents() => host.pollEvents(_effectiveSurface);

  List<PushMessageRecord> pollPushMessages() => host.pollPushMessages(_effectiveSurface);

  void cancel(int requestId) => host.cancel(requestId);
}
