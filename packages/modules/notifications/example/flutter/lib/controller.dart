import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_flutter/nativeview_notifications_flutter.dart';

import 'presets.dart';

/// Backend driving the showcase.
enum NotificationsDriverMode {
  nativePlugin('Native plugin'),
  inMemorySimulator('In-memory simulator');

  const NotificationsDriverMode(this.label);

  final String label;
}

/// One rendered line of the live event log.
final class LoggedNotificationEvent {
  const LoggedNotificationEvent({required this.sequence, required this.title, required this.details});

  final int sequence;
  final String title;
  final List<String> details;

  String get summary => details.isEmpty ? title : '$title · ${details.join(' · ')}';

  static String _data(List<NotificationDataEntry> data) =>
      'data ${data.map((e) => '${e.key}=${e.value}').join(', ')}';

  factory LoggedNotificationEvent.interaction(int sequence, NotificationEventRecord e) {
    final verb = switch (e.kind) {
      NotificationEventKind.clicked => 'Clicked',
      NotificationEventKind.replied => 'Replied',
      NotificationEventKind.dismissed => 'Dismissed',
    };
    return LoggedNotificationEvent(sequence: sequence, title: '$verb ${e.id}', details: <String>[
      if (e.actionId != null) 'action ${e.actionId}${e.actionIndex != null ? ' (#${e.actionIndex})' : ''}',
      if (e.replyText != null) 'reply "${e.replyText}"',
      if (e.url != null) 'url ${e.url}',
      if (e.data.isNotEmpty) _data(e.data),
      if (!e.foreground && e.kind != NotificationEventKind.dismissed) 'background',
      if (e.isRemote) 'remote',
    ]);
  }

  factory LoggedNotificationEvent.push(int sequence, PushMessageRecord m) =>
      LoggedNotificationEvent(sequence: sequence, title: 'Push ${m.id}', details: <String>[
        if (m.title != null) 'title "${m.title}"',
        if (m.silent) 'silent',
        if (m.url != null) 'url ${m.url}',
        if (m.data.isNotEmpty) _data(m.data),
      ]);

  factory LoggedNotificationEvent.token(int sequence, PushRegistration r) => LoggedNotificationEvent(
        sequence: sequence,
        title: 'Push token (${transportLabel(r.transport)})',
        details: <String>[r.token.length > 16 ? '${r.token.substring(0, 16)}…' : r.token],
      );
}

String formatNotificationsError(Object error) =>
    error is DirectException ? 'Error (${error.statusCode}): ${error.message}' : '$error';

/// [ChangeNotifier] driving the showcase through [FlutterNotificationsAdapter]'s async API.
///
/// Interaction and push events are drained with `pollEvents` / `pollPushMessages`; the event
/// streams only wake that drain up, so each record is logged exactly once.
final class NotificationsShowcaseController extends ChangeNotifier {
  NotificationsShowcaseController({
    FlutterNotificationsAdapter? native,
    InMemoryNotificationsAdapter? simulator,
    NotificationsDriverMode initialMode = NotificationsDriverMode.nativePlugin,
  })  : memory = simulator ?? InMemoryNotificationsAdapter(),
        _native = native ?? FlutterNotificationsAdapter(),
        _mode = initialMode {
    _simulated = FlutterNotificationsAdapter(fallback: memory, platformOverride: TargetPlatform.linux);
    _subscribe();
  }

  /// Backing store of the in-memory simulator.
  final InMemoryNotificationsAdapter memory;
  final FlutterNotificationsAdapter _native;
  late final FlutterNotificationsAdapter _simulated;
  final List<StreamSubscription<Object>> _subscriptions = <StreamSubscription<Object>>[];

