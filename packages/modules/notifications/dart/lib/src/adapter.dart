/// Web-safe (zero `dart:ffi`) Notifications platform adapter, policy validation/sanitization,
/// and deterministic in-memory adapter.
library;

import 'dart:async';
import 'dart:collection';
import 'dart:convert';

import 'package:nativeview_host/nativeview_host.dart';

import 'notifications_hybrid_types.generated.dart';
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

bool _isAsciiControl(int cp) => cp < 0x20 || cp == 0x7F;

bool _isBodyDisallowedControl(int cp) => (cp < 0x20 && cp != 0x0A && cp != 0x09) || cp == 0x7F;

bool _isUnicodeControl(int cp) => cp <= 0x001F || (cp >= 0x007F && cp <= 0x009F);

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

bool _isUnicodeWhitespace(int cp) =>
    (cp >= 0x0009 && cp <= 0x000D) ||
    cp == 0x0020 ||
    cp == 0x0085 ||
    cp == 0x00A0 ||
    cp == 0x1680 ||
    (cp >= 0x2000 && cp <= 0x200A) ||
    cp == 0x2028 ||
    cp == 0x2029 ||
    cp == 0x202F ||
    cp == 0x205F ||
    cp == 0x3000;

bool _hasVisibleContent(String value) {
  for (final cp in value.runes) {
    if (_isUnicodeControl(cp) ||
        _isUnicodeWhitespace(cp) ||
        _isDisallowedControlOrBidi(cp) ||
        _isZeroWidthInvisible(cp)) {
      continue;
    }
    return true;
  }
  return false;
}

String _sanitizeText(String input, {required bool allowBodyBreaks}) {
  var dirty = false;
  for (final cp in input.runes) {
    final drop = cp < 0x80
        ? (allowBodyBreaks ? _isBodyDisallowedControl(cp) : _isAsciiControl(cp))
        : _isDisallowedControlOrBidi(cp);
    if (drop) {
      dirty = true;
      break;
    }
  }
  if (!dirty) return input;
  final buf = StringBuffer();
  for (final cp in input.runes) {
    final drop = cp < 0x80
        ? (allowBodyBreaks ? _isBodyDisallowedControl(cp) : _isAsciiControl(cp))
        : _isDisallowedControlOrBidi(cp);
    if (!drop) {
      buf.writeCharCode(cp);
    }
  }
  return buf.toString();
}

void _validateIdentifier(String value, int maxBytes, String label) {
  if (value.isEmpty || utf8.encode(value).length > maxBytes) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'notification $label must be 1..=$maxBytes UTF-8 bytes',
    );
  }
  for (final cp in value.runes) {
    if (_isUnicodeControl(cp) ||
        _isUnicodeWhitespace(cp) ||
        _isDisallowedControlOrBidi(cp) ||
        _isZeroWidthInvisible(cp)) {
      throw DirectException(
        ModStatus.invalidArg.code,
        'notification $label must not contain whitespace, control, or invisible characters',
      );
    }
  }
}

/// Validates a notification identifier (`id`) against [NvNotificationsPolicy].
void validateNotificationId(String id) =>
    _validateIdentifier(id, NvNotificationsPolicy.maxNotificationIdBytes, 'id');

/// Validates a notification grouping tag (`tag`) against [NvNotificationsPolicy].
void validateNotificationTag(String tag) =>
    _validateIdentifier(tag, NvNotificationsPolicy.maxNotificationTagBytes, 'tag');

/// Validates a [NotificationRequest] against [NvNotificationsPolicy] and the shared contract.
void validateNotificationRequest(NotificationRequest request) {
  validateNotificationId(request.id);
  const maxTitle = NvNotificationsPolicy.maxNotificationTitleBytes;
  if (utf8.encode(request.title).length > maxTitle ||
      request.title.contains('\u0000') ||
      !_hasVisibleContent(request.title)) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'notification title must be <=$maxTitle UTF-8 bytes with visible content and no NUL bytes',
    );
  }
  const maxBody = NvNotificationsPolicy.maxNotificationBodyBytes;
  if (utf8.encode(request.body).length > maxBody || request.body.contains('\u0000')) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'notification body must be <=$maxBody UTF-8 bytes without NUL bytes',
    );
  }
  const maxSubtitle = NvNotificationsPolicy.maxNotificationSubtitleBytes;
  if (request.subtitle case final sub?) {
    if (utf8.encode(sub).length > maxSubtitle || sub.contains('\u0000')) {
      throw DirectException(
        ModStatus.invalidArg.code,
        'notification subtitle must be <=$maxSubtitle UTF-8 bytes without NUL bytes',
      );
    }
  }
  if (request.tag case final tag?) {
    validateNotificationTag(tag);
  }
  const maxActions = NvNotificationsPolicy.maxNotificationActionLabels;
  if (request.actionLabels.length > maxActions) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'notification actionLabels must contain at most $maxActions entries',
    );
  }
  const maxLabel = NvNotificationsPolicy.maxNotificationActionLabelBytes;
  for (final label in request.actionLabels) {
    if (utf8.encode(label).length > maxLabel ||
        label.contains('\u0000') ||
        !_hasVisibleContent(label)) {
      throw DirectException(
        ModStatus.invalidArg.code,
        'notification action label must be <=$maxLabel UTF-8 bytes with visible content and no NUL bytes',
      );
    }
  }
}

/// Validates [request] and strips disallowed control/Bidi characters, normalizing blank subtitles to `null`.
NotificationRequest sanitizeNotificationRequest(NotificationRequest request) {
  validateNotificationRequest(request);
  final cleanTitle = _sanitizeText(request.title, allowBodyBreaks: false);
  final cleanBody = _sanitizeText(request.body, allowBodyBreaks: true);
  String? cleanSubtitle;
  if (request.subtitle case final sub?) {
    final s = _sanitizeText(sub, allowBodyBreaks: false);
    if (_hasVisibleContent(s)) {
      cleanSubtitle = s;
    }
  }
  final cleanActions = request.actionLabels.isEmpty
      ? const <String>[]
      : List<String>.generate(
          request.actionLabels.length,
          (i) => _sanitizeText(request.actionLabels[i], allowBodyBreaks: false),
          growable: false,
        );
  return NotificationRequest(
    id: request.id,
    title: cleanTitle,
    body: cleanBody,
    subtitle: cleanSubtitle,
    tag: request.tag,
    urgency: request.urgency,
    silent: request.silent,
    actionLabels: cleanActions,
  );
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
    const maxActions = NvNotificationsPolicy.maxNotificationActionLabels;
    if (actionIndex != null && (actionIndex < 0 || actionIndex >= maxActions)) {
      throw DirectException(
        ModStatus.invalidArg.code,
        'actionIndex $actionIndex must be in 0..<$maxActions',
      );
    }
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
    final clean = sanitizeNotificationRequest(request);
    if (_permission == NotificationPermission.denied) {
      throw DirectException(
        ModStatus.permissionDenied.code,
        'notifications permission denied',
      );
    }
    final idx = _active.indexWhere((n) => n.id == clean.id);
    if (idx >= 0) {
      _active[idx] = clean;
    } else {
      _active.add(clean);
    }
    _deliveredHistory.add(clean);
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
