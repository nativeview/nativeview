import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_flutter/nativeview_notifications_flutter.dart';

/// Preset notification payloads for one-tap delivery in the Flutter showcase.
final class NotificationShowcasePreset {
  const NotificationShowcasePreset({
    required this.keyName,
    required this.label,
    required this.request,
    this.delaySeconds = 0,
  });

  final String keyName;
  final String label;
  final NotificationRequest request;
  final int delaySeconds;
}

/// Curated presets covering normal, critical, silent, multi-action, and delayed delivery.
const List<NotificationShowcasePreset> kNotificationShowcasePresets = <NotificationShowcasePreset>[
  NotificationShowcasePreset(
    keyName: 'preset-normal',
    label: 'Normal',
    request: NotificationRequest(
      id: 'notif-normal',
      title: 'Build Finished',
      body: 'Workspace compilation succeeded with 0 warnings.',
      subtitle: 'CI Runner',
      tag: 'builds',
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: <String>[],
    ),
  ),
  NotificationShowcasePreset(
    keyName: 'preset-critical',
    label: 'Critical',
    request: NotificationRequest(
      id: 'notif-critical',
      title: 'Deployment Alert',
      body: 'Canary error rate crossed threshold on cluster eu-west.',
      subtitle: 'Production',
      tag: 'alerts',
      urgency: NotificationUrgency.critical,
      silent: false,
      actionLabels: <String>[],
    ),
  ),
  NotificationShowcasePreset(
    keyName: 'preset-silent',
    label: 'Silent',
    request: NotificationRequest(
      id: 'notif-silent',
      title: 'Background Sync',
      body: 'Synced 14 offline records silently.',
      subtitle: 'Sync',
      tag: 'sync',
      urgency: NotificationUrgency.low,
      silent: true,
      actionLabels: <String>[],
    ),
  ),
  NotificationShowcasePreset(
    keyName: 'preset-actions',
    label: 'With Actions',
    request: NotificationRequest(
      id: 'notif-actions',
      title: 'New Review Comment',
      body: 'Alex commented on PR #412: Looks good to merge.',
      subtitle: 'Code Review',
      tag: 'reviews',
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: <String>['Reply', 'Approve', 'Open Diff', 'Mute'],
    ),
  ),
  NotificationShowcasePreset(
    keyName: 'preset-delayed',
    label: 'Delayed (2s)',
    request: NotificationRequest(
      id: 'notif-delayed',
      title: 'Scheduled Reminder',
      body: 'Delivered after a 2-second delay.',
      subtitle: 'Timer',
      tag: 'reminders',
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: <String>['Snooze', 'Done'],
    ),
    delaySeconds: 2,
  ),
];

/// Sequenced live event log item backed by a real [NotificationEventRecord].
final class LoggedNotificationEvent {
  const LoggedNotificationEvent({
    required this.sequence,
    required this.record,
  });

  final int sequence;
  final NotificationEventRecord record;

  String get summary => switch (record.kind) {
        NotificationEventKind.clicked when record.actionIndex != null =>
          'Clicked ${record.id} (action #${record.actionIndex})',
        NotificationEventKind.clicked => 'Clicked ${record.id}',
        NotificationEventKind.dismissed => 'Dismissed ${record.id}',
      };
}

/// Human-readable display label for [NotificationPermission].
String permissionLabel(NotificationPermission permission) => switch (permission) {
      NotificationPermission.notDetermined => 'Not Determined',
      NotificationPermission.denied => 'Denied',
      NotificationPermission.granted => 'Granted',
      NotificationPermission.provisional => 'Provisional',
    };

/// Human-readable display label for [NotificationUrgency].
String urgencyLabel(NotificationUrgency urgency) => switch (urgency) {
      NotificationUrgency.low => 'Low',
      NotificationUrgency.normal => 'Normal',
      NotificationUrgency.critical => 'Critical',
    };

/// Formats [DirectException] and unexpected errors for display in the UI status banner.
String formatNotificationsError(Object error) {
  if (error is DirectException) {
    return 'Error (${error.statusCode}): ${error.message}';
  }
  return error.toString();
}

/// Testable [ChangeNotifier] driving the Flutter notifications showcase over
/// [FlutterNotificationsAdapter] and [NotificationsPlatformAdapter].
final class NotificationsShowcaseController extends ChangeNotifier {
  NotificationsShowcaseController({
    NotificationsPlatformAdapter? adapter,
    InMemoryNotificationsAdapter? simulationFallback,
  }) : _simulationFallback = simulationFallback {
    if (adapter != null) {
      _adapter = adapter;
    } else {
      final fallback = simulationFallback ?? InMemoryNotificationsAdapter();
      _simulationFallback = fallback;
      _adapter = FlutterNotificationsAdapter(fallback: fallback);
    }
  }

