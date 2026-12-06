/// Dart Direct-First Hybrid FFI Haptics host leaf (`HybridHapticsHost`).
library;

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart' show NvSurfaceToken;

import 'haptics_hybrid.generated.dart';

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

/// Dart Direct-FFI [HybridHapticsHost] delegating to a platform [HapticsPlatformAdapter].
final class DartHapticsHost extends HybridHapticsHost {
  DartHapticsHost({HapticsPlatformAdapter? adapter})
      : _adapter = adapter ?? const UnsupportedHapticsAdapter();

  HapticsPlatformAdapter _adapter;

  HapticsPlatformAdapter get adapter => _adapter;

  set adapter(HapticsPlatformAdapter value) {
    _adapter = value;
  }

  @override
  void impact(NvSurfaceToken surface, ImpactStyle style) => _adapter.impact(style);

  @override
  void notification(NvSurfaceToken surface, NotificationHaptic kind) => _adapter.notification(kind);

  @override
  void selection(NvSurfaceToken surface) => _adapter.selection();

  @override
  void interaction(NvSurfaceToken surface, InteractionHaptic kind) => _adapter.interaction(kind);

  @override
  void prepare(NvSurfaceToken surface, HapticStyle style) => _adapter.prepare(style);
}
