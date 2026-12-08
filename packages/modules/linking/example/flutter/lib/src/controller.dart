/// Testable [ChangeNotifier] driving the web-safe `nativeview_linking_dart/web.dart` contract
/// (`LinkingPlatformAdapter`, `PendingUrlQueue`, `validateLinkingUrl`) for the standalone Flutter
/// linking showcase (zero `dart:ffi`).
library;

import 'dart:collection' show UnmodifiableListView;

import 'package:flutter/foundation.dart' show ChangeNotifier;
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_linking_dart/web.dart';

import 'adapter.dart';
import 'presets.dart';

/// Formats [DirectException] and unexpected errors into a concise structured string.
String formatLinkingError(Object error) {
  if (error is DirectException) {
    return 'Error (${error.statusCode}): ${error.message}';
  }
  return error.toString();
}

/// Outcome badge for each entry in the live showcase event log.
enum LinkingEventStatus {
  ok('OK'),
  denied('Denied'),
  rejected('Rejected'),
  wake('Wake-Up');

  const LinkingEventStatus(this.label);

  final String label;
}

/// One action or `url_received` wake-up recorded in the live showcase event log.
final class LinkingEventEntry {
  const LinkingEventEntry({
    required this.id,
    required this.action,
    required this.detail,
    required this.status,
    this.errorMessage,
  });

  final int id;
  final String action;
  final String detail;
  final LinkingEventStatus status;
  final String? errorMessage;
}

/// Interactive controller wiring Flutter UI actions through [LinkingPlatformAdapter] and
/// [PendingUrlQueue] (web-safe, zero `dart:ffi`).
final class LinkingShowcaseController extends ChangeNotifier {
  LinkingShowcaseController({
    InMemoryLinkingAdapter? inMemoryAdapter,
    LinkingDriverMode initialDriver = LinkingDriverMode.inMemory,
    String? initialUrl,
  })  : _inMemoryAdapter = inMemoryAdapter ?? InMemoryLinkingAdapter(),
        _driverMode = initialDriver {
    _adapter = _driverMode == LinkingDriverMode.inMemory
        ? _inMemoryAdapter
        : const UnsupportedLinkingAdapter();
    if (initialUrl != null && initialUrl.isNotEmpty) {
      simulateInitialUrl(initialUrl);
    }
  }

  /// Primary active surface id draining deep links in this showcase.
  static const int activeSurfaceId = 1;

  /// Secondary surface id used to demonstrate surface-targeted queuing and `discardSurface`.
  static const int backgroundSurfaceId = 2;

  static const int _maxEventLogEntries = 60;

  final InMemoryLinkingAdapter _inMemoryAdapter;
  final PendingUrlQueue _pending = PendingUrlQueue();
  late LinkingPlatformAdapter _adapter;

  LinkingDriverMode _driverMode;
  int _targetSurfaceId = 0;
  String? _initialUrl;
  String? _lastCanOpenUrl;
  bool? _lastCanOpenResult;
  String? _lastDrainedUrl;
  final List<String> _drainedUrls = <String>[];
  int _openedCount = 0;
  int _wakeCount = 0;
  String _lastOperation = 'Ready';
  String? _lastError;
  int _nextEventId = 1;
  final List<LinkingEventEntry> _events = <LinkingEventEntry>[];
  bool _disposed = false;

  InMemoryLinkingAdapter get inMemoryAdapter => _inMemoryAdapter;
  LinkingPlatformAdapter get adapter => _adapter;
  LinkingDriverMode get driverMode => _driverMode;
  int get targetSurfaceId => _targetSurfaceId;
  String? get initialUrl => _initialUrl;
  String? get lastCanOpenUrl => _lastCanOpenUrl;
  bool? get lastCanOpenResult => _lastCanOpenResult;
  String? get lastDrainedUrl => _lastDrainedUrl;
  List<String> get drainedUrls => UnmodifiableListView<String>(_drainedUrls);
  int get openedCount => _openedCount;
  int get wakeCount => _wakeCount;
  String get lastOperation => _lastOperation;
  String? get lastError => _lastError;
  List<LinkingEventEntry> get events => UnmodifiableListView<LinkingEventEntry>(_events);

  void _notify() {
    if (!_disposed) {
      notifyListeners();
    }
  }

