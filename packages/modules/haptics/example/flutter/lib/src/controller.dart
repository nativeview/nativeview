/// ChangeNotifier controller driving [HapticsPlatformAdapter] with live history and capability state
/// (web-safe, zero `dart:ffi`).
library;

import 'dart:collection' show UnmodifiableListView;

import 'package:flutter/foundation.dart' show ChangeNotifier;
import 'package:nativeview_haptics_dart/web.dart';

import 'adapter.dart';
import 'presets.dart';

/// Category tag shown for each haptic history entry.
enum HapticEventCategory {
  impact('Impact'),
  notification('Notification'),
  selection('Selection'),
  interaction('Interaction'),
  prepare('Prepare');

  const HapticEventCategory(this.label);

  final String label;
}

/// Dispatch outcome for one history entry.
enum HapticEventStatus {
  dispatched('OK'),
  muted('Muted'),
  failed('Error');

  const HapticEventStatus(this.label);

  final String label;
}

/// One fired or pre-warmed trigger recorded in the live log.
final class HapticEventEntry {
  const HapticEventEntry({
    required this.id,
    required this.category,
    required this.label,
    required this.detail,
    required this.status,
    this.errorMessage,
  });

  final int id;
  final HapticEventCategory category;
  final String label;
  final String detail;
  final HapticEventStatus status;
  final String? errorMessage;

  String get outcomeText =>
      status == HapticEventStatus.failed && errorMessage != null
          ? 'Error: $errorMessage'
          : status.label;
}

/// Interactive controller wiring UI triggers through [HapticsPlatformAdapter].
final class HapticsShowcaseController extends ChangeNotifier {
  HapticsShowcaseController({
    HapticsPlatformAdapter? adapter,
    this.surfaceId = 1,
    this.reloadGen = 1,
    this.backendSummary = 'HapticsPlatformAdapter -> FlutterHapticsAdapter',
  }) : _adapter = adapter ?? const FlutterHapticsAdapter();

  static const int maxHistoryCount = 60;

  final HapticsPlatformAdapter _adapter;
  final int surfaceId;
  final int reloadGen;
  final String backendSummary;

  bool _isMuted = false;
  bool _autoPrepareOnTrigger = false;
  bool _switchOn = false;
  int _selectedSnapDetent = 2;
  HapticStyle _selectedPrepareStyle = HapticStyle.impactMedium;
  int _totalFiredCount = 0;
  int _preparedCount = 0;
  String? _lastError;
  int _nextEventId = 1;
  final List<HapticEventEntry> _events = <HapticEventEntry>[];

  bool get isMuted => _isMuted;
  bool get autoPrepareOnTrigger => _autoPrepareOnTrigger;
  bool get switchOn => _switchOn;
  int get selectedSnapDetent => _selectedSnapDetent;
  HapticStyle get selectedPrepareStyle => _selectedPrepareStyle;
  int get totalFiredCount => _totalFiredCount;
  int get preparedCount => _preparedCount;
  String? get lastError => _lastError;
  List<HapticEventEntry> get events => UnmodifiableListView<HapticEventEntry>(_events);

  void setMuted(bool value) {
    if (_isMuted == value) return;
    _isMuted = value;
    notifyListeners();
  }

  void setAutoPrepareOnTrigger(bool value) {
    if (_autoPrepareOnTrigger == value) return;
    _autoPrepareOnTrigger = value;
    notifyListeners();
  }

  void setSelectedPrepareStyle(HapticStyle style) {
    if (_selectedPrepareStyle == style) return;
    _selectedPrepareStyle = style;
    notifyListeners();
  }

  void triggerImpact(ImpactStyle style) {
    if (_autoPrepareOnTrigger && !_isMuted) {
      prepare(HapticsCatalog.prepareStyleForImpact(style));
    }
    _dispatchTrigger(
      category: HapticEventCategory.impact,
      label: 'Impact ${HapticsCatalog.impactLabel(style)}',
      detail: 'impact(${style.name})',
      action: () => _adapter.impact(style),
    );
  }

  void triggerNotification(NotificationHaptic kind) {
    if (_autoPrepareOnTrigger && !_isMuted) {
      prepare(HapticsCatalog.prepareStyleForNotification(kind));
    }
    _dispatchTrigger(
      category: HapticEventCategory.notification,
      label: 'Notify ${HapticsCatalog.notificationLabel(kind)}',
      detail: 'notification(${kind.name})',
      action: () => _adapter.notification(kind),
    );
  }

