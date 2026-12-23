import 'dart:typed_data';

/// Web/non-FFI fallback when [NvLottie.json] is constructed without an explicit `compileJson`.
Uint8List compileLottieJsonDefault(String json) {
  throw UnsupportedError(
    'Compiling Lottie JSON without an explicit compileJson callback requires dart:ffi (LottieClient). '
    'Pass compileJson or precompiled assetBytes on web.',
  );
}