  void _emitWake({int targetSurfaceId = 0}) {
    _wakeCount += 1;
    _record(
      action: 'url_received',
      detail: 'Payload-free wake-up (target=$targetSurfaceId)',
      status: LinkingEventStatus.wake,
    );
  }

  /// Switches the active [LinkingPlatformAdapter] between [InMemoryLinkingAdapter] and
  /// [UnsupportedLinkingAdapter].
  void switchDriver(LinkingDriverMode mode) {
    if (_driverMode == mode) return;
    _driverMode = mode;
    _adapter = mode == LinkingDriverMode.inMemory
        ? _inMemoryAdapter
        : const UnsupportedLinkingAdapter();
    _lastError = null;
    _lastOperation = 'Switched to ${mode.label}';
    _record(action: 'driver', detail: mode.label, status: LinkingEventStatus.ok);
    _notify();
  }

  /// Selects the target surface id (`0` = broadcast, `1` = active, `2` = other) for simulated
  /// inbound deep links.
  void setTargetSurfaceId(int surfaceId) {
    if (_targetSurfaceId == surfaceId) return;
    _targetSurfaceId = surfaceId;
    _notify();
  }

  /// Probes `canOpenUrl` for [raw] using the single-source contract validation helpers.
  void checkCanOpenUrl(String raw) {
    _lastCanOpenUrl = raw;
    try {
      final uri = validateLinkingUrl(raw);
      final scheme = uri.scheme.toLowerCase();
      final trimmed = contractValidateLinkingUrl(raw)!;
      final colon = trimmed.indexOf(':');
      final allowed = !(scheme.length < 2 ||
              deniedLinkingSchemes.contains(scheme) ||
              (colon > 0 && hasBackslashBeforeQueryOrFragment(trimmed, colon))) &&
          _adapter.canOpenUrl(uri);
      _lastCanOpenResult = allowed;
      _lastError = null;
      _lastOperation = allowed ? 'canOpenUrl: Allowed' : 'canOpenUrl: Denied';
      _record(
        action: 'canOpenUrl',
        detail: '$raw -> $allowed',
        status: allowed ? LinkingEventStatus.ok : LinkingEventStatus.denied,
      );
    } on Object catch (err) {
      _lastCanOpenResult = false;
      _lastError = formatLinkingError(err);
      _lastOperation = 'canOpenUrl Rejected';
      _record(
        action: 'canOpenUrl',
        detail: raw,
        status: LinkingEventStatus.rejected,
        errorMessage: _lastError,
      );
    }
    _notify();
  }

  /// Invokes [LinkingPlatformAdapter.openUrl] for [raw], enforcing dangerous-scheme and contract validation.
  void openUrl(String raw) {
    try {
      _adapter.openUrl(validateLinkingUrl(raw, denyDangerousSchemes: true));
      _openedCount += 1;
      _lastError = null;
      _lastOperation = 'Opened $raw';
      _record(action: 'openUrl', detail: raw, status: LinkingEventStatus.ok);
    } on Object catch (err) {
      _lastError = formatLinkingError(err);
      _lastOperation = 'openUrl Rejected';
      _record(
        action: 'openUrl',
        detail: raw,
        status: LinkingEventStatus.rejected,
        errorMessage: _lastError,
      );
    }
    _notify();
  }

  /// Runs a policy validation rejection probe and records the resulting [DirectException].
  void runValidationProbe(LinkingValidationProbe probe) {
    openUrl(probe.buildUrl());
  }

  /// Simulates cold-start launch deep link delivery via [PendingUrlQueue.enqueueLaunch].
  void simulateInitialUrl(String raw) {
    if (_pending.enqueueLaunch(raw, 0)) {
      _emitWake();
      _initialUrl = contractValidateLinkingUrl(raw) ?? raw;
      _lastError = null;
      _lastOperation = 'Queued initialUrl';
      _record(
        action: 'deliverLaunchUrl',
        detail: _initialUrl!,
        status: LinkingEventStatus.ok,
      );
    } else {
      _lastError = formatLinkingError(
        DirectException(ModStatus.invalidArg.code, 'initialUrl violates the linking contract'),
      );
      _lastOperation = 'initialUrl Rejected';
      _record(
        action: 'deliverLaunchUrl',
        detail: raw,
        status: LinkingEventStatus.rejected,
        errorMessage: _lastError,
      );
    }
    _notify();
  }

