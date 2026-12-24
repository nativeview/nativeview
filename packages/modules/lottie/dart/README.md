# nativeview_lottie_dart

Pure-Dart core of `nv.lottie` (`packages/modules/lottie`):

- Generated `LottieTable` specs and the shared `NvLottiePolicy` constants.
- `LottieEvaluator`: evaluates one frame of a flat animation asset on typed data.
- `package:nativeview_lottie_dart/ffi.dart`: `LottieClient` and `LottieModule`, which compile Lottie JSON with the native library.

The main library uses neither `dart:ffi` nor `dart:io`, so it runs on the Dart VM and on the web. Widgets are in `nativeview_lottie_flutter`.
