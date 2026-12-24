# nativeview_lottie_flutter

Flutter leaf of `nv.lottie` (`packages/modules/lottie`):

- `NvLottie`: a widget that plays an animation, usable without a NativeView scene.
- `NvLottieTablePainter`: paints `nv.lottie` rows of a scene through `NvScenePainter`.
- Shows a still frame under reduced motion and requests no frames while nothing moves.
- `package:nativeview_lottie_flutter/ffi.dart` adds the native JSON compiler.

It exports `nativeview_lottie_dart`, which holds the evaluator.
