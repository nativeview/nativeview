/// Native-only `dart:ffi` Direct-First Hybrid FFI Splash host leaf (`SplashProvider`).
library;

import 'package:nativeview_host/ffi.dart' show NvSurfaceToken;

import 'adapter.dart';
import 'splash_hybrid.generated.dart';
import 'validation.dart';

export 'adapter.dart';
export 'validation.dart';

/// Dart Direct-FFI [SplashProvider] delegating to a pluggable [SplashPlatformAdapter]
/// (defaulting to [InMemorySplashAdapter] for headless/test usage).
class DartSplashHost extends SplashProvider {
  DartSplashHost({SplashPlatformAdapter? adapter})
      : _adapter = adapter ?? InMemorySplashAdapter();

  SplashPlatformAdapter _adapter;

  SplashPlatformAdapter get adapter => _adapter;

  set adapter(SplashPlatformAdapter value) {
    _adapter = value;
  }

  @override
  void preventAutoHide(NvSurfaceToken surface) {
    _adapter.preventAutoHide();
  }

  @override
  void hideValue(NvSurfaceToken surface, SplashExit exit) {
    SplashValidator.validateExit(exit);
    _adapter.hide(exit);
  }

  @override
  SplashState state(NvSurfaceToken surface) => _adapter.state();

  @override
  SplashMetrics metrics(NvSurfaceToken surface) {
    final value = _adapter.metrics();
    SplashValidator.validateMetrics(value);
    return value;
  }
}

/// Ergonomic in-memory [SplashProvider] for deterministic Dart tests and headless runs.
final class MemorySplashHost extends DartSplashHost {
  MemorySplashHost({
    SplashMetrics? initialMetrics,
    bool holdManual = false,
    bool deferredSettling = false,
    bool reducedMotion = false,
  }) : this._(
          InMemorySplashAdapter(
            initialMetrics: initialMetrics,
            holdManual: holdManual,
            deferredSettling: deferredSettling,
            reducedMotion: reducedMotion,
          ),
        );

  MemorySplashHost._(this.memory) : super(adapter: memory);

  final InMemorySplashAdapter memory;
}