  /// Simulates an inbound OS deep link via [PendingUrlQueue.enqueue].
  void simulateIncomingDeepLink(String raw, {int? targetSurfaceId}) {
    final targetId = targetSurfaceId ?? _targetSurfaceId;
    if (_pending.enqueue(raw, targetId)) {
      _emitWake();
      _lastError = null;
      _lastOperation = 'Queued inbound deep link (target=$targetId)';
      _record(
        action: 'handleIncomingUrl',
        detail: '$raw [target=$targetId]',
        status: LinkingEventStatus.ok,
      );
    } else {
      _lastError = formatLinkingError(
        DirectException(
          ModStatus.invalidArg.code,
          'incoming deep link violates the linking contract',
        ),
      );
      _lastOperation = 'Inbound Deep Link Rejected';
      _record(
        action: 'handleIncomingUrl',
        detail: raw,
        status: LinkingEventStatus.rejected,
        errorMessage: _lastError,
      );
    }
    _notify();
  }

  /// Drains one queued deep link for the active surface via [PendingUrlQueue.take].
  String? takeNextDeepLink() {
    final next = _pending.take(activeSurfaceId);
    _lastError = null;
    if (next != null) {
      _lastDrainedUrl = next;
      _drainedUrls.insert(0, next);
      if (_drainedUrls.length > NvDeepLinkPolicy.maxPendingUrls) {
        _drainedUrls.removeRange(NvDeepLinkPolicy.maxPendingUrls, _drainedUrls.length);
      }
      _lastOperation = 'Drained $next';
      _record(action: 'takePendingUrl', detail: next, status: LinkingEventStatus.ok);
    } else {
      _lastOperation = 'Deep-link queue empty';
      _record(action: 'takePendingUrl', detail: '(empty)', status: LinkingEventStatus.denied);
    }
    _notify();
    return next;
  }

  /// Polls and drains all queued deep links matching the active surface.
  List<String> pollDeepLinks() {
    final batch = <String>[];
    final cap = NvDeepLinkPolicy.maxPendingUrls + 1;
    while (batch.length < cap) {
      final next = _pending.take(activeSurfaceId);
      if (next == null) break;
      batch.add(next);
    }
    _lastError = null;
    if (batch.isEmpty) {
      _lastOperation = 'pollDeepLinks: queue empty';
      _record(action: 'pollDeepLinks', detail: '0 URLs drained', status: LinkingEventStatus.denied);
    } else {
      _lastDrainedUrl = batch.last;
      for (final url in batch) {
        _drainedUrls.insert(0, url);
      }
      if (_drainedUrls.length > NvDeepLinkPolicy.maxPendingUrls) {
        _drainedUrls.removeRange(NvDeepLinkPolicy.maxPendingUrls, _drainedUrls.length);
      }
      _lastOperation = 'Polled ${batch.length} deep link(s)';
      _record(
        action: 'pollDeepLinks',
        detail: '${batch.length} URL(s): ${batch.join(', ')}',
        status: LinkingEventStatus.ok,
      );
    }
    _notify();
    return batch;
  }

  /// Drops queued entries targeted at [surfaceId] while keeping broadcast entries.
  void discardSurface(int surfaceId) {
    _pending.discard(surfaceId);
    _lastError = null;
    _lastOperation = 'Discarded surface #$surfaceId entries';
    _record(
      action: 'discardSurface',
      detail: 'surface #$surfaceId',
      status: LinkingEventStatus.ok,
    );
    _notify();
  }

  /// Clears the showcase live event log.
  void clearLog() {
    _events.clear();
    _lastError = null;
    _lastOperation = 'Cleared event log';
    _notify();
  }

  void _record({
    required String action,
    required String detail,
    required LinkingEventStatus status,
    String? errorMessage,
  }) {
    _events.insert(
      0,
      LinkingEventEntry(
        id: _nextEventId++,
        action: action,
        detail: detail,
        status: status,
        errorMessage: errorMessage,
      ),
    );
    if (_events.length > _maxEventLogEntries) {
      _events.removeRange(_maxEventLogEntries, _events.length);
    }
  }

  @override
  void dispose() {
    _disposed = true;
    super.dispose();
  }
}
