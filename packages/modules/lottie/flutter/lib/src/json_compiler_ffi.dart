import 'dart:typed_data';

import 'package:nativeview_lottie_dart/ffi.dart';

/// Native FFI compiler backed by [LottieClient] for [NvLottie.json].
Uint8List compileLottieJsonDefault(String json) {
  final client = LottieClient();
  try {
    return client.parseJson(json);
  } finally {
    client.dispose();
  }
}