  NotificationsDriverMode _mode;
  NotificationsCapabilities _capabilities = notificationsCapabilities();
  NotificationPermission _permission = NotificationPermission.notDetermined;
  List<PendingNotificationInfo> _pending = const <PendingNotificationInfo>[];
  List<String> _delivered = const <String>[];
  PushRegistration? _registration;
  ForegroundPresentation _presentation = foregroundPresentationAll;
  bool _channelCreated = false;
  int? _badge;
  final List<LoggedNotificationEvent> _log = <LoggedNotificationEvent>[];
  int _nextSequence = 1;
  String _lastOperation = 'Ready';
  String? _lastError;
  bool _disposed = false;

  NotificationsDriverMode get driverMode => _mode;
  bool get isSimulator => _mode == NotificationsDriverMode.inMemorySimulator;
  FlutterNotificationsAdapter get adapter => isSimulator ? _simulated : _native;
  NotificationsCapabilities get capabilities => _capabilities;
  NotificationPermission get permission => _permission;
  List<PendingNotificationInfo> get pending => _pending;
  List<String> get delivered => _delivered;
  PushRegistration? get registration => _registration;
  ForegroundPresentation get presentation => _presentation;
  bool get channelCreated => _channelCreated;
  int? get badge => _badge;
  List<LoggedNotificationEvent> get eventLog => List<LoggedNotificationEvent>.unmodifiable(_log);
  String get lastOperation => _lastOperation;
  String? get lastError => _lastError;

  void _subscribe() {
    void drainEvents(Object _) => unawaited(_drainQuietly());
    _subscriptions.addAll(<StreamSubscription<Object>>[
      _native.clicked.listen(drainEvents, onError: _onStreamError),
      _native.dismissed.listen(drainEvents, onError: _onStreamError),
      _native.pushReceived.listen(drainEvents, onError: _onStreamError),
      _native.pushTokenChanged.listen((e) {
        if (isSimulator) return;
        _registration = e.registration;
        _append((seq) => LoggedNotificationEvent.token(seq, e.registration));
        _notify();
      }, onError: _onStreamError),
    ]);
  }

  void _onStreamError(Object error) {
    _lastError = formatNotificationsError(error);
    _notify();
  }

  void _notify() {
    if (!_disposed) notifyListeners();
  }

  void _append(LoggedNotificationEvent Function(int sequence) entry) {
    _log.insert(0, entry(_nextSequence++));
    const cap = NvNotificationsPolicy.maxNotificationPendingEvents;
    if (_log.length > cap) _log.removeRange(cap, _log.length);
  }

  /// Runs [op], recording [label] or the error, then notifies listeners.
  Future<void> _run(String label, Future<void> Function() op) async {
    try {
      await op();
      if (_disposed) return;
      _lastOperation = label;
      _lastError = null;
    } on Object catch (err) {
      if (_disposed) return;
      _lastOperation = '$label failed';
      _lastError = formatNotificationsError(err);
    }
    _notify();
  }

  /// Reloads capabilities, permission, push registration, pending and delivered lists, and drains
  /// events queued while the app was not listening (for example the tap that launched it).
  Future<void> refresh() => _run('Refreshed', () async {
        _capabilities = await adapter.capabilitiesAsync();
        _permission = await adapter.checkPermissionAsync();
        _registration = await adapter.currentPushRegistrationAsync();
        await _reloadLists();
        await _drain();
      });

  Future<void> _reloadLists() async {
    _pending = await adapter.listPendingAsync();
    _delivered = await adapter.listDeliveredAsync();
  }

  Future<void> _drain() async => _logDrained(
        await adapter.pollEventsAsync(),
        await adapter.pollPushMessagesAsync(),
      );

  void _logDrained(List<NotificationEventRecord> events, List<PushMessageRecord> pushes) {
    for (final e in events) {
      _append((seq) => LoggedNotificationEvent.interaction(seq, e));
    }
    for (final m in pushes) {
      _append((seq) => LoggedNotificationEvent.push(seq, m));
    }
  }

