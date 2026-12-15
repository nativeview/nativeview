/// Deterministic, web-safe in-memory [NotificationsPlatformAdapter] mirroring the Rust
/// `MemoryNotifications` backend (scheduling, channels, badge, foreground policy, push, events).
library;

import 'dart:async';
import 'dart:collection';

import 'package:nativeview_host/nativeview_host.dart';

import 'adapter.dart';
import 'notifications_hybrid_types.generated.dart';
import 'nv_notifications_policy.generated.dart';

void _pushBounded<T>(Queue<T> queue, T value, int cap) {
  while (queue.length >= cap) {
    queue.removeFirst();
  }
  queue.addLast(value);
}

List<T> _drain<T>(Queue<T> queue) {
  if (queue.isEmpty) return List<T>.empty();
  final out = queue.toList(growable: false);
  queue.clear();
  return out;
}

bool _isScheduled(NotificationRequest req) =>
    req.trigger != null && req.trigger!.kind != NotificationTriggerKind.immediate;

/// Absolute next fire time, known only for `unixTimestampMs` triggers (`delaySeconds` is a
/// relative offset; calendar triggers depend on the device time zone).
int? _estimateNextFireMs(NotificationRequest req) => switch (req.trigger) {
      NotificationTrigger(kind: NotificationTriggerKind.unixTimestampMs, :final valueI64) => valueI64,
      _ => null,
    };

void _upsertById<T>(List<T> list, T value, String Function(T) id) {
  final idx = list.indexWhere((e) => id(e) == id(value));
  if (idx >= 0) {
    list[idx] = value;
  } else {
    list.add(value);
  }
}