  late final NotificationsPlatformAdapter _adapter;
  InMemoryNotificationsAdapter? _simulationFallback;

  NotificationPermission _permission = NotificationPermission.notDetermined;
  final List<NotificationRequest> _activeNotifications = <NotificationRequest>[];
  final List<String> _pendingDelayedIds = <String>[];
  final Map<String, Timer> _scheduledTimers = <String, Timer>{};
  final List<LoggedNotificationEvent> _eventLog = <LoggedNotificationEvent>[];

  int _deliveredCount = 0;
  int _nextEventSequence = 1;
  String _lastOperation = 'Ready';
  String? _lastError;
  bool _disposed = false;

  NotificationsPlatformAdapter get adapter => _adapter;

  /// Returns an [InMemoryNotificationsAdapter] when simulation controls are available.
  InMemoryNotificationsAdapter? get simulator =>
      _adapter is InMemoryNotificationsAdapter ? _adapter : _simulationFallback;

  NotificationPermission get permission => _permission;
  List<NotificationRequest> get activeNotifications =>
      List<NotificationRequest>.unmodifiable(_activeNotifications);
  List<String> get pendingDelayedIds => List<String>.unmodifiable(_pendingDelayedIds);
  List<LoggedNotificationEvent> get eventLog => List<LoggedNotificationEvent>.unmodifiable(_eventLog);
  int get deliveredCount => _deliveredCount;
  String get lastOperation => _lastOperation;
  String? get lastError => _lastError;

  /// Queries OS notification permission via [FlutterNotificationsAdapter.checkPermissionAsync] or
  /// [NotificationsPlatformAdapter.checkPermissionSync].
  Future<void> checkPermission() async {
    try {
      final perm = _adapter is FlutterNotificationsAdapter
          ? await _adapter.checkPermissionAsync()
          : _adapter.checkPermissionSync();
      if (_disposed) return;
      _permission = perm;
      _lastOperation = 'Checked Permission';
      _lastError = null;
    } on Object catch (err) {
      if (_disposed) return;
      _lastOperation = 'Check Permission Failed';
      _lastError = formatNotificationsError(err);
    }
    notifyListeners();
  }

  /// Requests notification permission asynchronously.
  Future<void> requestPermission() async {
    try {
      final perm = await _adapter.requestPermissionAsync();
      if (_disposed) return;
      _permission = perm;
      _lastOperation = 'Requested Permission';
      _lastError = null;
    } on Object catch (err) {
      if (_disposed) return;
      _lastOperation = 'Request Permission Failed';
      _lastError = formatNotificationsError(err);
    }
    notifyListeners();
  }

  /// Validates [request] against [NvNotificationsPolicy] via [validateNotificationRequest]
  /// without dispatching to the host.
  bool validateDraft(NotificationRequest request) {
    try {
      validateNotificationRequest(request);
      _lastOperation = 'Validation OK';
      _lastError = null;
      notifyListeners();
      return true;
    } on Object catch (err) {
      _lastOperation = 'Validation Rejected';
      _lastError = formatNotificationsError(err);
      notifyListeners();
      return false;
    }
  }

  /// Validates and delivers [request] immediately (`delaySeconds <= 0`) or schedules it after
  /// [delaySeconds] using a tracked [Timer] cancelled cleanly on cancel/dispose.
  Future<void> scheduleOrShow(NotificationRequest request, {int delaySeconds = 0}) async {
    try {
      validateNotificationRequest(request);
    } on Object catch (err) {
      _lastOperation = 'Validation Rejected';
      _lastError = formatNotificationsError(err);
      notifyListeners();
      return;
    }

    if (delaySeconds > 0) {
      _cancelPendingTimer(request.id);
      _pendingDelayedIds.add(request.id);
      _lastOperation = 'Scheduled ${request.id} (+${delaySeconds}s)';
      _lastError = null;
      _scheduledTimers[request.id] = Timer(Duration(seconds: delaySeconds), () {
        _scheduledTimers.remove(request.id);
        _pendingDelayedIds.remove(request.id);
        if (_disposed) return;
        unawaited(_deliverNow(request));
      });
      notifyListeners();
      return;
    }

    await _deliverNow(request);
  }

  Future<void> _deliverNow(NotificationRequest request) async {
    _cancelPendingTimer(request.id);
    try {
      final clean = sanitizeNotificationRequest(request);
      if (_adapter is FlutterNotificationsAdapter) {
        await _adapter.scheduleOrShowAsync(clean);
      } else {
        _adapter.scheduleOrShowSync(clean);
      }
      if (_disposed) return;
      final existingIdx = _activeNotifications.indexWhere((n) => n.id == clean.id);
      if (existingIdx >= 0) {
        _activeNotifications[existingIdx] = clean;
      } else {
        _activeNotifications.add(clean);
      }
      _deliveredCount += 1;
      _lastOperation = 'Sent ${clean.id}';
      _lastError = null;
    } on Object catch (err) {
      if (_disposed) return;
      _lastOperation = 'Send Failed';
      _lastError = formatNotificationsError(err);
    }
    notifyListeners();
  }