  /// Stream-triggered drain of the native plugin. Pinned to [_native]: a mode switch while it is
  /// awaiting must not apply native lists to the simulator view (drained records are still logged,
  /// the native queue already handed them over).
  Future<void> _drainQuietly() async {
    if (isSimulator || _disposed) return;
    final native = _native;
    try {
      final events = await native.pollEventsAsync();
      final pushes = await native.pollPushMessagesAsync();
      final pending = await native.listPendingAsync();
      final delivered = await native.listDeliveredAsync();
      if (_disposed) return;
      _logDrained(events, pushes);
      if (!isSimulator) {
        _pending = pending;
        _delivered = delivered;
      }
    } on Object catch (err) {
      if (_disposed) return;
      _lastError = formatNotificationsError(err);
    }
    _notify();
  }

  Future<void> switchDriverMode(NotificationsDriverMode mode) async {
    if (_mode == mode) return;
    _mode = mode;
    _channelCreated = false;
    _badge = null;
    _presentation = foregroundPresentationAll;
    await refresh();
  }

  Future<void> requestPermission() => _run('Requested permission', () async {
        _permission = await adapter.requestPermissionAsync();
      });

  /// Validates [request] with the shared policy without sending it.
  bool validateDraft(NotificationRequest request) {
    try {
      validateNotificationRequest(request);
      _lastOperation = 'Validation OK';
      _lastError = null;
      return true;
    } on DirectException catch (err) {
      _lastOperation = 'Validation rejected';
      _lastError = formatNotificationsError(err);
      return false;
    } finally {
      _notify();
    }
  }

  /// Shows [request] now, or schedules it when it carries a trigger.
  Future<void> send(NotificationRequest request) =>
      _run(request.trigger == null ? 'Sent ${request.id}' : 'Scheduled ${request.id}', () async {
        await adapter.scheduleOrShowAsync(request);
        await _reloadLists();
      });

  Future<void> cancel(String id) => _run('Cancelled $id', () async {
        await adapter.cancelNotificationAsync(id);
        await _reloadLists();
      });

  Future<void> cancelAll() => _run('Cancelled all', () async {
        await adapter.cancelAllAsync();
        await _reloadLists();
      });

  Future<void> reloadLists() => _run('Reloaded lists', _reloadLists);

  Future<void> createChannel() => _run('Created channel $kShowcaseChannelId', () async {
        await adapter.upsertChannelAsync(notificationChannel(
          kShowcaseChannelId,
          'Showcase updates',
          description: 'Notifications sent from the NativeView showcase',
          urgency: NotificationUrgency.critical,
        ));
        _channelCreated = true;
      });

  Future<void> deleteChannel() => _run('Deleted channel $kShowcaseChannelId', () async {
        await adapter.deleteChannelAsync(kShowcaseChannelId);
        _channelCreated = false;
      });

  Future<void> setBadge(int? count) => _run(count == null ? 'Cleared badge' : 'Badge $count', () async {
        await adapter.setBadgeCountAsync(count);
        _badge = count;
      });

  Future<void> setPresentation(ForegroundPresentation policy) =>
      _run('Updated foreground presentation', () async {
        await adapter.setForegroundPresentationAsync(policy);
        _presentation = policy;
      });

  Future<void> registerPush() => _run('Registered for push', () async {
        _registration = await adapter.registerPushAsync(pushRegisterConfig());
      });

  Future<void> unregisterPush() => _run('Unregistered from push', () async {
        await adapter.unregisterPushAsync();
        _registration = null;
      });

  Future<void> pollEvents() => _run('Polled events', () async {
        await _drain();
        await _reloadLists();
      });

  /// Simulator only: replays a user interaction or inbound push, then drains it.
  Future<void> simulate(void Function(InMemoryNotificationsAdapter memory) interaction) =>
      _run('Simulated event', () async {
        interaction(memory);
        await _drain();
        await _reloadLists();
      });

  void clearEventLog() {
    _log.clear();
    _notify();
  }

  @override
  void dispose() {
    _disposed = true;
    for (final sub in _subscriptions) {
      unawaited(sub.cancel());
    }
    super.dispose();
  }
}