  void triggerSelection() {
    if (_autoPrepareOnTrigger && !_isMuted) {
      prepare(HapticStyle.selection);
    }
    _dispatchTrigger(
      category: HapticEventCategory.selection,
      label: 'Selection',
      detail: 'selection()',
      action: () => _adapter.selection(),
    );
  }

  void triggerInteraction(InteractionHaptic kind) {
    if (_autoPrepareOnTrigger && !_isMuted) {
      prepare(HapticsCatalog.prepareStyleForInteraction(kind));
    }
    _dispatchTrigger(
      category: HapticEventCategory.interaction,
      label: HapticsCatalog.interactionLabel(kind),
      detail: 'interaction(${kind.name})',
      action: () => _adapter.interaction(kind),
    );
  }

  void triggerDeclarative(HapticInteraction interaction) {
    if (_autoPrepareOnTrigger && !_isMuted) {
      prepare(interaction.prepareStyle);
    }
    _dispatchTrigger(
      category: HapticEventCategory.interaction,
      label: interaction.label,
      detail: interaction.detail,
      action: () {
        switch (interaction) {
          case HapticInteraction.tap:
          case HapticInteraction.snap:
            _adapter.selection();
          case HapticInteraction.pressDown:
            _adapter.impact(ImpactStyle.light);
          case HapticInteraction.toggleOn:
            _adapter.interaction(InteractionHaptic.toggleOn);
          case HapticInteraction.toggleOff:
            _adapter.interaction(InteractionHaptic.toggleOff);
          case HapticInteraction.longPress:
            _adapter.interaction(InteractionHaptic.longPress);
        }
      },
    );
  }

  void setSwitchOn(bool nextValue) {
    if (nextValue == _switchOn) return;
    _switchOn = nextValue;
    triggerDeclarative(
      nextValue ? HapticInteraction.toggleOn : HapticInteraction.toggleOff,
    );
  }

  void selectSnapDetent(int detent) {
    final clamped = detent.clamp(0, 4);
    _selectedSnapDetent = clamped;
    if (_autoPrepareOnTrigger && !_isMuted) {
      prepare(HapticStyle.selection);
    }
    _dispatchTrigger(
      category: HapticEventCategory.interaction,
      label: 'Scroll Snap #${clamped + 1}',
      detail: 'snap detent ${clamped + 1}/5 -> selection()',
      action: () => _adapter.selection(),
    );
  }

  void prepare(HapticStyle style) {
    final label = 'Prepare ${HapticsCatalog.prepareLabel(style)}';
    final detail = 'prepare(${style.name})';
    if (_isMuted) {
      _record(
        category: HapticEventCategory.prepare,
        label: label,
        detail: detail,
        status: HapticEventStatus.muted,
      );
      notifyListeners();
      return;
    }
    try {
      _adapter.prepare(style);
      _preparedCount += 1;
      _lastError = null;
      _record(
        category: HapticEventCategory.prepare,
        label: label,
        detail: detail,
        status: HapticEventStatus.dispatched,
      );
    } on Object catch (error) {
      _lastError = '$error';
      _record(
        category: HapticEventCategory.prepare,
        label: label,
        detail: detail,
        status: HapticEventStatus.failed,
        errorMessage: _lastError,
      );
    }
    notifyListeners();
  }

  void prepareAllStyles() {
    for (final preset in HapticsCatalog.prepareStyles) {
      prepare(preset.style);
    }
  }

  void clearLog() {
    _events.clear();
    _lastError = null;
    notifyListeners();
  }

  void _dispatchTrigger({
    required HapticEventCategory category,
    required String label,
    required String detail,
    required void Function() action,
  }) {
    if (_isMuted) {
      _record(
        category: category,
        label: label,
        detail: detail,
        status: HapticEventStatus.muted,
      );
      notifyListeners();
      return;
    }
    try {
      action();
      _totalFiredCount += 1;
      _lastError = null;
      _record(
        category: category,
        label: label,
        detail: detail,
        status: HapticEventStatus.dispatched,
      );
    } on Object catch (error) {
      _lastError = '$error';
      _record(
        category: category,
        label: label,
        detail: detail,
        status: HapticEventStatus.failed,
        errorMessage: _lastError,
      );
    }
    notifyListeners();
  }

  void _record({
    required HapticEventCategory category,
    required String label,
    required String detail,
    required HapticEventStatus status,
    String? errorMessage,
  }) {
    _events.insert(
      0,
      HapticEventEntry(
        id: _nextEventId++,
        category: category,
        label: label,
        detail: detail,
        status: status,
        errorMessage: errorMessage,
      ),
    );
    if (_events.length > maxHistoryCount) {
      _events.removeRange(maxHistoryCount, _events.length);
    }
  }
}