  /// Cancels any pending scheduled timer and/or active host notification for [id].
  Future<void> cancelNotification(String id) async {
    try {
      validateNotificationId(id);
    } on Object catch (err) {
      _lastOperation = 'Cancel Rejected';
      _lastError = formatNotificationsError(err);
      notifyListeners();
      return;
    }

    final hadTimer = _cancelPendingTimer(id);
    final wasActive = _activeNotifications.any((n) => n.id == id);
    if (hadTimer && !wasActive) {
      _lastOperation = 'Cancelled Scheduled $id';
      _lastError = null;
      notifyListeners();
      return;
    }

    try {
      if (_adapter is FlutterNotificationsAdapter) {
        await _adapter.cancelNotificationAsync(id);
      } else {
        _adapter.cancelNotificationSync(id);
      }
      if (_disposed) return;
      _activeNotifications.removeWhere((n) => n.id == id);
      _lastOperation = 'Cancelled $id';
      _lastError = null;
    } on Object catch (err) {
      if (_disposed) return;
      _lastOperation = 'Cancel Failed';
      _lastError = formatNotificationsError(err);
    }
    notifyListeners();
  }

  /// Cancels all pending scheduled timers and invokes `cancelAll` on the host adapter.
  Future<void> cancelAll() async {
    _cancelAllTimers();
    try {
      if (_adapter is FlutterNotificationsAdapter) {
        await _adapter.cancelAllAsync();
      } else {
        _adapter.cancelAllSync();
      }
      if (_disposed) return;
      _activeNotifications.clear();
      _lastOperation = 'Cancelled All';
      _lastError = null;
    } on Object catch (err) {
      if (_disposed) return;
      _lastOperation = 'Cancel All Failed';
      _lastError = formatNotificationsError(err);
    }
    notifyListeners();
  }

  /// Atomically drains queued click and dismiss events into [eventLog].
  Future<void> pollEvents() async {
    try {
      final drained = _adapter is FlutterNotificationsAdapter
          ? await _adapter.pollEventsAsync()
          : _adapter.pollEventsSync();
      if (_disposed) return;
      for (final rec in drained) {
        _activeNotifications.removeWhere((n) => n.id == rec.id);
        _eventLog.insert(
          0,
          LoggedNotificationEvent(sequence: _nextEventSequence++, record: rec),
        );
      }
      const cap = NvNotificationsPolicy.maxNotificationPendingEvents;
      if (_eventLog.length > cap) {
        _eventLog.removeRange(cap, _eventLog.length);
      }
      _lastOperation =
          drained.isEmpty ? 'Polled Events (0)' : 'Polled ${drained.length} Event(s)';
      _lastError = null;
    } on Object catch (err) {
      if (_disposed) return;
      _lastOperation = 'Poll Events Failed';
      _lastError = formatNotificationsError(err);
    }
    notifyListeners();
  }

  /// Simulates a click or dismiss event on the fallback [InMemoryNotificationsAdapter], then polls.
  Future<void> simulateAndPoll({
    required String id,
    required NotificationEventKind kind,
    int? actionIndex,
  }) async {
    final sim = simulator;
    if (sim == null) {
      _lastError = 'No in-memory simulator available on this adapter.';
      notifyListeners();
      return;
    }
    try {
      switch (kind) {
        case NotificationEventKind.clicked:
          sim.simulateClick(id, actionIndex: actionIndex);
        case NotificationEventKind.dismissed:
          sim.simulateDismiss(id);
      }
      await pollEvents();
    } on Object catch (err) {
      _lastOperation = 'Simulate Event Failed';
      _lastError = formatNotificationsError(err);
      notifyListeners();
    }
  }

  /// Clears rendered entries in [eventLog].
  void clearEventLog() {
    _eventLog.clear();
    notifyListeners();
  }

  bool _cancelPendingTimer(String id) {
    final timer = _scheduledTimers.remove(id);
    if (timer != null) {
      timer.cancel();
      _pendingDelayedIds.remove(id);
      return true;
    }
    return false;
  }

  void _cancelAllTimers() {
    for (final timer in _scheduledTimers.values) {
      timer.cancel();
    }
    _scheduledTimers.clear();
    _pendingDelayedIds.clear();
  }

  @override
  void dispose() {
    _disposed = true;
    _cancelAllTimers();
    super.dispose();
  }
}
