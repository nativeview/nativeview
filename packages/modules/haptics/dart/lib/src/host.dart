/// Dart Direct-First Hybrid FFI Haptics host leaf (`HybridHapticsHost`).
library;

import 'package:nativeview_host/ffi.dart' show NvSurfaceToken;

import 'adapter.dart';
import 'haptics_hybrid.generated.dart';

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
