/// Web-safe (zero `dart:ffi`) Haptics platform adapter contract and honest unsupported default.
library;

import 'package:nativeview_host/nativeview_host.dart';

import 'haptics_hybrid_types.generated.dart';

/// Platform haptic feedback backend bound by a Dart/Flutter host.
abstract interface class HapticsPlatformAdapter {
  /// Triggers an impact haptic pulse with [style].
  void impact(ImpactStyle style);

  /// Triggers a notification haptic pattern with [kind].
  void notification(NotificationHaptic kind);

  /// Triggers a lightweight selection-click haptic pulse.
  void selection();

  /// Triggers a semantic interaction haptic (`ToggleOn`, `ToggleOff`, or `LongPress`).
  void interaction(InteractionHaptic kind);

  /// Pre-warms the platform haptic generator for [style] (no-op where unneeded).
  void prepare(HapticStyle style);
}

/// Honest default adapter when no OS/Flutter haptic actuator is bound.
final class UnsupportedHapticsAdapter implements HapticsPlatformAdapter {
  const UnsupportedHapticsAdapter();

  Never _unsupported() => throw DirectException(
        ModStatus.unsupported.code,
        'no OS haptics adapter bound',
      );

  @override
  void impact(ImpactStyle style) => _unsupported();

  @override
  void notification(NotificationHaptic kind) => _unsupported();

  @override
  void selection() => _unsupported();

  @override
  void interaction(InteractionHaptic kind) => _unsupported();

  @override
  void prepare(HapticStyle style) => _unsupported();
}

/// Opt-in recording adapter for headless tests and standalone examples (never a default fallback).
final class RecordingHapticsAdapter implements HapticsPlatformAdapter {
  final List<String> log = <String>[];

  @override
  void impact(ImpactStyle style) => log.add('impact:${style.name}');

  @override
  void notification(NotificationHaptic kind) => log.add('notification:${kind.name}');

  @override
  void selection() => log.add('selection');

  @override
  void interaction(InteractionHaptic kind) => log.add('interaction:${kind.name}');

  @override
  void prepare(HapticStyle style) => log.add('prepare:${style.name}');
}

final class _AdapterLocalProvider implements HapticsLocalProvider {
  _AdapterLocalProvider(this._adapter);
  final HapticsPlatformAdapter _adapter;

  @override
  void impact(ImpactStyle style) => _adapter.impact(style);

  @override
  void notification(NotificationHaptic kind) => _adapter.notification(kind);

  @override
  void selection() => _adapter.selection();

  @override
  void interaction(InteractionHaptic kind) => _adapter.interaction(kind);

  @override
  void prepare(HapticStyle style) => _adapter.prepare(style);
}

/// Adapts any pure-Dart/Flutter [HapticsPlatformAdapter] into a zero-FFI [HapticsClient].
extension HapticsPlatformAdapterClientExt on HapticsPlatformAdapter {
  /// Returns an in-process [HapticsClient] backed by this adapter (web-safe, zero FFI hop).
  HapticsClient toClient() => HapticsClient.inProcess(_AdapterLocalProvider(this));

  /// Registers this adapter as the default in-process provider for `HapticsClient()`.
  void registerDefault() {
    NvServiceRegistry.registerProvider(HapticsDirectConstants.serviceId, _AdapterLocalProvider(this));
  }
}