/// Deterministic opt-in in-memory [NotificationsPlatformAdapter] for tests and headless runners.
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
  final List<NotificationRequest> _pending = <NotificationRequest>[];
  final List<NotificationRequest> _deliveredHistory = <NotificationRequest>[];
  final List<NotificationChannelSpec> _channels = <NotificationChannelSpec>[];
  final List<String> _cancelledIds = <String>[];
  int _cancelAllCount = 0;
  int _cancelAllPackageCount = 0;
  int? _badgeCount;
  final Queue<NotificationEventRecord> _events = Queue<NotificationEventRecord>();
  final Queue<PushMessageRecord> _pushMessages = Queue<PushMessageRecord>();
  PushRegistration? _pushRegistration;
  final StreamController<NotificationsClickedEvent> _clicked =
      StreamController<NotificationsClickedEvent>.broadcast();
  final StreamController<NotificationsDismissedEvent> _dismissed =
      StreamController<NotificationsDismissedEvent>.broadcast();
  final StreamController<NotificationsPushTokenChangedEvent> _tokens =
      StreamController<NotificationsPushTokenChangedEvent>.broadcast();
  final StreamController<NotificationsPushReceivedEvent> _pushes =
      StreamController<NotificationsPushReceivedEvent>.broadcast();

  /// Capabilities reported by [capabilitiesSync] (every feature on by default).
  NotificationsCapabilities capabilities = notificationsCapabilities(
    supportsScheduling: true,
    supportsRepeatingSchedule: true,
    supportsActionButtons: true,
    supportsInlineReply: true,
    supportsChannels: true,
    supportsAttachments: true,
    supportsAppBadge: true,
    supportsRemotePush: true,
    supportsSilentPush: true,
    supportsForegroundPolicy: true,
    maxActions: NvNotificationsPolicy.maxNotificationActions,
    maxAttachments: NvNotificationsPolicy.maxNotificationAttachments,
    pushTransport: PushTransportKind.custom,
    liveSurface: LiveSurfaceKind.userNotification,
    supportsLivePromoted: true,
    supportsLiveProgress: true,
    supportsLiveTimer: true,
  );

  /// Registration returned by the next [registerPushAsync].
  PushRegistration nextPushRegistration = const PushRegistration(
    transport: PushTransportKind.custom,
    token: 'memory-push-token-1',
    webPushP256dh: null,
    webPushAuth: null,
    sandbox: true,
  );

  /// Foreground presentation policy last set via [setForegroundPresentationSync].
  ForegroundPresentation foregroundPresentation = foregroundPresentationAll;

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

  /// Snapshot of currently active (delivered, undismissed, uncancelled) notifications.
  List<NotificationRequest> get activeNotifications => List<NotificationRequest>.unmodifiable(_active);

  /// Snapshot of scheduled, not-yet-delivered notifications.
  List<NotificationRequest> get pendingNotifications =>
      List<NotificationRequest>.unmodifiable(_pending);

  /// Full chronological history of delivered notifications.
  List<NotificationRequest> get deliveredHistory =>
      List<NotificationRequest>.unmodifiable(_deliveredHistory);

  /// Snapshot of channels created via [upsertChannelSync].
  List<NotificationChannelSpec> get channels => List<NotificationChannelSpec>.unmodifiable(_channels);

  /// Current app badge count (`null` when cleared).
  int? get badgeCount => _badgeCount;

  /// Identifiers passed to [cancelNotificationSync].
  List<String> get cancelledIds => List<String>.unmodifiable(_cancelledIds);

  /// Number of times owner-scoped [cancelAllSync] was invoked.
  int get cancelAllCount => _cancelAllCount;

  /// Number of times package-wide [cancelAllPackageSync] was invoked.
  int get cancelAllPackageCount => _cancelAllPackageCount;

  /// Current number of queued, undrained interaction events.
  int get pendingEventCount => _events.length;

  NotificationRequest? _takeActive(String id) {
    final idx = _active.indexWhere((n) => n.id == id);
    return idx < 0 ? null : _active.removeAt(idx);
  }

  void _enqueueInteraction(
    NotificationEventKind kind,
    String id,
    int? actionIndex, {
    String? replyText,
  }) {
    final request = _takeActive(id);
    final actions = request?.actions ?? const <NotificationAction>[];
    final action = actionIndex != null && actionIndex < actions.length ? actions[actionIndex] : null;
    final event = notificationEvent(
      kind,
      id,
      actionId: action?.id,
      actionIndex: actionIndex,
      replyText: replyText,
      url: request?.url,
      data: request?.data ?? const <NotificationDataEntry>[],
      // Body clicks open the app; untracked actions default to foreground like OS hosts.
      foreground: action?.foreground ?? true,
    );
    _pushBounded(_events, event, NvNotificationsPolicy.maxNotificationPendingEvents);
    _clicked.add(NotificationsClickedEvent(event: event));
  }

  static void _validateActionIndex(int actionIndex) {
    const maxActions = NvNotificationsPolicy.maxNotificationActions;
    if (actionIndex < 0 || actionIndex >= maxActions) {
      throw DirectException(
        ModStatus.invalidArg.code,
        'actionIndex $actionIndex must be in 0..<$maxActions',
      );
    }
  }

  /// Simulates the user clicking notification [id] (optionally action [actionIndex]); the event
  /// carries the matched action id and `foreground` flag, deep-link url, and metadata of the
  /// delivered request (body clicks are always foreground).
  void simulateClick(String id, {int? actionIndex}) {
    validateNotificationId(id);
    if (actionIndex != null) _validateActionIndex(actionIndex);
    _enqueueInteraction(NotificationEventKind.clicked, id, actionIndex);
  }

  /// Simulates the user submitting inline reply [replyText] from action [actionIndex] of [id]
  /// (`foreground` follows the text-input action, `false` by default).
  void simulateReply(String id, int actionIndex, String replyText) {
    validateNotificationId(id);
    _validateActionIndex(actionIndex);
    validateNotificationReply(replyText);
    _enqueueInteraction(
      NotificationEventKind.replied,
      id,
      actionIndex,
      replyText: sanitizeBody(replyText),
    );
  }

  /// Simulates the user dismissing notification [id].
  void simulateDismiss(String id) {
    validateNotificationId(id);
    _active.removeWhere((n) => n.id == id);
    _pushBounded(
      _events,
      notificationEvent(NotificationEventKind.dismissed, id),
      NvNotificationsPolicy.maxNotificationPendingEvents,
    );
    _dismissed.add(NotificationsDismissedEvent(id: id));
  }

  /// Delivers scheduled notification [id] now; returns `false` when no such pending entry exists.
  /// Repeating schedules stay pending.
  bool simulateFirePending(String id) {
    validateNotificationId(id);
    final idx = _pending.indexWhere((n) => n.id == id);
    if (idx < 0) return false;
    final req = _pending[idx];
    if (req.trigger?.repeats != true) _pending.removeAt(idx);
    _upsertById(_active, req, (n) => n.id);
    _deliveredHistory.add(req);
    return true;
  }

  /// Simulates an inbound remote push message.
  void simulatePushReceived(PushMessageRecord message) {
    validatePushMessage(message);
    _pushBounded(_pushMessages, message, NvNotificationsPolicy.maxNotificationPendingEvents);
    _pushes.add(NotificationsPushReceivedEvent(message: message));
  }

  /// Simulates a remote push token rotation.
  void simulatePushTokenRotation(PushRegistration registration) {
    validatePushRegistration(registration);
    _setRegistration(registration);
  }

  /// Stores [registration] and reports it on [pushTokenChanged] when it differs from the current
  /// one, like the OS hosts do on registration and rotation.
  void _setRegistration(PushRegistration registration) {
    final current = _pushRegistration;
    final changed = current == null || !samePushRegistration(current, registration);
    _pushRegistration = registration;
    if (changed) _tokens.add(NotificationsPushTokenChangedEvent(registration: registration));
  }

  @override
  NotificationsCapabilities capabilitiesSync() => capabilities;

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
    final clean = sanitizeNotificationRequest(request);
    if (_permission == NotificationPermission.denied) {
      throw DirectException(ModStatus.permissionDenied.code, 'notifications permission denied');
    }
    if (clean.badge case final badge?) {
      _badgeCount = badge > 0 ? badge : null;
    }
    if (_isScheduled(clean)) {
      _active.removeWhere((n) => n.id == clean.id);
      final idx = _pending.indexWhere((n) => n.id == clean.id);
      if (idx >= 0) {
        _pending[idx] = clean;
      } else {
        if (_pending.length >= NvNotificationsPolicy.maxNotificationPendingList) {
          _pending.removeAt(0);
        }
        _pending.add(clean);
      }
    } else {
      if (clean.live case final live?) {
        final idx = _active.indexWhere((n) => n.id == clean.id);
        if (idx >= 0) {
          final prevLive = _active[idx].live;
          if (prevLive != null && live.rev < prevLive.rev) return;
        }
      }
      _pending.removeWhere((n) => n.id == clean.id);
      _upsertById(_active, clean, (n) => n.id);
      _deliveredHistory.add(clean);
    }
  }

  @override
  void cancelNotificationSync(String id) {
    validateNotificationId(id);
    _active.removeWhere((n) => n.id == id);
    _pending.removeWhere((n) => n.id == id);
    _cancelledIds.add(id);
  }

  @override
  void cancelAllSync() {
    _active.clear();
    _pending.clear();
    _cancelAllCount++;
  }

  @override
  void cancelAllPackageSync() {
    _active.clear();
    _pending.clear();
    _cancelAllPackageCount++;
  }

  @override
  List<PendingNotificationInfo> listPendingSync() => List<PendingNotificationInfo>.unmodifiable(
        _pending.map(
          (req) => PendingNotificationInfo(
            id: req.id,
            title: req.title,
            channelId: req.channelId,
            nextFireUnixMs: _estimateNextFireMs(req),
            repeats: req.trigger?.repeats ?? false,
          ),
        ),
      );

  @override
  List<String> listDeliveredSync() => List<String>.unmodifiable(_active.map((n) => n.id));

  @override
  void upsertChannelSync(NotificationChannelSpec channel) =>
      _upsertById(_channels, sanitizeNotificationChannel(channel), (c) => c.id);

  @override
  void deleteChannelSync(String channelId) {
    validateNotificationChannelId(channelId);
    _channels.removeWhere((c) => c.id == channelId);
  }

  @override
  void setBadgeCountSync(int? count) {
    validateNotificationBadge(count);
    _badgeCount = (count ?? 0) > 0 ? count : null;
  }

  @override
  void setForegroundPresentationSync(ForegroundPresentation policy) {
    foregroundPresentation = policy;
  }

  @override
  Future<PushRegistration> registerPushAsync(PushRegisterConfig config) async {
    validatePushRegisterConfig(config);
    _setRegistration(nextPushRegistration);
    return nextPushRegistration;
  }

  @override
  Future<void> unregisterPushAsync() async {
    _pushRegistration = null;
  }

  @override
  PushRegistration? currentPushRegistrationSync() => _pushRegistration;

  @override
  List<NotificationEventRecord> pollEventsSync() => _drain(_events);

  @override
  List<PushMessageRecord> pollPushMessagesSync() => _drain(_pushMessages);

  @override
  Stream<NotificationsClickedEvent> get clicked => _clicked.stream;

  @override
  Stream<NotificationsDismissedEvent> get dismissed => _dismissed.stream;

  /// Registrations and rotations; each new listener first receives the current registration.
  @override
  Stream<NotificationsPushTokenChangedEvent> get pushTokenChanged =>
      retainedPushTokenStream(() => _pushRegistration, _tokens.stream);

  @override
  Stream<NotificationsPushReceivedEvent> get pushReceived => _pushes.stream;
}
