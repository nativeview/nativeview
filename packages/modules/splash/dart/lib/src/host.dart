/// Native-only `dart:ffi` Direct-First Hybrid FFI Splash host leaf (`HybridSplashHost`).
library;

import 'package:nativeview_host/ffi.dart' show NvSurfaceToken, nvSurfaceToken;

import 'adapter.dart';
import 'nv_splash_policy.generated.dart';
import 'splash_hybrid.generated.dart';
import 'validation.dart';

export 'adapter.dart';
export 'validation.dart';

/// Dart Direct-FFI [HybridSplashHost] delegating to a pluggable [SplashPlatformAdapter]
/// (defaulting to [InMemorySplashAdapter] for headless/test usage).
class DartSplashHost extends HybridSplashHost {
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

/// Ergonomic in-memory [HybridSplashHost] for deterministic Dart tests and headless runs.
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

/// Typed Dart client facade over a [HybridSplashHost] bound to a surface token.
final class SplashClient {
  SplashClient(this.host, {NvSurfaceToken? surface}) : _surface = surface;

  final HybridSplashHost host;
  final NvSurfaceToken? _surface;

  NvSurfaceToken get _effectiveSurface => _surface ?? nvSurfaceToken();

  void preventAutoHide() => host.preventAutoHide(_effectiveSurface);

  void hide(SplashExit exit) => host.hideValue(_effectiveSurface, exit);

  void hideInstant() => hide(
        const SplashExit(
          kind: SplashExitKind.instant,
          durationMs: 0,
          scaleX1000: NvSplashPolicy.exitScaleIdentityX1000,
        ),
      );

  void hideFade({int? durationMs}) => hide(
        SplashExit(
          kind: SplashExitKind.fade,
          durationMs: durationMs ?? NvSplashPolicy.defaultExitDurationMs,
          scaleX1000: NvSplashPolicy.exitScaleIdentityX1000,
        ),
      );

  void hideScaleFade({int? durationMs, int? scaleX1000}) => hide(
        SplashExit(
          kind: SplashExitKind.scaleFade,
          durationMs: durationMs ?? NvSplashPolicy.defaultExitDurationMs,
          scaleX1000: scaleX1000 ?? NvSplashPolicy.defaultExitScaleX1000,
        ),
      );

  SplashState state() => host.state(_effectiveSurface);

  SplashMetrics metrics() => host.metrics(_effectiveSurface);
}
