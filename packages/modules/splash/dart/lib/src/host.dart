/// Dart Direct-FFI `splash` leaf implementing the generated [HybridSplashHost] (`nv codegen abi`).
library;

import 'package:nativeview_host/ffi.dart' show NvSurfaceToken;

import 'splash_hybrid.generated.dart';
import 'validation.dart';

export 'validation.dart';

/// [HybridSplashHost] reporting an already-hidden splash screen with single-source exit validation.
final class DartSplashHost extends HybridSplashHost {
  @override
  void preventAutoHide(NvSurfaceToken surface) {}

  @override
  void hideValue(NvSurfaceToken surface, SplashExit exit) {
    validateSplashExit(exit);
  }

  @override
  SplashState state(NvSurfaceToken surface) => SplashState.hidden;

  @override
  SplashMetrics metrics(NvSurfaceToken surface) => const SplashMetrics(
        visible: false,
        hasIconRect: false,
        iconX: 0,
        iconY: 0,
        iconWidth: 0,
        iconHeight: 0,
        viewportWidth: 0,
        viewportHeight: 0,
      );
}
